use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::{PautaError, PautaResult};
use crate::norms::{NormChunkInput, NormState, SaveNormInput};

pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TEXT_CHARS: usize = 1_500_000;

const CHUNK_TARGET_CHARS: usize = 1350;
const CHUNK_OVERLAP_CHARS: usize = 120;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedNormSpec {
    pub title: String,
    pub subject: String,
    pub source: String,
    pub state: NormState,
    pub published: String,
    pub effective: String,
    pub reviewed: String,
    pub chunks: Vec<NormChunkInput>,
}

impl ImportedNormSpec {
    pub fn into_save_input(self) -> SaveNormInput {
        SaveNormInput {
            id: None,
            title: self.title,
            subject: self.subject,
            source: self.source,
            state: self.state,
            published: self.published,
            effective: self.effective,
            reviewed: self.reviewed,
            chunks: self.chunks,
        }
    }
}

/// Lê no máximo `max_bytes` bytes reais via `Read::take(max_bytes + 1)`.
/// Nunca confia em metadados/cabeçalhos de tamanho de arquivos compactados (previne ZIP bomb).
pub fn read_bounded<R: Read>(reader: R, max_bytes: u64) -> PautaResult<Vec<u8>> {
    let limit_plus_one = max_bytes.saturating_add(1);
    let mut buf = Vec::new();
    reader.take(limit_plus_one).read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(PautaError::Config(format!(
            "Conteúdo excede o limite de segurança de {} bytes.",
            max_bytes
        )));
    }
    Ok(buf)
}

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Divide texto em trechos de até 1350 caracteres com sobreposição de 120 caracteres (seguro para UTF-8).
pub fn split_chunks(locator: &str, text: &str) -> Vec<(String, String)> {
    let cleaned = normalize_newlines(text);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let boundaries: Vec<usize> = trimmed
        .char_indices()
        .map(|(byte_idx, _)| byte_idx)
        .chain(std::iter::once(trimmed.len()))
        .collect();
    let total_chars = boundaries.len() - 1;

    let base_loc = if locator.trim().is_empty() {
        "Trecho"
    } else {
        locator.trim()
    };

    if total_chars <= CHUNK_TARGET_CHARS {
        return vec![(base_loc.to_string(), trimmed.to_string())];
    }

    let mut raw_slices: Vec<String> = Vec::new();
    let mut start = 0usize;

    while start < total_chars {
        let hard_end = (start + CHUNK_TARGET_CHARS).min(total_chars);
        let mut end = hard_end;

        // Tenta quebrar em espaço ou quebra de linha próximo ao fim da janela para não cortar palavras.
        if hard_end < total_chars {
            let search_floor = start + CHUNK_TARGET_CHARS.saturating_sub(180);
            let slice_str = &trimmed[boundaries[search_floor]..boundaries[hard_end]];
            if let Some(rel_ws) = slice_str.rfind(|c: char| c.is_whitespace()) {
                let candidate_bytes = boundaries[search_floor] + rel_ws;
                if let Ok(char_pos) = boundaries.binary_search(&candidate_bytes) {
                    if char_pos > start + CHUNK_OVERLAP_CHARS {
                        end = char_pos;
                    }
                }
            }
        }

        let segment = trimmed[boundaries[start]..boundaries[end]].trim();
        if !segment.is_empty() {
            raw_slices.push(segment.to_string());
        }

        if end >= total_chars {
            break;
        }

        let next_start = end.saturating_sub(CHUNK_OVERLAP_CHARS);
        start = if next_start <= start { end } else { next_start };
    }

    if raw_slices.len() == 1 {
        return vec![(base_loc.to_string(), raw_slices.remove(0))];
    }

    raw_slices
        .into_iter()
        .enumerate()
        .map(|(idx, body)| (format!("{base_loc} · parte {}", idx + 1), body))
        .collect()
}

fn ensure_text_within_limit(total_chars: usize) -> PautaResult<()> {
    if total_chars > MAX_TEXT_CHARS {
        return Err(PautaError::Config(format!(
            "Texto extraído excede o limite de segurança de {} caracteres.",
            MAX_TEXT_CHARS
        )));
    }
    Ok(())
}

