//! Motores de transcrição atrás de uma interface única.
//!
//! - **Local** (padrão quando compilado com a feature `whisper`): whisper.cpp no próprio
//!   computador. Nenhum áudio sai da máquina e não há custo por hora.
//! - **OpenAI Realtime**: envia o áudio à OpenAI (custo por minuto, precisa de créditos).
//!
//! A reunião ao vivo (`live.rs`) e o "Transcrever depois" só falam com `TranscriptionEngine`.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::audio::recording::Frame;
use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::openai::realtime::{run_channel, ChannelConfig, RealtimeEvent};

pub mod local;
pub mod models;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Um motor de transcrição.
pub trait TranscriptionEngine: Send + Sync {
    /// Nome para mensagens ("local", "OpenAI").
    fn label(&self) -> &'static str;

    /// O motor cobra pelo áudio (entra no teto de gastos)?
    fn billed(&self) -> bool {
        true
    }

    /// Ao vivo: consome PCM16 24 kHz de um canal até ele fechar e publica os textos.
    /// Um erro devolvido é uma queda: quem chamou decide reconectar.
    fn run_live<'a>(
        &'a self,
        audio: &'a mut mpsc::Receiver<Vec<u8>>,
        events: mpsc::Sender<RealtimeEvent>,
    ) -> BoxFuture<'a, PautaResult<()>>;

    /// Em lote: transcreve falas já gravadas e devolve os textos na mesma ordem.
    fn transcribe_batch<'a>(&'a self, utterances: &'a [Frame]) -> BoxFuture<'a, PautaResult<Vec<String>>>;
}

// ---------- OpenAI Realtime ----------

pub struct OpenAiRealtimeEngine {
    pub cfg: ChannelConfig,
}

impl TranscriptionEngine for OpenAiRealtimeEngine {
    fn label(&self) -> &'static str {
        "OpenAI"
    }

    fn run_live<'a>(
        &'a self,
        audio: &'a mut mpsc::Receiver<Vec<u8>>,
        events: mpsc::Sender<RealtimeEvent>,
    ) -> BoxFuture<'a, PautaResult<()>> {
        Box::pin(async move { run_channel(self.cfg.clone(), audio, events).await.map(|_| ()) })
    }

    fn transcribe_batch<'a>(&'a self, utterances: &'a [Frame]) -> BoxFuture<'a, PautaResult<Vec<String>>> {
        Box::pin(transcribe_utterances_realtime(self.cfg.clone(), utterances))
    }
}

/// Envia falas já gravadas a uma conexão Realtime, uma por vez, com a pausa que dispara
/// o commit entre elas. Devolve os textos na ordem em que chegaram.
async fn transcribe_utterances_realtime(cfg: ChannelConfig, utts: &[Frame]) -> PautaResult<Vec<String>> {
    let (audio_tx, mut audio_rx) = mpsc::channel::<Vec<u8>>(64);
    let (ev_tx, mut ev_rx) = mpsc::channel::<RealtimeEvent>(256);
    let pause = cfg.silence_commit + std::time::Duration::from_millis(200);
    let chunks: Vec<Vec<Vec<u8>>> = utts.iter().map(|u| u.pcm.chunks(4_800).map(|c| c.to_vec()).collect()).collect();
    let feeder = tokio::spawn(async move {
        for utt in chunks {
            for c in utt {
                if audio_tx.send(c).await.is_err() {
                    return;
                }
            }
            tokio::time::sleep(pause).await;
        }
    });
    let collector = tokio::spawn(async move {
        let mut texts = Vec::new();
        let mut errors = Vec::new();
        while let Some(ev) = ev_rx.recv().await {
            match ev {
                RealtimeEvent::Final { text, .. } => texts.push(text),
                RealtimeEvent::Error { message } => errors.push(message),
                _ => {}
            }
        }
        (texts, errors)
    });
    let result = run_channel(cfg, &mut audio_rx, ev_tx).await;
    feeder.abort();
    let (texts, errors) = collector.await.map_err(|e| PautaError::Internal(e.to_string()))?;
    result?;
    if texts.is_empty() {
        if let Some(e) = errors.into_iter().next() {
            return Err(PautaError::Api(e));
        }
    }
    Ok(texts)
}

// ---------- Preferências ----------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Local,
    Openai,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TranscriptionSettings {
    pub engine: EngineKind,
    /// Modelo do whisper (`base`, `small`, `medium`).
    pub local_model: models::WhisperModel,
    /// Economia: só o canal Outros vai ao vivo; o canal Eu é transcrito no fim da reunião
    /// a partir da gravação local.
    pub live_only_others: bool,
}

impl Default for TranscriptionSettings {
    fn default() -> Self {
        Self {
            // Local-first quando o motor local está nesta compilação.
            engine: if local::AVAILABLE { EngineKind::Local } else { EngineKind::Openai },
            local_model: models::WhisperModel::Small,
            live_only_others: false,
        }
    }
}

const SETTINGS_KEY: &str = "transcription_settings";

impl Database {
    pub fn get_transcription_settings(&self) -> PautaResult<TranscriptionSettings> {
        let conn = self.lock()?;
        let raw: Option<String> = conn
            .query_row("SELECT value FROM app_preferences WHERE key = ?1", params![SETTINGS_KEY], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn set_transcription_settings(&self, s: &TranscriptionSettings) -> PautaResult<()> {
        let json = serde_json::to_string(s).map_err(|e| PautaError::Internal(e.to_string()))?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_preferences (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SETTINGS_KEY, json],
        )?;
        Ok(())
    }
}

/// Custo estimado por hora de reunião, conforme o motor (para a interface).
/// `channels_live` = quantos canais vão ao vivo (2, ou 1 com "só a outra parte").
pub fn estimated_cost_per_hour(engine: EngineKind, usd_per_audio_minute: f64, channels_live: u32) -> f64 {
    match engine {
        EngineKind::Local => 0.0,
        // Só a voz é enviada (o silêncio é cortado antes); a estimativa conservadora
        // considera a hora inteira de cada canal ao vivo.
        EngineKind::Openai => usd_per_audio_minute * 60.0 * channels_live as f64,
    }
}

/// Caminho do modelo local escolhido, se já foi baixado.
pub fn local_model_path(model: models::WhisperModel) -> PautaResult<Option<PathBuf>> {
    let p = models::model_path(&models::models_dir()?, model);
    Ok(p.exists().then_some(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_default_follows_build() {
        let db = Database::open_in_memory().unwrap();
        let d = db.get_transcription_settings().unwrap();
        assert_eq!(d.engine == EngineKind::Local, local::AVAILABLE);
        let s = TranscriptionSettings { engine: EngineKind::Openai, local_model: models::WhisperModel::Base, live_only_others: true };
        db.set_transcription_settings(&s).unwrap();
        assert_eq!(db.get_transcription_settings().unwrap(), s);
    }

    #[test]
    fn cost_per_hour_is_zero_locally() {
        assert_eq!(estimated_cost_per_hour(EngineKind::Local, 0.017, 2), 0.0);
        assert!((estimated_cost_per_hour(EngineKind::Openai, 0.017, 2) - 2.04).abs() < 1e-9);
        assert!((estimated_cost_per_hour(EngineKind::Openai, 0.017, 1) - 1.02).abs() < 1e-9);
    }
}
