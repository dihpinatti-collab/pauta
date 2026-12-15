//! Motores de transcrição atrás de uma interface única.
//!
//! - **Local** (padrão quando compilado com a feature `whisper`): whisper.cpp no próprio
//!   computador. Nenhum áudio sai da máquina e não há custo por hora.
//! - **OpenAI Realtime**: envia o áudio à OpenAI (custo por minuto, precisa de créditos).
//! - **Nuvem por trechos**: cada fala vai, ao fim da pausa, a `/audio/transcriptions`
//!   (formato Whisper) do endereço configurado: OpenAI ou roteador compatível (9Router).
//!
//! A reunião ao vivo (`live.rs`) e o "Transcrever depois" só falam com `TranscriptionEngine`.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::audio::recording::Frame;
use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::jobs::{Job, JobKind, JobQueue};
use crate::openai::realtime::{run_channel, ChannelConfig, RealtimeEvent, BYTES_PER_SECOND};
use crate::openai::OpenAiClient;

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

    /// Em lote, prefere receber falas seguidas juntas em blocos (o whisper paga uma
    /// janela de 30 s por chamada, por menor que seja a fala).
    fn prefers_blocks(&self) -> bool {
        false
    }
}

// ---------- Falas: junta o áudio até a pausa ----------

/// Pausa que fecha uma fala e fala máxima antes de transcrever mesmo sem pausa.
const SILENCE: Duration = Duration::from_millis(700);
const MAX_UTTERANCE_BYTES: usize = 15 * BYTES_PER_SECOND as usize;

/// Ao vivo para motores que transcrevem uma fala inteira por vez (whisper local, nuvem
/// por trechos): junta os trechos de voz até uma pausa (ou 15 s), transcreve e publica.
/// Um erro de `transcribe` é uma queda: quem chamou reconecta.
pub(crate) async fn run_utterances<F, Fut>(
    audio: &mut mpsc::Receiver<Vec<u8>>,
    events: mpsc::Sender<RealtimeEvent>,
    prefix: &str,
    mut transcribe: F,
) -> PautaResult<()>
where
    F: FnMut(Vec<u8>) -> Fut,
    Fut: Future<Output = PautaResult<String>>,
{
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
            let text = transcribe(std::mem::take(&mut buf)).await?;
            if !text.is_empty() {
                n += 1;
                let _ = events.send(RealtimeEvent::Final { item_id: format!("{prefix}-{n}"), text }).await;
            }
        }
        if done {
            return Ok(());
        }
    }
}

// ---------- Nuvem por trechos ----------

/// Falas mais curtas que isso não vão à nuvem: tosse e estalo viram texto inventado.
const MIN_CHUNK_BYTES: usize = BYTES_PER_SECOND as usize * 3 / 10;

pub struct CloudChunksEngine {
    pub client: Arc<OpenAiClient>,
    /// Bytes de áudio enviados (base do custo), o mesmo contador do Realtime.
    pub sent_bytes: Arc<AtomicU64>,
}

impl CloudChunksEngine {
    async fn send(&self, pcm: Vec<u8>) -> PautaResult<String> {
        if pcm.len() < MIN_CHUNK_BYTES {
            return Ok(String::new());
        }
        self.sent_bytes.fetch_add(pcm.len() as u64, Ordering::SeqCst);
        self.client.transcribe_pcm(&pcm).await
    }
}

impl TranscriptionEngine for CloudChunksEngine {
    fn label(&self) -> &'static str {
        "nuvem"
    }

    fn run_live<'a>(
        &'a self,
        audio: &'a mut mpsc::Receiver<Vec<u8>>,
        events: mpsc::Sender<RealtimeEvent>,
    ) -> BoxFuture<'a, PautaResult<()>> {
        Box::pin(run_utterances(audio, events, "nuvem", move |pcm| self.send(pcm)))
    }

    fn transcribe_batch<'a>(&'a self, utterances: &'a [Frame]) -> BoxFuture<'a, PautaResult<Vec<String>>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(utterances.len());
            for u in utterances {
                out.push(self.send(u.pcm.clone()).await?);
            }
            Ok(out)
        })
    }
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

/// Motor local preferido, usado na reunião que só gravou e no "Transcrever depois".
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum LocalEngine {
    #[default]
    WhisperCpu,
    WhisperGpu,
    Parakeet,
}