fn decode_utf8_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn parse_docx_document_xml(xml: &str) -> PautaResult<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut out = String::new();
    let mut in_text = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"t" => in_text = true,
                    b"tab" => out.push('\t'),
                    b"br" | b"cr" => out.push('\n'),
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"tab" => out.push('\t'),
                    b"br" | b"cr" => out.push('\n'),
                    b"p" => out.push('\n'),
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"t" => in_text = false,
                    b"p" => {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    b"tc" => out.push_str(" | "),
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if in_text {
                    let decoded = e
                        .unescape()
                        .map_err(|err| PautaError::Config(format!("XML DOCX inválido: {err}")))?;
                    out.push_str(&decoded);
                }
            }
            Ok(Event::CData(e)) => {
                if in_text {
                    out.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(PautaError::Config(format!(
                    "Falha ao ler XML do documento DOCX: {err}"
                )));
            }
        }
    }

    Ok(out)
}

fn extract_docx(bytes: &[u8]) -> PautaResult<Vec<(String, String)>> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| PautaError::Config(format!("Arquivo DOCX inválido: {e}")))?;

    let entry = archive
        .by_name("word/document.xml")
        .map_err(|_| PautaError::Config("DOCX sem word/document.xml.".into()))?;
    let xml_bytes = read_bounded(entry, MAX_ENTRY_BYTES)?;
    let xml_str = decode_utf8_text(&xml_bytes);
    let plain = parse_docx_document_xml(&xml_str)?;
    ensure_text_within_limit(plain.chars().count())?;
    Ok(split_chunks("DOCX", &plain))
}

fn parse_xlsx_shared_strings(xml: &str) -> PautaResult<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut strings = Vec::new();
    let mut current = String::new();
    let mut in_si = false;
    let mut in_t = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = true;
                    current.clear();
                }
                b"t" if in_si => in_t = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"si" => {
                    in_si = false;
                    strings.push(std::mem::take(&mut current));
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_t {
                    let decoded = e.unescape().map_err(|err| {
                        PautaError::Config(format!("XML sharedStrings inválido: {err}"))
                    })?;
                    current.push_str(&decoded);
                }
            }
            Ok(Event::CData(e)) => {
                if in_t {
                    current.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(PautaError::Config(format!(
                    "Falha ao ler sharedStrings do XLSX: {err}"
                )));
            }
        }
    }

    Ok(strings)
}

fn parse_xlsx_sheet_xml(xml: &str, shared: &[String]) -> PautaResult<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut lines: Vec<String> = Vec::new();
    let mut row_cells: Vec<String> = Vec::new();
    let mut cell_type = String::new();
    let mut cell_buf = String::new();
    let mut in_v = false;
    let mut in_is_t = false;
    let mut in_is = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"row" => row_cells.clear(),
                b"c" => {
                    cell_type.clear();
                    cell_buf.clear();
                    for attr in e.attributes().flatten() {
                        if attr.key.local_name().as_ref() == b"t" {
                            if let Ok(val) = attr.unescape_value() {
                                cell_type = val.into_owned();
                            }
                        }
                    }
                }
                b"v" => in_v = true,
                b"is" => in_is = true,
                b"t" if in_is => in_is_t = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"v" => in_v = false,
                b"t" => in_is_t = false,
                b"is" => in_is = false,
                b"c" => {
                    let value = if cell_type == "s" {
                        cell_buf
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|idx| shared.get(idx))
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        cell_buf.trim().to_string()
                    };
                    if !value.is_empty() {
                        row_cells.push(value);
                    }
                }
                b"row" => {
                    if !row_cells.is_empty() {
                        lines.push(row_cells.join(" | "));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_v || in_is_t {
                    let decoded = e
                        .unescape()
                        .map_err(|err| PautaError::Config(format!("XML de planilha inválido: {err}")))?;
                    cell_buf.push_str(&decoded);
                }
            }
            Ok(Event::CData(e)) => {
                if in_v || in_is_t {
                    cell_buf.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => {
                return Err(PautaError::Config(format!(
                    "Falha ao ler aba XLSX: {err}"
                )));
            }
        }
    }

    Ok(lines.join("\n"))
}

