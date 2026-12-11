use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::PautaResult;

/// Extensões cuja abertura direta é sempre bloqueada por segurança.
const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe",
    "msi",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "bat",
    "cmd",
    "com",
    "scr",
    "pif",
    "cpl",
    "js",
    "jse",
    "vbs",
    "vbe",
    "wsf",
    "wsh",
    "ps1",
    "psm1",
    "psd1",
    "hta",
    "lnk",
    "url",
    "reg",
    "msc",
    "jar",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "dll",
    "sys",
    "inf",
    "application",
    "gadget",
    "chm",
    "xll",
    "xlam",
    "ppam",
    "one",
    "onepkg",
    "wsc",
    "ws",
    "scf",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "appref-ms",
    "msp",
    "mst",
    "cab",
    "ps1xml",
    "psc1",
    "vsto",
    "xbap",
];

/// Extensões que exigem confirmação explícita antes de abrir.
const CONFIRM_EXTENSIONS: &[&str] = &[
    "html", "htm", "svg", "xml", "docm", "xlsm", "pptm", "dotm", "xltm", "potm", "ppsm", "sldm",
    "mht", "mhtml", "xhtml",
];

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentPolicy {
    Allow,
    Confirm,
    Block,
}

/// Extrai a extensão real do anexo: última extensão após remover pontos e espaços no fim.
/// Ex.: "fatura.pdf.exe... " -> Some("exe").
pub fn extract_real_extension(filename: &str) -> Option<String> {
    let trimmed = filename.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let base = trimmed
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(trimmed);
    let (_, ext) = base.rsplit_once('.')?;
    let clean = ext.trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_ascii_lowercase())
    }
}

pub fn classify_attachment(filename: &str) -> (AttachmentPolicy, Option<String>) {
    let ext = extract_real_extension(filename);
    let Some(ref e) = ext else {
        return (AttachmentPolicy::Allow, None);
    };
    if BLOCKED_EXTENSIONS.contains(&e.as_str()) {
        return (AttachmentPolicy::Block, ext);
    }
    if CONFIRM_EXTENSIONS.contains(&e.as_str()) {
        return (AttachmentPolicy::Confirm, ext);
    }
    (AttachmentPolicy::Allow, ext)
}

/// Higieniza nome de arquivo para Windows:
/// - remove separadores e caracteres inválidos;
/// - remove pontos e espaços finais;
/// - trata nomes reservados do Windows (CON, NUL, COM1, LPT1 etc.);
/// - nomes vazios ou compostos só de pontos viram "anexo.bin".
pub fn sanitize_windows_filename(raw: &str) -> String {
    let base = raw.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(raw);
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();

    let trimmed = cleaned
        .trim()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());

    if trimmed.is_empty() || trimmed.chars().all(|c| c == '.' || c == '_') {
        return "anexo.bin".to_string();
    }

    // No Windows, "CON.txt" também é reservado (a verificação usa o radical antes do primeiro ponto).
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if WINDOWS_RESERVED_NAMES.contains(&stem.to_ascii_lowercase().as_str()) {
        return format!("_{trimmed}");
    }

    trimmed.to_string()
}

pub const ZONE_IDENTIFIER_CONTENT: &str = "[ZoneTransfer]\r\nZoneId=3\r\n";

/// Grava o fluxo alternativo NTFS `<arquivo>:Zone.Identifier` (Mark of the Web, ZoneId=3)
/// para manter SmartScreen e Modo de Exibição Protegido do Office ativos.
#[cfg(windows)]
pub fn write_zone_identifier(file_path: &Path) -> PautaResult<()> {
    let mut ads = file_path.as_os_str().to_os_string();
    ads.push(":Zone.Identifier");
    fs::write(PathBuf::from(ads), ZONE_IDENTIFIER_CONTENT)?;
    Ok(())
}

#[cfg(not(windows))]
pub fn write_zone_identifier(_file_path: &Path) -> PautaResult<()> {
    Ok(())
}

