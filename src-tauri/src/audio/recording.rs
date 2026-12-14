//! Gravação local da reunião: uma trilha por canal (Eu / Outros), em blocos cifrados.
//!
//! A captura grava aqui ANTES de entregar o áudio à transcrição, então uma queda da
//! transcrição não perde a reunião: dá para "Transcrever depois" a partir dos blocos.
//!
//! Formato de cada bloco (`000001.blk`), cifrado inteiro com DPAPI (`secrets::protect_bytes`):
//! `PAUTAREC1` e uma sequência de quadros `[início_ms u64 LE][tamanho u32 LE][PCM16 mono 24 kHz]`.
//! `início_ms` é o deslocamento desde o começo da reunião. A escrita é atômica
//! (arquivo `.tmp` renomeado), então um bloco nunca fica pela metade.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{PautaError, PautaResult};
use crate::meetings::TurnOrigin;
use crate::openai::realtime::BYTES_PER_SECOND;
use crate::secrets::{protect_bytes, unprotect_bytes};

const MAGIC: &[u8] = b"PAUTAREC1";
/// Cerca de 30 s de voz por bloco: perde no máximo isso se o app fechar de repente.
pub const BLOCK_BYTES: usize = 30 * BYTES_PER_SECOND as usize;

/// Trecho de voz gravado.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub start_ms: u64,
    pub pcm: Vec<u8>,
}

/// Pasta das gravações: `%APPDATA%\Pauta\recordings`.
pub fn recordings_dir() -> PautaResult<PathBuf> {
    Ok(crate::config::data_dir()?.join("recordings"))
}

pub fn meeting_dir(base: &Path, meeting_id: &str) -> PathBuf {
    // O id é um UUID gerado pelo Pauta; ainda assim, nada de separadores de caminho.
    let safe: String = meeting_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    base.join(safe)
}

pub fn track_name(origin: TurnOrigin) -> &'static str {
    match origin {
        TurnOrigin::Diretor => "eu",
        TurnOrigin::Outros => "outros",
    }
}

fn io(e: std::io::Error) -> PautaError {
    PautaError::Io(std::io::Error::new(e.kind(), format!("gravação local: {e}")))
}

/// Escreve uma trilha em blocos cifrados.
pub struct TrackWriter {
    dir: PathBuf,
    seq: u32,
    buf: Vec<u8>,
    audio_bytes: usize,
    pub total_bytes: u64,
}

impl TrackWriter {
    pub fn create(dir: PathBuf) -> PautaResult<Self> {
        fs::create_dir_all(&dir).map_err(io)?;
        // Continua a numeração se a pasta já tiver blocos (reunião retomada).
        let seq = block_files(&dir)?.len() as u32;
        Ok(Self { dir, seq, buf: MAGIC.to_vec(), audio_bytes: 0, total_bytes: 0 })
    }

    pub fn push(&mut self, start_ms: u64, pcm: &[u8]) -> PautaResult<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        self.buf.extend_from_slice(&start_ms.to_le_bytes());
        self.buf.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        self.buf.extend_from_slice(pcm);
        self.audio_bytes += pcm.len();
        self.total_bytes += pcm.len() as u64;
        if self.audio_bytes >= BLOCK_BYTES {
            self.flush()?;
        }
        Ok(())
    }

    pub fn flush(&mut self) -> PautaResult<()> {
        if self.audio_bytes == 0 {
            return Ok(());
        }
        self.seq += 1;
        let enc = protect_bytes(&self.buf)?;
        let path = self.dir.join(format!("{:06}.blk", self.seq));
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, enc).map_err(io)?;
        fs::rename(&tmp, &path).map_err(io)?;
        self.buf.truncate(MAGIC.len());
        self.audio_bytes = 0;
        Ok(())
    }
}

impl Drop for TrackWriter {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

fn block_files(dir: &Path) -> PautaResult<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(io)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "blk").unwrap_or(false))
        .collect();
    files.sort();
    Ok(files)
}

fn parse_block(raw: &[u8]) -> PautaResult<Vec<Frame>> {
    let bad = || PautaError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, "gravação local: bloco inválido"));
    let mut rest = raw.strip_prefix(MAGIC).ok_or_else(bad)?;
    let mut out = Vec::new();
    while !rest.is_empty() {
        if rest.len() < 12 {
            return Err(bad());
        }
        let start_ms = u64::from_le_bytes(rest[..8].try_into().unwrap());
        let len = u32::from_le_bytes(rest[8..12].try_into().unwrap()) as usize;
        rest = &rest[12..];
        if rest.len() < len {
            return Err(bad());
        }
        out.push(Frame { start_ms, pcm: rest[..len].to_vec() });
        rest = &rest[len..];
    }
    Ok(out)
}

/// Lê (e decifra) uma trilha inteira, em ordem.
pub fn read_track(dir: &Path) -> PautaResult<Vec<Frame>> {
    let mut frames = Vec::new();
    for f in block_files(dir)? {
        let raw = unprotect_bytes(&fs::read(&f).map_err(io)?)?;
        frames.extend(parse_block(&raw)?);
    }
    Ok(frames)
}