impl LocalEngine {
    pub fn id(self) -> &'static str {
        match self {
            LocalEngine::WhisperCpu => "whisper_cpu",
            LocalEngine::WhisperGpu => "whisper_gpu",
            LocalEngine::Parakeet => "parakeet",
        }
    }
}

/// Motivo de um motor ainda não integrado.
pub const NOT_YET_AVAILABLE: &str = "Ainda não disponível nesta versão.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TranscriptionSettings {
    /// Motor local preferido. Preferências antigas tinham `engine` (local ou OpenAI): o
    /// campo é ignorado na leitura, porque ao vivo agora é sempre a OpenAI.
    pub local_engine: LocalEngine,
    /// Modelo do whisper (`base`, `small`, `medium`).
    pub local_model: models::WhisperModel,
    /// Economia: só o canal Outros vai ao vivo; o canal Eu é transcrito no fim da reunião
    /// a partir da gravação local.
    pub live_only_others: bool,
}

impl Default for TranscriptionSettings {
    fn default() -> Self {
        Self { local_engine: LocalEngine::WhisperCpu, local_model: models::WhisperModel::Small, live_only_others: false }
    }
}

/// Um motor como a tela de Preferências e o "Transcrever com..." o veem.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EngineInfo {
    /// `openai`, `whisper_cpu`, `whisper_gpu` ou `parakeet`.
    pub id: String,
    pub name: String,
    pub available: bool,
    pub unavailable_reason: Option<String>,
    /// O modelo do motor já está no computador (a OpenAI não baixa nada: sempre `true`).
    pub downloaded: bool,
    /// Tamanho aproximado do download, em MB (0 = nada a baixar).
    pub approx_mb: u32,
    pub recommended: bool,
    pub speed_hint: Option<String>,
}

/// A lista de motores. `has_key` = há chave da OpenAI; `model_downloaded` = o modelo do
/// whisper escolhido já foi baixado.
pub fn engines(has_key: bool, model_downloaded: bool, model: models::WhisperModel) -> Vec<EngineInfo> {
    let not_yet = |id: &str, name: &str, approx_mb: u32| EngineInfo {
        id: id.into(),
        name: name.into(),
        available: false,
        unavailable_reason: Some(NOT_YET_AVAILABLE.into()),
        downloaded: false,
        approx_mb,
        recommended: false,
        speed_hint: None,
    };
    vec![
        EngineInfo {
            id: "openai".into(),
            name: "OpenAI".into(),
            available: has_key,
            unavailable_reason: (!has_key).then(|| "Falta a chave da OpenAI em Reuniões › OpenAI e custos.".to_string()),
            downloaded: true,
            approx_mb: 0,
            // Caminho principal: com chave, é o recomendado; sem chave, o local.
            recommended: has_key,
            speed_hint: Some("Em tempo real, na nuvem.".into()),
        },
        EngineInfo {
            id: "whisper_cpu".into(),
            name: "Whisper no processador".into(),
            available: local::AVAILABLE,
            unavailable_reason: (!local::AVAILABLE)
                .then(|| "Esta versão do Pauta foi compilada sem o motor local.".to_string()),
            downloaded: model_downloaded,
            approx_mb: model.approx_mb(),
            recommended: !has_key && local::AVAILABLE,
            speed_hint: None,
        },
        not_yet("whisper_gpu", "Whisper na placa de vídeo", model.approx_mb()),
        not_yet("parakeet", "Parakeet", 640),
    ]
}

/// Confere se o motor pode ser usado agora; o erro é a mensagem para a tela.
pub fn check_engine(id: &str, has_key: bool) -> PautaResult<()> {
    let found = engines(has_key, false, models::WhisperModel::Small).into_iter().find(|e| e.id == id);
    match found {
        None => Err(PautaError::Config(format!("Motor de transcrição desconhecido: {id}."))),
        Some(e) if !e.available => Err(PautaError::Config(format!(
            "{} não pode ser usado: {}",
            e.name,
            e.unavailable_reason.unwrap_or_default()
        ))),
        Some(_) => Ok(()),
    }
}