/// Grava o anexo com nome higienizado + Mark of the Web (`Zone.Identifier` no Windows).
pub fn write_attachment_safely(dir: &Path, raw_filename: &str, content: &[u8]) -> PautaResult<PathBuf> {
    fs::create_dir_all(dir)?;
    let safe_name = sanitize_windows_filename(raw_filename);
    let target = dir.join(safe_name);
    fs::write(&target, content)?;
    write_zone_identifier(&target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_executables_double_extensions_and_trailing_dots() {
        assert_eq!(classify_attachment("fatura.pdf.exe").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("fatura.pdf.exe...  ").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("script.PS1 ").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("instalador.msixbundle").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("atalho.lnk.").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("disco.vhdx").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("macro.hta").0, AttachmentPolicy::Block);
        assert_eq!(classify_attachment("biblioteca.dll").0, AttachmentPolicy::Block);

        for ext in [
            "chm",
            "xll",
            "xlam",
            "ppam",
            "one",
            "onepkg",
            "wsc",
            "ws",
            "scf",
            "settingcontent-ms",
            "library-ms",
            "search-ms",
            "appref-ms",
            "msp",
            "mst",
            "cab",
            "ps1xml",
            "psc1",
            "vsto",
            "xbap",
        ] {
            let name = format!("doc.pdf.{ext}..");
            assert_eq!(
                classify_attachment(&name).0,
                AttachmentPolicy::Block,
                "esperava Block para {name}"
            );
        }
    }

    #[test]
    fn requires_confirmation_for_active_documents_and_markup() {
        for name in [
            "pagina.html",
            "aviso.htm",
            "logo.svg",
            "nfe.xml",
            "contrato.docm",
            "planilha.xlsm",
            "apresentacao.pptm",
            "relatorio.XLSM.. ",
            "modelo.dotm",
            "planilha.xltm",
            "slides.potm",
            "show.ppsm",
            "slide.sldm",
            "arquivo.mht",
            "arquivo.mhtml",
            "pagina.xhtml",
        ] {
            assert_eq!(
                classify_attachment(name).0,
                AttachmentPolicy::Confirm,
                "esperava Confirm para {name}"
            );
        }
    }

    #[test]
    fn allows_regular_documents() {
        assert_eq!(classify_attachment("minuta_v3.pdf").0, AttachmentPolicy::Allow);
        assert_eq!(classify_attachment("creditos_nov.xlsx").0, AttachmentPolicy::Allow);
        assert_eq!(classify_attachment("sem_extensao").0, AttachmentPolicy::Allow);
    }

    #[test]
    fn sanitizes_reserved_windows_names_and_empty_or_dots() {
        assert_eq!(sanitize_windows_filename("CON"), "_CON");
        assert_eq!(sanitize_windows_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_windows_filename("COM1.pdf"), "_COM1.pdf");
        assert_eq!(sanitize_windows_filename("LPT9.xlsx"), "_LPT9.xlsx");
        assert_eq!(sanitize_windows_filename(""), "anexo.bin");
        assert_eq!(sanitize_windows_filename("..."), "anexo.bin");
        assert_eq!(sanitize_windows_filename(" . . "), "anexo.bin");
        assert_eq!(sanitize_windows_filename("minuta.pdf...  "), "minuta.pdf");
        assert_eq!(sanitize_windows_filename("..\\..\\fatura:1?.pdf"), "fatura_1_.pdf");
    }

    #[cfg(windows)]
    #[test]
    fn writes_ntfs_zone_identifier_mark_of_the_web() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_attachment_safely(dir.path(), "minuta.pdf", b"%PDF-1.4").unwrap();
        let mut ads = path.as_os_str().to_os_string();
        ads.push(":Zone.Identifier");
        let content = fs::read_to_string(PathBuf::from(ads)).unwrap();
        assert_eq!(content, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}
