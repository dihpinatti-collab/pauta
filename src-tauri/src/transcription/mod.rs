//! Motores de transcrição atrás de uma interface única.
//!
//! - **Local** (features `parakeet` e `whisper`): Parakeet ou whisper.cpp no próprio
//!   computador. Nenhum áudio sai da máquina e não há custo por hora.
//! - **OpenAI Realtime**: envia o áudio à OpenAI (custo por minuto, precisa de créditos).
//!
//! A reunião ao vivo (`live.rs`) e o "Transcrever depois" só falam com `TranscriptionEngine`.

use std::future::Future;
use std::pin::Pin;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::audio::recording::Frame;
use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::jobs::{Job, JobKind, JobQueue};
use crate::openai::realtime::{run_channel, ChannelConfig, RealtimeEvent};

pub mod local;
pub mod models;
pub mod pending;
pub mod readiness;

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

    /// Motor local: segundos de áudio já transcritos e segundos gastos neles.
    fn measured(&self) -> Option<(f64, f64)> {
        None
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
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LocalEngine {
    WhisperCpu,
    Parakeet,
}

impl LocalEngine {
    pub fn id(self) -> &'static str {
        match self {
            LocalEngine::WhisperCpu => "whisper_cpu",
            LocalEngine::Parakeet => "parakeet",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            LocalEngine::WhisperCpu => "Whisper",
            LocalEngine::Parakeet => "Parakeet",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }

    /// Na ordem em que são oferecidos: o Parakeet é o mais rápido e o mais preciso.
    pub const ALL: [LocalEngine; 2] = [LocalEngine::Parakeet, LocalEngine::WhisperCpu];
}

impl Default for LocalEngine {
    fn default() -> Self {
        if local::compiled(LocalEngine::Parakeet) { LocalEngine::Parakeet } else { LocalEngine::WhisperCpu }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TranscriptionSettings {
    /// Motor local preferido. Preferências antigas tinham `engine` (local ou OpenAI): o
    /// campo é ignorado na leitura: quem transcreve ao vivo é decidido por `live_engine`.
    pub local_engine: LocalEngine,
    /// Modelo do whisper (`base`, `small`, `medium`).
    pub local_model: models::WhisperModel,
    /// Economia: só o canal Outros vai ao vivo; o canal Eu é transcrito no fim da reunião
    /// a partir da gravação local.
    pub live_only_others: bool,
}

impl Default for TranscriptionSettings {
    fn default() -> Self {
        Self { local_engine: LocalEngine::default(), local_model: models::WhisperModel::Small, live_only_others: false }
    }
}

impl TranscriptionSettings {
    /// O modelo deste motor está baixado por inteiro?
    pub fn is_ready(&self, engine: LocalEngine) -> bool {
        let Ok(dir) = models::models_dir() else { return false };
        local::compiled(engine)
            && match engine {
                LocalEngine::WhisperCpu => models::model_path(&dir, self.local_model).exists(),
                LocalEngine::Parakeet => models::parakeet_ready(&dir),
            }
    }

    /// O motor local que vai trabalhar: o preferido ou, se o modelo dele não foi baixado,
    /// outro que já esteja pronto. Sem nenhum pronto, o preferido (que precisa do download).
    pub fn engine_to_use(&self) -> LocalEngine {
        choose_engine(self.local_engine, local::compiled, |e| self.is_ready(e))
    }

    pub fn approx_mb(&self, engine: LocalEngine) -> u32 {
        match engine {
            LocalEngine::WhisperCpu => self.local_model.approx_mb(),
            LocalEngine::Parakeet => models::parakeet_mb(),
        }
    }
}

fn choose_engine(
    preferred: LocalEngine,
    compiled: impl Fn(LocalEngine) -> bool,
    ready: impl Fn(LocalEngine) -> bool,
) -> LocalEngine {
    let order = || std::iter::once(preferred).chain(LocalEngine::ALL);
    order().find(|e| ready(*e)).or_else(|| order().find(|e| compiled(*e))).unwrap_or(preferred)
}

/// Segundos gastos por segundo de áudio a partir dos quais o motor local não acompanha uma
/// conversa com os dois canais falando.
const MAX_LIVE_RATIO: f64 = 0.45;

/// O motor da transcrição ao vivo: o Parakeet neste computador, que é de graça e não manda o
/// áudio para fora; sem ele (ou num computador lento demais), a OpenAI; senão, só grava.
/// O Whisper no processador não acompanha uma conversa e só trabalha depois dela.
pub fn live_engine(parakeet_ready: bool, speed: Option<f64>, openai_ok: bool) -> Option<&'static str> {
    if parakeet_ready && speed.unwrap_or(0.0) <= MAX_LIVE_RATIO {
        Some(LocalEngine::Parakeet.id())
    } else {
        openai_ok.then_some("openai")
    }
}

/// Um motor como a tela de Preferências e o "Transcrever com..." o veem.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EngineInfo {
    /// `openai`, `parakeet` ou `whisper_cpu`.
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

/// A lista de motores. `has_key` = há chave da OpenAI; `ready` = o modelo do motor já foi
/// baixado; `speed` = velocidade medida neste computador.
pub fn engines(
    has_key: bool,
    settings: &TranscriptionSettings,
    ready: impl Fn(LocalEngine) -> bool,
    speed: impl Fn(LocalEngine) -> Option<f64>,
) -> Vec<EngineInfo> {
    let mut out = vec![EngineInfo {
        id: "openai".into(),
        name: "OpenAI".into(),
        available: has_key,
        unavailable_reason: (!has_key).then(|| "Falta a chave da OpenAI em Reuniões › OpenAI e custos.".to_string()),
        downloaded: true,
        approx_mb: 0,
        // O Parakeet é de graça e o áudio não sai do computador; sem ele nesta versão, a OpenAI.
        recommended: has_key && !local::compiled(LocalEngine::Parakeet),
        speed_hint: Some("Em tempo real, na nuvem.".into()),
    }];
    let best = LocalEngine::default();
    out.extend(LocalEngine::ALL.into_iter().map(|e| {
        let available = local::compiled(e);
        EngineInfo {
            id: e.id().into(),
            name: match e {
                LocalEngine::Parakeet => "Parakeet".into(),
                LocalEngine::WhisperCpu => "Whisper no processador".into(),
            },
            available,
            unavailable_reason: (!available).then(|| "Esta versão do Pauta foi compilada sem este motor.".to_string()),
            downloaded: ready(e),
            approx_mb: settings.approx_mb(e),
            recommended: available && e == best && (!has_key || e == LocalEngine::Parakeet),
            speed_hint: Some(speed(e).map(speed_text).unwrap_or_else(|| {
                match e {
                    LocalEngine::Parakeet => "O mais rápido e o mais preciso dos locais.",
                    LocalEngine::WhisperCpu => "Mais lento.",
                }
                .into()
            })),
        }
    }));
    out
}

/// "Neste computador: cerca de 3 min por 10 min de áudio." `ratio` = segundos gastos por
/// segundo de áudio.
fn speed_text(ratio: f64) -> String {
    let s = ratio * 600.0;
    let t = if s < 90.0 { format!("{} s", s.max(1.0).round()) } else { format!("{} min", (s / 60.0).round()) };
    format!("Neste computador: cerca de {t} por 10 min de áudio.")
}

/// Confere se o motor pode ser usado agora; o erro é a mensagem para a tela.
pub fn check_engine(id: &str, has_key: bool) -> PautaResult<()> {
    let found = engines(has_key, &TranscriptionSettings::default(), |_| false, |_| None).into_iter().find(|e| e.id == id);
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
        None => db.get_transcription_settings()?.engine_to_use().id().to_string(),
    };
    check_engine(&id, has_key)?;
    jobs.enqueue(JobKind::TranscribeRecording, Some(meeting_id), Some(&id))
}

/// Fim da reunião: a que só gravou (sem chave ou com o ao vivo fora do ar) entra sozinha
/// na fila com o motor local. `live_transcribed` = o ao vivo funcionou até o fim.
/// `local_ready` = há um motor local com o modelo baixado; sem ele, nada entra na fila: a
/// gravação fica guardada e aparece entre as pendentes da lista (`pending`).
pub fn enqueue_after_stop(
    jobs: &JobQueue,
    db: &Database,
    meeting_id: &str,
    live_transcribed: bool,
    local_ready: bool,
) -> PautaResult<Option<Job>> {
    db.get_meeting_detail(meeting_id)?;
    if live_transcribed {
        return Ok(None);
    }
    if !local_ready {
        log::warn!("a gravação ficou sem transcrição: nenhum modelo local foi baixado");
        return Ok(None);
    }
    let engine = db.get_transcription_settings()?.engine_to_use();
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

const SPEED_KEY: &str = "local_engine_speed";
/// Abaixo disso a medida é ruído (carregar o modelo na memória pesa mais que transcrever).
const MIN_MEASURED_SECONDS: f64 = 20.0;

impl Database {
    /// Segundos gastos por segundo de áudio na última transcrição de cada motor local.
    pub fn engine_speeds(&self) -> PautaResult<std::collections::HashMap<String, f64>> {
        let raw: Option<String> = self
            .lock()?
            .query_row("SELECT value FROM app_preferences WHERE key = ?1", params![SPEED_KEY], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn save_engine_speed(&self, engine: &str, audio_s: f64, took_s: f64) -> PautaResult<()> {
        if audio_s < MIN_MEASURED_SECONDS {
            return Ok(());
        }
        let mut all = self.engine_speeds()?;
        all.insert(engine.to_string(), took_s / audio_s);
        let json = serde_json::to_string(&all).map_err(|e| PautaError::Internal(e.to_string()))?;
        self.lock()?.execute(
            "INSERT INTO app_preferences (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SPEED_KEY, json],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_default_is_the_best_local_engine() {
        let db = Database::open_in_memory().unwrap();
        let d = db.get_transcription_settings().unwrap();
        assert_eq!(d.local_engine, if cfg!(feature = "parakeet") { LocalEngine::Parakeet } else { LocalEngine::WhisperCpu });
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
        assert_eq!(s.local_engine, LocalEngine::default());
        assert_eq!(s.local_model, models::WhisperModel::Base);
        assert!(s.live_only_others);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["local_engine"], LocalEngine::default().id());
    }

    #[test]
    fn engines_list_marks_the_best_one_and_shows_the_measured_speed() {
        let st = TranscriptionSettings::default();
        let list = engines(true, &st, |_| false, |_| None);
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["openai", "parakeet", "whisper_cpu"]);
        let parakeet = local::compiled(LocalEngine::Parakeet);
        assert_eq!((list[0].available, list[0].recommended, list[1].recommended), (true, !parakeet, parakeet));
        assert!(!list[2].recommended && list[1..].iter().all(|e| !e.downloaded));
        for e in LocalEngine::ALL {
            let i = list.iter().find(|x| x.id == e.id()).unwrap();
            assert_eq!(i.available, local::compiled(e));
            assert_eq!(i.unavailable_reason.is_none(), i.available);
        }
        assert_eq!(list[2].approx_mb, models::WhisperModel::Small.approx_mb());

        let no_key = engines(false, &st, |e| e == LocalEngine::WhisperCpu, |_| Some(0.07));
        assert!(!no_key[0].available && no_key[0].unavailable_reason.is_some());
        assert!(no_key[2].downloaded && !no_key[1].downloaded);
        let rec: Vec<&str> = no_key.iter().filter(|e| e.recommended).map(|e| e.id.as_str()).collect();
        assert_eq!(rec, if local::AVAILABLE { vec![LocalEngine::default().id()] } else { vec![] });
        assert_eq!(no_key[1].speed_hint.as_deref(), Some("Neste computador: cerca de 42 s por 10 min de áudio."));
        assert!(speed_text(0.313).contains("3 min"));
    }

    #[test]
    fn live_prefers_this_computer_then_openai_then_only_records() {
        assert_eq!(live_engine(true, None, true), Some("parakeet"));
        assert_eq!(live_engine(true, Some(0.2), false), Some("parakeet"));
        assert_eq!(live_engine(true, Some(0.9), true), Some("openai"), "computador lento demais");
        assert_eq!(live_engine(false, None, true), Some("openai"));
        assert_eq!(live_engine(false, None, false), None);
    }

    #[test]
    fn uses_a_ready_engine_when_the_preferred_one_is_not_downloaded() {
        use LocalEngine::*;
        assert_eq!(choose_engine(WhisperCpu, |_| true, |e| e == Parakeet), Parakeet);
        assert_eq!(choose_engine(WhisperCpu, |_| true, |_| true), WhisperCpu);
        assert_eq!(choose_engine(WhisperCpu, |_| true, |_| false), WhisperCpu, "nenhum baixado: o preferido");
        assert_eq!(choose_engine(Parakeet, |e| e == WhisperCpu, |_| false), WhisperCpu, "só o que existe nesta versão");
    }

    #[test]
    fn speed_is_kept_per_engine_and_short_audio_does_not_count() {
        let db = Database::open_in_memory().unwrap();
        db.save_engine_speed("parakeet", 5.0, 30.0).unwrap();
        assert!(db.engine_speeds().unwrap().is_empty());
        db.save_engine_speed("parakeet", 300.0, 21.0).unwrap();
        db.save_engine_speed("whisper_cpu", 300.0, 90.0).unwrap();
        let m = db.engine_speeds().unwrap();
        assert!((m["parakeet"] - 0.07).abs() < 1e-9 && (m["whisper_cpu"] - 0.3).abs() < 1e-9);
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
        assert_eq!((j.kind, j.meeting_id.as_deref(), j.arg.as_deref()), (JobKind::TranscribeRecording, Some(only_recorded.as_str()), Some(LocalEngine::default().id())));
        let other = meeting(&db);
        assert!(enqueue_after_stop(&q, &db, &other, false, false).unwrap().is_none(), "sem modelo baixado: fica pendente na lista");
    }

    #[test]
    fn transcription_request_uses_preferred_engine_and_refuses_unavailable() {
        let db = std::sync::Arc::new(Database::open_in_memory().unwrap());
        let q = JobQueue::new(db.clone(), |_| {}).unwrap();
        let m = meeting(&db);
        let j = enqueue_transcription(&q, &db, &m, Some("openai"), true).unwrap();
        assert_eq!(j.arg.as_deref(), Some("openai"));
        assert_eq!(enqueue_transcription(&q, &db, &m, Some("parakeet"), true).is_ok(), local::compiled(LocalEngine::Parakeet));
        assert_eq!(enqueue_transcription(&q, &db, &m, None, false).is_ok(), local::AVAILABLE);
    }

    #[test]
    fn engine_ids_are_checked_before_queueing() {
        assert!(check_engine("openai", true).is_ok());
        assert!(check_engine("openai", false).unwrap_err().to_string().contains("chave"));
        assert!(check_engine("xyz", true).unwrap_err().to_string().contains("desconhecido"));
        for e in LocalEngine::ALL {
            assert_eq!(check_engine(e.id(), false).is_ok(), local::compiled(e));
        }
    }

    #[test]
    fn cost_per_hour_is_zero_locally() {
        assert_eq!(estimated_cost_per_hour(EngineKind::Local, 0.017, 2), 0.0);
        assert!((estimated_cost_per_hour(EngineKind::Openai, 0.017, 2) - 2.04).abs() < 1e-9);
        assert!((estimated_cost_per_hour(EngineKind::Openai, 0.017, 1) - 1.02).abs() < 1e-9);
    }
}