/// Segundos de voz gravados numa reunião (as duas trilhas somadas).
pub fn recorded_seconds(base: &Path, meeting_id: &str) -> f64 {
    let dir = meeting_dir(base, meeting_id);
    [TurnOrigin::Diretor, TurnOrigin::Outros]
        .iter()
        .filter_map(|o| read_track(&dir.join(track_name(*o))).ok())
        .flatten()
        .map(|f| f.pcm.len() as f64 / BYTES_PER_SECOND)
        .sum()
}

pub fn has_recording(base: &Path, meeting_id: &str) -> bool {
    let dir = meeting_dir(base, meeting_id);
    [TurnOrigin::Diretor, TurnOrigin::Outros]
        .iter()
        .any(|o| block_files(&dir.join(track_name(*o))).map(|v| !v.is_empty()).unwrap_or(false))
}

pub fn delete_recording(base: &Path, meeting_id: &str) -> PautaResult<()> {
    let dir = meeting_dir(base, meeting_id);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(io)?;
    }
    Ok(())
}

/// Apaga gravações de reuniões que não existem mais (excluídas ou vencidas nos 90 dias).
pub fn sweep(base: &Path, still_exists: impl Fn(&str) -> bool) -> PautaResult<usize> {
    if !base.exists() {
        return Ok(0);
    }
    let mut n = 0;
    for e in fs::read_dir(base).map_err(io)?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if e.path().is_dir() && !still_exists(&name) {
            fs::remove_dir_all(e.path()).map_err(io)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Agrupa trechos em falas: um silêncio maior que `gap_ms` começa uma fala nova.
pub fn utterances(frames: &[Frame], gap_ms: u64) -> Vec<Frame> {
    let mut out: Vec<Frame> = Vec::new();
    for f in frames {
        if let Some(last) = out.last_mut() {
            let last_end = last.start_ms + (last.pcm.len() as f64 / BYTES_PER_SECOND * 1000.0) as u64;
            if f.start_ms.saturating_sub(last_end) <= gap_ms {
                last.pcm.extend_from_slice(&f.pcm);
                continue;
            }
        }
        out.push(f.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_encrypted_blocks_and_reads_them_back_in_order() {
        let base = tempfile::tempdir().unwrap();
        let dir = meeting_dir(base.path(), "m-1").join("outros");
        {
            let mut w = TrackWriter::create(dir.clone()).unwrap();
            // ~65 s de "voz" em trechos de 1 s: 3 blocos (30 + 30 + 5).
            for i in 0..65u64 {
                w.push(i * 1000, &vec![(i % 200) as u8 + 1; BYTES_PER_SECOND as usize]).unwrap();
            }
        } // Drop grava o resto
        let files = block_files(&dir).unwrap();
        assert_eq!(files.len(), 3);
        let raw = fs::read(&files[0]).unwrap();
        assert!(!raw.windows(MAGIC.len()).any(|w| w == MAGIC), "bloco gravado sem cifra");

        let frames = read_track(&dir).unwrap();
        assert_eq!(frames.len(), 65);
        assert_eq!(frames[64].start_ms, 64_000);
        assert_eq!(frames[3].pcm[0], 4);
        assert!((recorded_seconds(base.path(), "m-1") - 65.0).abs() < 1e-9);
        assert!(has_recording(base.path(), "m-1"));
    }

    #[test]
    fn reopening_a_track_continues_numbering() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("m").join("eu");
        TrackWriter::create(dir.clone()).unwrap().push(0, &[1, 2]).unwrap();
        TrackWriter::create(dir.clone()).unwrap().push(5000, &[3, 4]).unwrap();
        let frames = read_track(&dir).unwrap();
        assert_eq!(frames.iter().map(|f| f.start_ms).collect::<Vec<_>>(), vec![0, 5000]);
    }

    #[test]
    fn sweep_and_delete_remove_audio_of_gone_meetings() {
        let base = tempfile::tempdir().unwrap();
        for id in ["keep", "gone"] {
            TrackWriter::create(meeting_dir(base.path(), id).join("eu")).unwrap().push(0, &[1]).unwrap();
        }
        assert_eq!(sweep(base.path(), |id| id == "keep").unwrap(), 1);
        assert!(has_recording(base.path(), "keep") && !has_recording(base.path(), "gone"));
        delete_recording(base.path(), "keep").unwrap();
        assert!(!has_recording(base.path(), "keep"));
        assert_eq!(meeting_dir(base.path(), "../x\\y"), base.path().join("xy"));
    }

    #[test]
    fn utterances_split_on_silence() {
        let f = |ms: u64, secs: f64| Frame { start_ms: ms, pcm: vec![0; (secs * BYTES_PER_SECOND) as usize] };
        // 0–1 s e 1,2–2 s juntos (pausa de 200 ms); 5 s começa outra fala.
        let u = utterances(&[f(0, 1.0), f(1200, 0.8), f(5000, 1.0)], 700);
        assert_eq!(u.len(), 2);
        assert_eq!(u[0].start_ms, 0);
        assert!((u[0].pcm.len() as f64 / BYTES_PER_SECOND - 1.8).abs() < 1e-9);
        assert_eq!(u[1].start_ms, 5000);
    }
}
