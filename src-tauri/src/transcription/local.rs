//! Motores locais: whisper.cpp via `whisper-rs` (feature `whisper`) e Parakeet via
//! sherpa-onnx (feature `parakeet`).
//!
//! Ao vivo, junta os trechos de voz de um canal até uma pausa (ou 15 s) e transcreve
//! cada fala numa thread de bloqueio. No whisper, o vocabulário tributário entra como
//! `initial_prompt` e o idioma é fixo em português; o Parakeet detecta o idioma sozinho.
//!
//! Sem as features, o motor existe mas recusa abrir com uma mensagem clara, e as
//! Preferências oferecem só a OpenAI.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use super::{BoxFuture, LocalEngine, TranscriptionEngine};
use crate::audio::recording::Frame;
use crate::error::{PautaError, PautaResult};
use crate::openai::realtime::{RealtimeEvent, BYTES_PER_SECOND};
#[cfg(feature = "whisper")]
use crate::openai::realtime::TAX_VOCABULARY_PROMPT;

/// Há algum motor local nesta compilação?
pub const AVAILABLE: bool = cfg!(feature = "whisper") || cfg!(feature = "parakeet");

/// Este motor está nesta compilação?
pub const fn compiled(engine: LocalEngine) -> bool {
    match engine {
        LocalEngine::WhisperCpu => cfg!(feature = "whisper"),
        LocalEngine::Parakeet => cfg!(feature = "parakeet"),
    }
}

/// Metade dos núcleos: com todos ocupados a janela do app para de responder (cliques em
/// Pausar e Encerrar ficavam sem efeito no teste do Sandbox).
#[cfg(any(feature = "whisper", feature = "parakeet"))]
fn threads() -> i32 {
    (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) / 2).clamp(1, 6) as i32
}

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

#[derive(Clone)]
enum Backend {
    #[cfg(feature = "whisper")]
    Whisper(std::sync::Arc<whisper_rs::WhisperContext>),
    #[cfg(feature = "parakeet")]
    Parakeet(std::sync::Arc<sherpa_onnx::OfflineRecognizer>),
    /// Só nas compilações sem nenhum motor local: `load_*` nunca o devolve.
    #[cfg(not(any(feature = "whisper", feature = "parakeet")))]
    #[allow(dead_code)]
    None,
}

pub struct LocalAsrEngine {
    backend: Backend,
    /// Segundos de áudio transcritos e segundos gastos: a velocidade real neste computador.
    measured: Mutex<(f64, f64)>,
}

impl LocalAsrEngine {
    #[cfg(any(feature = "whisper", feature = "parakeet"))]
    fn new(backend: Backend) -> Self {
        Self { backend, measured: Mutex::new((0.0, 0.0)) }
    }

    /// Carrega o Parakeet da pasta do modelo (`models::parakeet_dir`).
    pub fn load_parakeet(dir: &Path) -> PautaResult<Self> {
        #[cfg(feature = "parakeet")]
        {
            let file = |n: &str| Some(dir.join(n).to_string_lossy().into_owned());
            let mut c = sherpa_onnx::OfflineRecognizerConfig::default();
            c.model_config.transducer.encoder = file("encoder.int8.onnx");
            c.model_config.transducer.decoder = file("decoder.int8.onnx");
            c.model_config.transducer.joiner = file("joiner.int8.onnx");
            c.model_config.tokens = file("tokens.txt");
            c.model_config.model_type = Some("nemo_transducer".into());
            c.model_config.num_threads = threads();
            let rec = sherpa_onnx::OfflineRecognizer::create(&c)
                .ok_or_else(|| PautaError::Config("não foi possível abrir o modelo do Parakeet. Baixe-o de novo em Preferências.".into()))?;
            Ok(Self::new(Backend::Parakeet(std::sync::Arc::new(rec))))
        }
        #[cfg(not(feature = "parakeet"))]
        {
            let _ = dir;
            Err(PautaError::Config("esta versão do Pauta foi compilada sem o Parakeet.".into()))
        }
    }

    /// Carrega o modelo do whisper (centenas de MB): faça uma vez por reunião e compartilhe.
    pub fn load_whisper(model_path: &Path) -> PautaResult<Self> {
        #[cfg(feature = "whisper")]
        {
            let ctx = whisper_rs::WhisperContext::new_with_params(model_path, whisper_rs::WhisperContextParameters::default())
                .map_err(|e| PautaError::Config(format!("não foi possível abrir o modelo local: {e}")))?;
            Ok(Self::new(Backend::Whisper(std::sync::Arc::new(ctx))))
        }
        #[cfg(not(feature = "whisper"))]
        {
            let _ = model_path;
            Err(PautaError::Config(
                "esta versão do Pauta foi compilada sem o motor local (whisper). Escolha a OpenAI nas Preferências.".into(),
            ))
        }
    }

