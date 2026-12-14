//! Motor local: whisper.cpp via `whisper-rs` (feature `whisper`).
//!
//! Ao vivo, junta os trechos de voz de um canal até uma pausa (ou 15 s) e transcreve
//! cada fala numa thread de bloqueio. O vocabulário tributário entra como
//! `initial_prompt` e o idioma é fixo em português.
//!
//! Sem a feature, o motor existe mas recusa abrir com uma mensagem clara, e as
//! Preferências oferecem só a OpenAI.

use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc;

use super::{BoxFuture, TranscriptionEngine};
use crate::audio::recording::Frame;
use crate::error::{PautaError, PautaResult};
use crate::openai::realtime::{RealtimeEvent, BYTES_PER_SECOND};
#[cfg(feature = "whisper")]
use crate::openai::realtime::TAX_VOCABULARY_PROMPT;

/// O motor local está nesta compilação?
pub const AVAILABLE: bool = cfg!(feature = "whisper");

/// Pausa que fecha uma fala e fala máxima antes de transcrever mesmo sem pausa.
const SILENCE: Duration = Duration::from_millis(700);
const MAX_UTTERANCE_BYTES: usize = 15 * BYTES_PER_SECOND as usize;

/// PCM16 LE mono 24 kHz -> f32 mono 16 kHz (o que o whisper espera).
pub fn pcm24k_to_f32_16k(pcm: &[u8]) -> Vec<f32> {
    let src: Vec<f32> = pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
    if src.is_empty() {
        return src;
    }
    let out_len = src.len() * 2 / 3;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * 1.5;
            let j = pos.floor() as usize;
            let frac = (pos - j as f64) as f32;
            let a = src[j];
            let b = *src.get(j + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

pub struct LocalWhisperEngine {
    #[cfg(feature = "whisper")]
    ctx: std::sync::Arc<whisper_rs::WhisperContext>,
}

impl LocalWhisperEngine {
    /// Carrega o modelo (centenas de MB): faça uma vez por reunião e compartilhe.
    pub fn load(model_path: &Path) -> PautaResult<Self> {
        #[cfg(feature = "whisper")]
        {
            let ctx = whisper_rs::WhisperContext::new_with_params(model_path, whisper_rs::WhisperContextParameters::default())
                .map_err(|e| PautaError::Config(format!("não foi possível abrir o modelo local: {e}")))?;
            Ok(Self { ctx: std::sync::Arc::new(ctx) })
        }
        #[cfg(not(feature = "whisper"))]
        {
            let _ = model_path;
            Err(PautaError::Config(
                "esta versão do Pauta foi compilada sem o motor local (whisper). Escolha a OpenAI nas Preferências.".into(),
            ))
        }
    }

    #[cfg(feature = "whisper")]
    async fn transcribe(&self, pcm: Vec<u8>) -> PautaResult<String> {
        let ctx = self.ctx.clone();
        tokio::task::spawn_blocking(move || -> PautaResult<String> {
            let samples = pcm24k_to_f32_16k(&pcm);
            let mut state = ctx.create_state().map_err(|e| PautaError::Internal(format!("whisper: {e}")))?;
            let mut params = whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy { best_of: 1 });
            params.set_language(Some("pt"));
            params.set_initial_prompt(TAX_VOCABULARY_PROMPT);
            params.set_no_context(true);
            params.set_print_progress(false);
            params.set_print_realtime(false);
            params.set_print_special(false);
            params.set_print_timestamps(false);
            // Metade dos núcleos: com todos ocupados a janela do app para de responder
            // (cliques em Pausar e Encerrar ficavam sem efeito no teste do Sandbox).
            let threads = (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 2).clamp(1, 6) as i32;
            params.set_n_threads(threads);
            state.full(params, &samples).map_err(|e| PautaError::Internal(format!("whisper: {e}")))?;
            let mut text = String::new();
            for seg in state.as_iter() {
                if let Ok(t) = seg.to_str_lossy() {
                    text.push_str(&t);
                }
            }
            Ok(text.trim().to_string())
        })
        .await
        .map_err(|e| PautaError::Internal(e.to_string()))?
    }

    #[cfg(not(feature = "whisper"))]
    async fn transcribe(&self, _pcm: Vec<u8>) -> PautaResult<String> {
        Err(PautaError::Config("motor local indisponível nesta versão.".into()))
    }
}

impl TranscriptionEngine for LocalWhisperEngine {
    fn label(&self) -> &'static str {
        "local"
    }

    fn billed(&self) -> bool {
        false
    }

    fn prefers_blocks(&self) -> bool {
        true
    }

    fn run_live<'a>(
        &'a self,
        audio: &'a mut mpsc::Receiver<Vec<u8>>,
        events: mpsc::Sender<RealtimeEvent>,
    ) -> BoxFuture<'a, PautaResult<()>> {
        Box::pin(async move {
            let mut buf: Vec<u8> = Vec::new();
            let mut n = 0u64;
            loop {
                let chunk = tokio::time::timeout(SILENCE, audio.recv()).await;
                let (flush, done) = match chunk {
                    Ok(Some(pcm)) => {
                        buf.extend_from_slice(&pcm);
                        (buf.len() >= MAX_UTTERANCE_BYTES, false)
                    }
                    Ok(None) => (true, true),
                    Err(_) => (!buf.is_empty(), false),
                };
                if flush && !buf.is_empty() {
                    let text = self.transcribe(std::mem::take(&mut buf)).await?;
                    if !text.is_empty() {
                        n += 1;
                        let _ = events.send(RealtimeEvent::Final { item_id: format!("local-{n}"), text }).await;
                    }
                }
                if done {
                    return Ok(());
                }
            }
        })
    }

    fn transcribe_batch<'a>(&'a self, utterances: &'a [Frame]) -> BoxFuture<'a, PautaResult<Vec<String>>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(utterances.len());
            for u in utterances {
                out.push(self.transcribe(u.pcm.clone()).await?);
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_24k_pcm16_to_16k_float() {
        // 3 amostras a 24 kHz viram 2 a 16 kHz; valores normalizados em [-1, 1].
        let pcm: Vec<u8> = [16384i16, -16384, 0, 32767, 0, -32768].iter().flat_map(|v| v.to_le_bytes()).collect();
        let out = pcm24k_to_f32_16k(&pcm);
        assert_eq!(out.len(), 4);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!(out.iter().all(|v| (-1.0..=1.0).contains(v)));
        assert!(pcm24k_to_f32_16k(&[]).is_empty());
    }

    #[cfg(not(feature = "whisper"))]
    #[test]
    fn without_feature_the_engine_refuses_with_a_clear_message() {
        let err = LocalWhisperEngine::load(Path::new("x.bin")).err().unwrap().to_string();
        assert!(err.contains("sem o motor local"), "{err}");
        assert!(!AVAILABLE);
    }
}