/// Põe a transcrição da gravação na fila. `engine = None` usa o motor local preferido.
/// Motor indisponível é recusado aqui, antes de entrar na fila.
pub fn enqueue_transcription(
    jobs: &JobQueue,
    db: &Database,
    meeting_id: &str,
    engine: Option<&str>,
    has_key: bool,
) -> PautaResult<Job> {
    let id = match engine {
        Some(e) => e.to_string(),
        None => db.get_transcription_settings()?.local_engine.id().to_string(),
    };
    check_engine(&id, has_key)?;
    jobs.enqueue(JobKind::TranscribeRecording, Some(meeting_id), Some(&id))
}

/// Fim da reunião: a que só gravou (sem chave ou com o ao vivo fora do ar) entra sozinha
/// na fila com o motor local preferido. `live_transcribed` = o ao
/// vivo funcionou até o fim. `local_available` = o motor local está nesta compilação;
/// sem ele, nada entra na fila (a pessoa usa "Transcrever depois").
pub fn enqueue_after_stop(
    jobs: &JobQueue,
    db: &Database,
    meeting_id: &str,
    live_transcribed: bool,
    local_available: bool,
) -> PautaResult<Option<Job>> {
    db.get_meeting_detail(meeting_id)?;
    if live_transcribed {
        return Ok(None);
    }
    let engine = db.get_transcription_settings()?.local_engine;
    if !local_available || engine != LocalEngine::WhisperCpu {
        log::warn!("transcrição local depois da reunião não entrou na fila: motor {} indisponível", engine.id());
        return Ok(None);
    }
    Ok(Some(jobs.enqueue(JobKind::TranscribeRecording, Some(meeting_id), Some(engine.id()))?))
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

    #[tokio::test]
    async fn cloud_chunks_sends_each_utterance_and_counts_bytes() {
        let fake = crate::openai::fake_server::start(vec![("/audio/transcriptions", 200, r#"{"text":"Bom dia."}"#.into())]).await;
        let settings = crate::openai::OpenAiSettings {
            base_url: fake.base_url.clone(),
            transcribe_api: crate::openai::TranscribeApi::Chunks,
            ..Default::default()
        };
        let client = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings).unwrap();
        let sent = Arc::new(AtomicU64::new(0));
        let engine = CloudChunksEngine { client: Arc::new(client), sent_bytes: sent.clone() };
        let (tx, mut rx) = mpsc::channel(8);
        let (ev_tx, mut ev_rx) = mpsc::channel(8);
        tx.send(vec![0u8; 48_000]).await.unwrap(); // 1 s de fala
        drop(tx);
        engine.run_live(&mut rx, ev_tx).await.unwrap();
        assert_eq!(ev_rx.recv().await, Some(RealtimeEvent::Final { item_id: "nuvem-1".into(), text: "Bom dia.".into() }));
        assert_eq!(sent.load(Ordering::SeqCst), 48_000);
        // Estalo curto não vai à nuvem nem entra no custo.
        assert_eq!(engine.send(vec![0u8; 4_800]).await.unwrap(), "");
        assert_eq!(fake.requests.lock().unwrap().len(), 1);
    }
    use super::*;

    #[test]
    fn settings_round_trip_and_default_is_whisper_cpu() {
        let db = Database::open_in_memory().unwrap();
        let d = db.get_transcription_settings().unwrap();
        assert_eq!(d.local_engine, LocalEngine::WhisperCpu);
        let s = TranscriptionSettings { local_engine: LocalEngine::WhisperCpu, local_model: models::WhisperModel::Base, live_only_others: true };
        db.set_transcription_settings(&s).unwrap();
        assert_eq!(db.get_transcription_settings().unwrap(), s);
    }

    #[test]
    fn old_settings_with_engine_field_still_load() {
        let db = Database::open_in_memory().unwrap();
        db.lock()
            .unwrap()
            .execute(
                "INSERT INTO app_preferences (key, value) VALUES (?1, ?2)",
                params![SETTINGS_KEY, r#"{"engine":"openai","local_model":"base","live_only_others":true}"#],
            )
            .unwrap();
        let s = db.get_transcription_settings().unwrap();
        assert_eq!(s.local_engine, LocalEngine::WhisperCpu);
        assert_eq!(s.local_model, models::WhisperModel::Base);
        assert!(s.live_only_others);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["local_engine"], "whisper_cpu");
    }

    #[test]
    fn engines_list_follows_the_rules_of_this_stage() {
        let list = engines(true, false, models::WhisperModel::Small);
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["openai", "whisper_cpu", "whisper_gpu", "parakeet"]);
        let by = |id: &str| list.iter().find(|e| e.id == id).unwrap().clone();
        assert!(by("openai").available);
        assert!(by("openai").recommended, "com chave, a OpenAI é o caminho principal");
        assert_eq!(by("openai").name, "OpenAI");
        assert_eq!(by("whisper_cpu").name, "Whisper no processador");
        assert_eq!(by("whisper_cpu").available, local::AVAILABLE);
        assert!(!by("whisper_cpu").recommended);
        assert!(!by("whisper_cpu").downloaded);
        assert_eq!(by("whisper_cpu").approx_mb, models::WhisperModel::Small.approx_mb());
        for id in ["whisper_gpu", "parakeet"] {
            let e = by(id);
            assert!(!e.available && !e.recommended);
            assert_eq!(e.unavailable_reason.as_deref(), Some("Ainda não disponível nesta versão."));
        }
        assert_eq!(by("whisper_gpu").name, "Whisper na placa de vídeo");
        let no_key = engines(false, true, models::WhisperModel::Small);
        assert!(!no_key[0].available);
        assert!(no_key[0].unavailable_reason.is_some());
        assert!(no_key[1].downloaded);
        assert_eq!(no_key[1].recommended, local::AVAILABLE, "sem chave, o local é o recomendado");
    }

    fn meeting(db: &Database) -> String {
        db.create_meeting(&crate::meetings::CreateMeetingInput {
            title: "Reunião".into(),
            client_name: "Cliente".into(),
            platform: crate::meetings::MeetingPlatform::Teams,
            mode: crate::meetings::MeetingMode::Remota,
            scope: "".into(),
            client_key: None,
            participants: vec![],
            consent_confirmed: true,
            consent_notice_text: crate::meetings::LGPD_NOTICE_TEXT.into(),
        })
        .unwrap()
        .id
    }

    #[test]
    fn recorded_only_meeting_is_queued_for_local_transcription_on_stop() {
        let db = std::sync::Arc::new(Database::open_in_memory().unwrap());
        let q = JobQueue::new(db.clone(), |_| {}).unwrap();
        let normal = meeting(&db);
        let only_recorded = meeting(&db);
        assert!(enqueue_after_stop(&q, &db, &normal, true, true).unwrap().is_none(), "ao vivo deu certo");
        let j = enqueue_after_stop(&q, &db, &only_recorded, false, true).unwrap().expect("só gravou: vai para a fila");
        assert_eq!((j.kind, j.meeting_id.as_deref(), j.arg.as_deref()), (JobKind::TranscribeRecording, Some(only_recorded.as_str()), Some("whisper_cpu")));
        let other = meeting(&db);
        assert!(enqueue_after_stop(&q, &db, &other, false, false).unwrap().is_none(), "sem motor local");
    }

    #[test]
    fn transcription_request_uses_preferred_engine_and_refuses_unavailable() {
        let db = std::sync::Arc::new(Database::open_in_memory().unwrap());
        let q = JobQueue::new(db.clone(), |_| {}).unwrap();
        let m = meeting(&db);
        let j = enqueue_transcription(&q, &db, &m, Some("openai"), true).unwrap();
        assert_eq!(j.arg.as_deref(), Some("openai"));
        assert!(enqueue_transcription(&q, &db, &m, Some("parakeet"), true).is_err());
        assert_eq!(enqueue_transcription(&q, &db, &m, None, false).is_ok(), local::AVAILABLE);
    }

    #[test]
    fn engine_ids_are_checked_before_queueing() {
        assert!(check_engine("openai", true).is_ok());
        assert!(check_engine("openai", false).unwrap_err().to_string().contains("chave"));
        assert!(check_engine("parakeet", true).is_err());
        assert!(check_engine("whisper_gpu", true).is_err());
        assert!(check_engine("xyz", true).unwrap_err().to_string().contains("desconhecido"));
        assert_eq!(check_engine("whisper_cpu", false).is_ok(), local::AVAILABLE);
    }

    #[test]
    fn cost_per_hour_is_zero_locally() {
        assert_eq!(estimated_cost_per_hour(EngineKind::Local, 0.017, 2), 0.0);
        assert!((estimated_cost_per_hour(EngineKind::Openai, 0.017, 2) - 2.04).abs() < 1e-9);
        assert!((estimated_cost_per_hour(EngineKind::Openai, 0.017, 1) - 1.02).abs() < 1e-9);
    }
}