    async fn transcribe(&self, pcm: Vec<u8>) -> PautaResult<String> {
        let audio_s = pcm.len() as f64 / BYTES_PER_SECOND;
        let t = Instant::now();
        let backend = self.backend.clone();
        // No runtime de quem chama: na fila, as threads de bloqueio têm prioridade baixa.
        let text = tokio::task::spawn_blocking(move || backend.transcribe(&pcm24k_to_f32_16k(&pcm)))
            .await
            .map_err(|e| PautaError::Internal(e.to_string()))??;
        let mut m = self.measured.lock().unwrap();
        m.0 += audio_s;
        m.1 += t.elapsed().as_secs_f64();
        Ok(text)
    }
}

impl Backend {
    fn transcribe(&self, samples: &[f32]) -> PautaResult<String> {
        match self {
            #[cfg(feature = "whisper")]
            Backend::Whisper(ctx) => whisper_text(ctx, samples),
            #[cfg(feature = "parakeet")]
            Backend::Parakeet(rec) => {
                let stream = rec.create_stream();
                stream.accept_waveform(16_000, samples);
                rec.decode(&stream);
                Ok(stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default())
            }
            #[cfg(not(any(feature = "whisper", feature = "parakeet")))]
            Backend::None => {
                let _ = samples;
                Err(PautaError::Config("motor local indisponível nesta versão.".into()))
            }
        }
    }
}

#[cfg(feature = "whisper")]
fn whisper_text(ctx: &whisper_rs::WhisperContext, samples: &[f32]) -> PautaResult<String> {
    let mut state = ctx.create_state().map_err(|e| PautaError::Internal(format!("whisper: {e}")))?;
    let mut params = whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("pt"));
    params.set_initial_prompt(TAX_VOCABULARY_PROMPT);
    params.set_no_context(true);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_n_threads(threads());
    state.full(params, samples).map_err(|e| PautaError::Internal(format!("whisper: {e}")))?;
    let mut text = String::new();
    for seg in state.as_iter() {
        if let Ok(t) = seg.to_str_lossy() {
            text.push_str(&t);
        }
    }
    Ok(text.trim().to_string())
}

impl TranscriptionEngine for LocalAsrEngine {
    fn label(&self) -> &'static str {
        match self.backend {
            #[cfg(feature = "whisper")]
            Backend::Whisper(_) => "whisper",
            #[cfg(feature = "parakeet")]
            Backend::Parakeet(_) => "parakeet",
            #[cfg(not(any(feature = "whisper", feature = "parakeet")))]
            Backend::None => "nenhum",
        }
    }

    fn billed(&self) -> bool {
        false
    }

    fn prefers_blocks(&self) -> bool {
        true
    }

    fn measured(&self) -> Option<(f64, f64)> {
        Some(*self.measured.lock().unwrap())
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

    /// Modelo real (672 MB), baixado pelo CI: pasta em PAUTA_PARAKEET_DIR, com os áudios
    /// de exemplo do próprio modelo em `test_wavs`.
    #[cfg(feature = "parakeet")]
    #[tokio::test]
    #[ignore = "precisa do modelo do Parakeet em PAUTA_PARAKEET_DIR"]
    async fn parakeet_transcribes_real_speech() {
        let dir = std::path::PathBuf::from(std::env::var("PAUTA_PARAKEET_DIR").unwrap());
        // Nome de usuário com acento é comum: o caminho do modelo passa por ele.
        let tmp = tempfile::tempdir().unwrap();
        let accented = tmp.path().join("José Conceição");
        std::fs::create_dir_all(&accented).unwrap();
        for (f, _) in crate::transcription::models::PARAKEET_FILES {
            std::fs::copy(dir.join(f), accented.join(f)).unwrap();
        }
        let wav = std::fs::read(dir.join("en.wav")).unwrap();
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 24_000, "mesmo formato das gravações do Pauta");
        let data = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
        let pcm = wav[data..].to_vec();
        let engine = LocalAsrEngine::load_parakeet(&accented).unwrap();
        let out = engine.transcribe_batch(&[Frame { start_ms: 0, pcm }]).await.unwrap();
        let (audio, took) = engine.measured().unwrap();
        println!("PARAKEET {audio:.1} s de audio em {took:.1} s: {}", out[0]);
        assert!(out[0].split_whitespace().count() > 5, "{out:?}");
    }

    #[cfg(not(feature = "whisper"))]
    #[test]
    fn without_feature_the_engine_refuses_with_a_clear_message() {
        let err = LocalAsrEngine::load_whisper(Path::new("x.bin")).err().unwrap().to_string();
        assert!(err.contains("sem o motor local"), "{err}");
        assert!(!compiled(LocalEngine::WhisperCpu));
    }
}