fn extract_xlsx(bytes: &[u8]) -> PautaResult<Vec<(String, String)>> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| PautaError::Config(format!("Arquivo XLSX inválido: {e}")))?;

    let mut total_unpacked: u64 = 0;

    let shared = match archive.by_name("xl/sharedStrings.xml") {
        Ok(entry) => {
            let ss_bytes = read_bounded(entry, MAX_ENTRY_BYTES)?;
            total_unpacked = total_unpacked.saturating_add(ss_bytes.len() as u64);
            if total_unpacked > MAX_FILE_BYTES {
                return Err(PautaError::Config(
                    "Conteúdo descompactado do XLSX excede o limite de segurança.".into(),
                ));
            }
            parse_xlsx_shared_strings(&decode_utf8_text(&ss_bytes))?
        }
        Err(_) => Vec::new(),
    };

    let mut sheet_names: Vec<String> = Vec::new();
    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| PautaError::Config(format!("Entrada XLSX corrompida: {e}")))?;
        let name = entry.name().to_string();
        if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
            sheet_names.push(name);
        }
    }
    sheet_names.sort();

    if sheet_names.is_empty() {
        return Err(PautaError::Config("XLSX sem planilhas em xl/worksheets/.".into()));
    }

    let mut total_chars = 0usize;
    let mut chunks = Vec::new();
    for (i, sheet_path) in sheet_names.iter().enumerate() {
        let entry = archive
            .by_name(sheet_path)
            .map_err(|e| PautaError::Config(format!("Falha ao abrir {sheet_path}: {e}")))?;
        let remaining = MAX_FILE_BYTES.saturating_sub(total_unpacked);
        let cap = MAX_ENTRY_BYTES.min(remaining);
        let sheet_bytes = read_bounded(entry, cap)?;
        total_unpacked = total_unpacked.saturating_add(sheet_bytes.len() as u64);

        let sheet_text = parse_xlsx_sheet_xml(&decode_utf8_text(&sheet_bytes), &shared)?;
        total_chars = total_chars.saturating_add(sheet_text.chars().count());
        ensure_text_within_limit(total_chars)?;

        let label = format!("Planilha {}", i + 1);
        chunks.extend(split_chunks(&label, &sheet_text));
    }

    Ok(chunks)
}

/// Extrai trechos de normas a partir de `.txt`, `.md`, `.csv`, `.pdf`, `.docx` ou `.xlsx`,
/// aplicando limites reais de bytes lidos e de caracteres extraídos.
pub fn extract_norm_file(path: &Path) -> PautaResult<Vec<(String, String)>> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let file = File::open(path)?;
    let raw_bytes = read_bounded(file, MAX_FILE_BYTES)?;

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Documento");

    let chunks = match ext.as_str() {
        "txt" | "md" | "csv" => {
            let text = decode_utf8_text(&raw_bytes);
            ensure_text_within_limit(text.chars().count())?;
            split_chunks(stem, &text)
        }
        "pdf" => {
            let text = pdf_extract::extract_text(path).map_err(|e| {
                PautaError::Config(format!(
                    "Falha ao extrair texto do PDF (verifique se o PDF possui camada de texto): {e}"
                ))
            })?;
            ensure_text_within_limit(text.chars().count())?;
            split_chunks(stem, &text)
        }
        "docx" => extract_docx(&raw_bytes)?,
        "xlsx" => extract_xlsx(&raw_bytes)?,
        _ => {
            return Err(PautaError::Config(format!(
                "Formato não suportado para importação de norma: .{ext}"
            )));
        }
    };

    if chunks.is_empty() {
        return Err(PautaError::Config(
            "Nenhum texto legível foi encontrado no arquivo selecionado.".into(),
        ));
    }

    Ok(chunks)
}

fn json_str(obj: &serde_json::Map<String, serde_json::Value>, key: &str) -> String {
    obj.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Importa arquivo no formato `seed.json` (com `{ meta, passages }` ou objeto plano `{ title, ..., chunks/passages }`).
pub fn parse_seed_json_file(path: &Path) -> PautaResult<Vec<ImportedNormSpec>> {
    let file = File::open(path)?;
    let bytes = read_bounded(file, MAX_FILE_BYTES)?;
    let root: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| PautaError::Config(format!("Arquivo seed.json inválido: {e}")))?;

    let items = if let Some(arr) = root.as_array() {
        arr
    } else if let Some(arr) = root.get("norms").and_then(|v| v.as_array()) {
        arr
    } else if let Some(arr) = root.get("items").and_then(|v| v.as_array()) {
        arr
    } else {
        return Err(PautaError::Config(
            "seed.json deve conter uma lista JSON de normas.".into(),
        ));
    };

    let mut total_chars = 0usize;
    let mut specs = Vec::new();

    for entry in items {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let meta = obj
            .get("meta")
            .and_then(|v| v.as_object())
            .unwrap_or(obj);

        let title = json_str(meta, "title");
        let subject = {
            let s = json_str(meta, "subject");
            if s.is_empty() {
                "Normas Importadas".to_string()
            } else {
                s
            }
        };
        let source = json_str(meta, "source");
        if title.is_empty() || source.is_empty() {
            continue;
        }

        let state_raw = json_str(meta, "state");
        let state = if state_raw.is_empty() {
            NormState::Pendente
        } else {
            NormState::from_str(&state_raw)
        };
        let published = json_str(meta, "published");
        let effective = json_str(meta, "effective");
        let reviewed = json_str(meta, "reviewed");

        let raw_passages = obj
            .get("passages")
            .or_else(|| obj.get("chunks"))
            .and_then(|v| v.as_array());

        let mut chunks = Vec::new();
        if let Some(arr) = raw_passages {
            for p in arr {
                let Some(pobj) = p.as_object() else {
                    continue;
                };
                let locator = json_str(pobj, "locator");
                let text = json_str(pobj, "text");
                if text.is_empty() {
                    continue;
                }
                total_chars = total_chars.saturating_add(text.chars().count());
                ensure_text_within_limit(total_chars)?;
                for (sub_loc, sub_text) in split_chunks(&locator, &text) {
                    chunks.push(NormChunkInput {
                        locator: sub_loc,
                        text: sub_text,
                    });
                }
            }
        }

        if chunks.is_empty() {
            continue;
        }

        specs.push(ImportedNormSpec {
            title,
            subject,
            source,
            state,
            published,
            effective,
            reviewed,
            chunks,
        });
    }

    if specs.is_empty() {
        return Err(PautaError::Config(
            "Nenhuma norma válida encontrada no arquivo seed.json.".into(),
        ));
    }

    Ok(specs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    #[test]
    fn read_bounded_blocks_stream_and_zip_bomb_above_limit() {
        let oversized = vec![b'A'; 2048];
        let err = read_bounded(Cursor::new(&oversized), 1024).unwrap_err();
        assert!(err.to_string().contains("limite de segurança"));

        let exact = vec![b'B'; 1024];
        assert_eq!(read_bounded(Cursor::new(&exact), 1024).unwrap().len(), 1024);

        // Simula entrada ZIP altamente comprimida (50 KB de zeros ocupando poucas dezenas de bytes)
        let mut zip_buf = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut zip_buf);
            let opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated);
            writer.start_file("bomb.xml", opts).unwrap();
            writer.write_all(&vec![0u8; 50_000]).unwrap();
            writer.finish().unwrap();
        }
        let compressed = zip_buf.into_inner();
        assert!(compressed.len() < 1024);

        let mut archive = ZipArchive::new(Cursor::new(compressed)).unwrap();
        let entry = archive.by_name("bomb.xml").unwrap();
        let bomb_err = read_bounded(entry, 4096).unwrap_err();
        assert!(bomb_err.to_string().contains("limite de segurança"));
    }

    #[test]
    fn extracts_txt_md_and_splits_utf8_chunks_with_overlap() {
        let dir = tempdir().unwrap();
        let md_path = dir.path().join("nota_tecnica.md");
        let long_body = "Crédito presumido de CBS e IBS na transição tributária. ".repeat(60);
        std::fs::write(&md_path, &long_body).unwrap();

        let chunks = extract_norm_file(&md_path).unwrap();
        assert!(chunks.len() >= 2);
        assert!(chunks[0].0.contains("parte 1"));
        assert!(chunks[0].1.chars().count() <= CHUNK_TARGET_CHARS);
        assert!(chunks[1].1.contains("Crédito") || chunks[1].1.contains("transição"));
    }

    #[test]
    fn extracts_docx_text_safely() {
        let dir = tempdir().unwrap();
        let docx_path = dir.path().join("norma.docx");
        let file = File::create(&docx_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("word/document.xml", opts).unwrap();
        writer
            .write_all(
                r#"<?xml version="1.0" encoding="UTF-8"?>
                <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                  <w:body>
                    <w:p><w:r><w:t>Art. 47 da LC 214/2025: não cumulatividade plena.</w:t></w:r></w:p>
                    <w:p><w:r><w:t>Vedado crédito sobre uso e consumo pessoal.</w:t></w:r></w:p>
                  </w:body>
                </w:document>"#
                    .as_bytes(),
            )
            .unwrap();
        writer.finish().unwrap();

        let chunks = extract_norm_file(&docx_path).unwrap();
        assert_eq!(chunks.len(), 1);
        assert!(chunks[0].1.contains("não cumulatividade plena"));
        assert!(chunks[0].1.contains("uso e consumo pessoal"));
    }

    #[test]
    fn extracts_xlsx_with_shared_strings() {
        let dir = tempdir().unwrap();
        let xlsx_path = dir.path().join("tabela.xlsx");
        let file = File::create(&xlsx_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        writer.start_file("xl/sharedStrings.xml", opts).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
                  <si><t>Ano</t></si>
                  <si><t>CBS Teste</t></si>
                </sst>"#,
            )
            .unwrap();

        writer.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        writer
            .write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
                  <sheetData>
                    <row r="1">
                      <c r="A1" t="s"><v>0</v></c>
                      <c r="B1" t="s"><v>1</v></c>
                    </row>
                    <row r="2">
                      <c r="A2"><v>2026</v></c>
                      <c r="B2"><v>0.9</v></c>
                    </row>
                  </sheetData>
                </worksheet>"#,
            )
            .unwrap();
        writer.finish().unwrap();

        let chunks = extract_norm_file(&xlsx_path).unwrap();
        assert_eq!(chunks.len(), 1);
        assert!(chunks[0].1.contains("Ano | CBS Teste"));
        assert!(chunks[0].1.contains("2026 | 0.9"));
    }

    #[test]
    fn parses_synthetic_seed_json_in_nested_and_flat_formats() {
        let dir = tempdir().unwrap();
        let seed_path = dir.path().join("seed_sintetico.json");
        let payload = serde_json::json!([
            {
                "meta": {
                    "title": "Norma Sintética 1",
                    "subject": "Testes CBS",
                    "source": "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm",
                    "published": "2025-01-16",
                    "effective": "2025-01-16",
                    "reviewed": "2026-12-10"
                },
                "passages": [
                    {
                        "locator": "art. 47",
                        "text": "Trecho sintético sobre não cumulatividade."
                    }
                ]
            },
            {
                "title": "Norma Sintética 2",
                "subject": "Testes IBS",
                "source": "https://www.gov.br/receitafederal/pt-br/assuntos/orientacao-tributaria",
                "state": "conferida",
                "reviewed": "2026-12-10",
                "chunks": [
                    {
                        "locator": "seção 1",
                        "text": "Trecho plano de orientação."
                    }
                ]
            }
        ]);
        std::fs::write(&seed_path, serde_json::to_vec_pretty(&payload).unwrap()).unwrap();

        let specs = parse_seed_json_file(&seed_path).unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].title, "Norma Sintética 1");
        assert_eq!(specs[0].state, NormState::Pendente);
        assert_eq!(specs[0].chunks.len(), 1);
        assert_eq!(specs[1].state, NormState::Conferida);
    }
}
