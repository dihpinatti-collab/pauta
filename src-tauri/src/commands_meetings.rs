//! Comandos Tauri da seção Reuniões, da base de normas, do treinamento e da OpenAI.
//! Nenhum comando daqui envia e-mail: "pergunta para e-mail" só monta rascunho.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::assistant::openai_answer;
use crate::commands::AppState;
use crate::error::{PautaError, PautaResult};
use crate::live_state::{LiveClock, LiveSnapshot, MicWatch};
use crate::jobs::{Job, JobCtx, JobKind, JobQueue, JobRunner};
use crate::live::{run_live, AnswerFuture, Answerer, LiveConfig, LiveControl};
use crate::meetings::{
    notes::NoteBlock, CreateMeetingInput, MeetingDetail, MeetingMinutes, MeetingMode, MeetingPlatform, MeetingQuestion,
    MeetingSummary, QuestionState, TurnOrigin,
};
use crate::norms::importers::{extract_norm_file, parse_seed_json_file, MAX_FILE_BYTES};
use crate::norms::training::{NewTrainingItem, TrainingEvaluation, TrainingItem};
use crate::norms::{NormChunkInput, NormDetail, NormSearchHit, NormState, NormSummary, SaveNormInput};
use crate::openai::budget::{BudgetStatus, Pricing};
use crate::openai::realtime::ChannelConfig;
use crate::openai::{self, OpenAiClient, OpenAiSettings};
use crate::audio::capture::CaptureHandle;
use crate::transcription::local::{LazyLocalEngine, LocalAsrEngine};
use crate::transcription::models::{self, ModelStatus};
use crate::audio::microphone::{self, MicrophoneInfo};
use crate::audio::sound_test::SoundTest;
use crate::transcription::pending::{pending_recordings, PendingRecording};
use crate::transcription::readiness::{readiness, Facts, Readiness};
use crate::transcription::{self, EngineInfo, EngineKind, LocalEngine, OpenAiRealtimeEngine, TranscriptionEngine, TranscriptionSettings};

pub const LIVE_EVENT: &str = "pauta://meeting-live";
/// Retrato do estado ao vivo, para a janela principal, o painel e a bandeja.
pub const LIVE_STATE_EVENT: &str = "pauta://live-state";
/// Níveis de som durante a gravação, para os medidores da página e da janelinha.
pub const LIVE_LEVEL_EVENT: &str = "pauta://live-level";
/// Uma anotação entrou por fora da página (pela janelinha).
pub const NOTE_ADDED_EVENT: &str = "pauta://note-added";

/// Reunião ao vivo em andamento (no máximo uma por vez).
#[derive(Default)]
pub struct LiveState {
    current: Mutex<Option<(String, Arc<LiveControl>)>>,
    /// Relógio, cliente e "encerrando" da reunião em `current`.
    info: Mutex<Option<LiveInfo>>,
    /// Captura em andamento, para trocar o microfone sem parar a gravação.
    capture: Mutex<Option<Arc<CaptureHandle>>>,
}

struct LiveInfo {
    client: String,
    record_only: bool,
    clock: LiveClock,
    stopping: bool,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl LiveState {
    pub fn is_live(&self) -> bool {
        self.current.lock().unwrap().is_some()
    }

    pub fn snapshot(&self) -> LiveSnapshot {
        let id = self.current.lock().unwrap().as_ref().map(|(id, _)| id.clone());
        let Some(id) = id else { return LiveSnapshot::default() };
        let info = self.info.lock().unwrap();
        let now = now_ms();
        match info.as_ref() {
            Some(i) => LiveSnapshot {
                meeting_id: Some(id),
                paused: i.clock.is_paused(),
                stopping: i.stopping,
                client: i.client.clone(),
                started_at: i.clock.started_at_ms,
                paused_ms: i.clock.paused_ms(now),
                record_only: i.record_only,
                gaps: i.clock.gaps().to_vec(),
            },
            None => LiveSnapshot { meeting_id: Some(id), started_at: now, ..Default::default() },
        }
    }

    /// Pausa ou retoma; `None` = alterna. Devolve o estado novo, ou erro sem reunião.
    pub fn set_paused(&self, paused: Option<bool>) -> PautaResult<LiveStatus> {
        let guard = self.current.lock().unwrap();
        let (id, c) = guard.as_ref().ok_or_else(|| PautaError::NotFound("Nenhuma reunião ao vivo.".into()))?;
        let paused = paused.unwrap_or(!c.paused.load(Ordering::SeqCst));
        c.paused.store(paused, Ordering::SeqCst);
        if let Some(i) = self.info.lock().unwrap().as_mut() {
            i.clock.set_paused(paused, now_ms());
        }
        Ok(LiveStatus { meeting_id: Some(id.clone()), paused })
    }

    /// Pede o fim da reunião ao vivo. `false` = não havia reunião.
    pub fn request_stop(&self) -> bool {
        let guard = self.current.lock().unwrap();
        let Some((_, c)) = guard.as_ref() else { return false };
        c.stopped.store(true, Ordering::SeqCst);
        if let Some(i) = self.info.lock().unwrap().as_mut() {
            i.stopping = true;
            i.clock.stop(now_ms());
        }
        true
    }
}

/// Avisa todas as janelas e a bandeja do estado ao vivo atual.
pub fn emit_live_state(app: &AppHandle) {
    let Some(live) = app.try_state::<LiveState>() else { return };
    let snap = live.snapshot();
    // As pausas ficam com a reunião: é por elas que a hora de cada fala vira o tempo gravado.
    if let (Some(id), Some(state)) = (&snap.meeting_id, app.try_state::<AppState>()) {
        let _ = state.db.set_meeting_gaps(id, &snap.gaps);
    }
    let _ = app.emit(LIVE_STATE_EVENT, &snap);
    crate::tray::on_live_state(app, &snap);
}

#[tauri::command]
pub fn get_live_state(live: State<'_, LiveState>) -> LiveSnapshot {
    live.snapshot()
}

// ---------- Reuniões ----------

/// ✦ no painel: aprofunda a resposta de uma pergunta (por quê, quem faz o quê, fontes).
/// Só sob demanda; a chamada é paga, entra no teto e no custo da reunião.
#[tauri::command]
pub async fn deepen_question(
    state: State<'_, AppState>,
    meeting_id: String,
    question_id: String,
) -> PautaResult<crate::assistant::Deepening> {
    let client = openai::answer_client(&state.db.get_openai_settings()?)?;
    let db = Arc::clone(&state.db);
    crate::assistant::deepen_question(&db, &meeting_id, &question_id, |input| {
        let db = Arc::clone(&db);
        async move { crate::assistant::openai_deepen(&db, &client, input).await }
    })
    .await
}

/// Aviso de gravação conforme o que vai acontecer: pela OpenAI, o áudio sai do computador;
/// pelo motor local, só o texto das perguntas sai, e só se houver quem as responda.
#[tauri::command]
pub fn get_lgpd_notice(state: State<'_, AppState>) -> PautaResult<String> {
    let live = recording_facts(&state.db)?.live;
    if live == Some("openai") {
        return Ok(crate::meetings::lgpd_notice_text(EngineKind::Openai).to_string());
    }
    let mut text = crate::meetings::lgpd_notice_text(EngineKind::Local).to_string();
    if live.is_some() && openai::answer_client(&state.db.get_openai_settings()?).is_ok() {
        text.push_str(crate::meetings::LGPD_NOTICE_ANSWERS);
    }
    Ok(text)
}

#[tauri::command]
pub fn list_meetings(
    state: State<'_, AppState>,
    search: Option<String>,
    only_pending: Option<bool>,
) -> PautaResult<Vec<MeetingSummary>> {
    state.db.list_meetings(search.as_deref(), only_pending.unwrap_or(false))
}

#[tauri::command]
pub fn get_meeting(state: State<'_, AppState>, meeting_id: String) -> PautaResult<MeetingDetail> {
    state.db.get_meeting_detail(&meeting_id)
}

#[tauri::command]
pub fn list_meetings_for_email(state: State<'_, AppState>, email: String) -> PautaResult<Vec<MeetingSummary>> {
    state.db.list_meetings_for_email(&email)
}

/// Cria a página da reunião. O aviso aos participantes pode vir depois, ao gravar.
#[tauri::command]
pub fn create_meeting(state: State<'_, AppState>, input: CreateMeetingInput) -> PautaResult<MeetingSummary> {
    state.db.create_meeting(&input)
}

// ---------- Anotações ----------

#[tauri::command]
pub fn save_notes(state: State<'_, AppState>, meeting_id: String, blocks: Vec<NoteBlock>) -> PautaResult<()> {
    state.db.save_notes(&meeting_id, &blocks)
}

#[derive(Debug, Clone, Serialize)]
struct NoteAdded {
    meeting_id: String,
    block: NoteBlock,
}

/// Acrescenta uma anotação (janelinha). A página aberta recebe o bloco pelo evento.
#[tauri::command]
pub fn add_note(app: AppHandle, state: State<'_, AppState>, meeting_id: String, block: NoteBlock) -> PautaResult<()> {
    state.db.append_note(&meeting_id, &block)?;
    let _ = app.emit(NOTE_ADDED_EVENT, &NoteAdded { meeting_id, block });
    Ok(())
}

/// Pergunta do cliente anotada à mão: entra nas perguntas da reunião (ou corrige o texto).
#[tauri::command]
pub fn save_noted_question(
    state: State<'_, AppState>,
    meeting_id: String,
    question_id: Option<String>,
    text: String,
    at_iso: String,
) -> PautaResult<MeetingQuestion> {
    state.db.save_noted_question(&meeting_id, question_id.as_deref(), &text, &at_iso)
}

#[tauri::command]
pub fn delete_meeting(
    state: State<'_, AppState>,
    live: State<'_, LiveState>,
    jobs: State<'_, Arc<JobQueue>>,
    meeting_id: String,
) -> PautaResult<()> {
    if let Some((id, _)) = live.current.lock().unwrap().as_ref() {
        if *id == meeting_id {
            return Err(PautaError::Config("Encerre a reunião ao vivo antes de excluí-la.".into()));
        }
    }
    // Senão falhariam depois por "reunião não encontrada".
    cancel_jobs_of(&jobs, &meeting_id)?;
    state.db.delete_meeting(&meeting_id)?;
    // O áudio gravado sai junto com a reunião.
    crate::audio::recording::delete_recording(&crate::audio::recording::recordings_dir()?, &meeting_id)
}

/// Cancela os trabalhos abertos de uma reunião.
fn cancel_jobs_of(jobs: &JobQueue, meeting_id: &str) -> PautaResult<()> {
    for j in jobs.list()? {
        if j.meeting_id.as_deref() == Some(meeting_id) && matches!(j.state, crate::jobs::JobState::Queued | crate::jobs::JobState::Running) {
            let _ = jobs.cancel(&j.id);
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct RecordingInfo {
    pub has_recording: bool,
    pub seconds: f64,
}

/// Assíncrono e fora da thread principal: somar a duração decifra a gravação inteira
/// (DPAPI bloco a bloco), o que leva segundos numa reunião longa. Como comando `fn`
/// comum, isso rodava na thread da janela e travava a tela.
#[tauri::command]
pub async fn get_recording_info(meeting_id: String) -> PautaResult<RecordingInfo> {
    tokio::task::spawn_blocking(move || {
        let base = crate::audio::recording::recordings_dir()?;
        Ok(RecordingInfo {
            has_recording: crate::audio::recording::has_recording(&base, &meeting_id),
            seconds: crate::audio::recording::recorded_seconds(&base, &meeting_id),
        })
    })
    .await
    .map_err(|e| PautaError::Internal(e.to_string()))?
}

/// "Transcrever depois": só põe a transcrição da gravação na fila e devolve o id do
/// trabalho na hora. O andamento chega pelo evento `pauta://jobs`. `engine` = id do
/// motor (`openai`, `whisper_cpu`...); sem ele, o motor local preferido.
#[tauri::command]
pub fn transcribe_recording(
    state: State<'_, AppState>,
    jobs: State<'_, Arc<JobQueue>>,
    live: State<'_, LiveState>,
    meeting_id: String,
    engine: Option<String>,
) -> PautaResult<String> {
    if live.current.lock().unwrap().as_ref().map(|(id, _)| *id == meeting_id).unwrap_or(false) {
        return Err(PautaError::Config("Encerre a gravação antes de transcrevê-la.".into()));
    }
    let has_key = openai::load_api_key().is_ok();
    Ok(transcription::enqueue_transcription(&jobs, &state.db, &meeting_id, engine.as_deref(), has_key)?.id)
}

#[tauri::command]
pub fn list_jobs(jobs: State<'_, Arc<JobQueue>>) -> PautaResult<Vec<Job>> {
    jobs.list()
}

#[tauri::command]
pub fn cancel_job(jobs: State<'_, Arc<JobQueue>>, job_id: String) -> PautaResult<Job> {
    jobs.cancel(&job_id)
}

pub const JOBS_EVENT: &str = "pauta://jobs";

/// Executa os trabalhos da fila (na thread do worker, ver `crate::jobs`).
pub struct AppJobRunner {
    pub app: AppHandle,
    pub db: Arc<crate::db::Database>,
}

impl JobRunner for AppJobRunner {
    fn run<'a>(&'a self, job: &'a Job, ctx: &'a JobCtx) -> transcription::BoxFuture<'a, PautaResult<()>> {
        Box::pin(async move {
            match job.kind {
                JobKind::TranscribeRecording | JobKind::TranscribeDirector => self.transcribe(job, ctx).await,
                JobKind::DownloadModel => self.download(job, ctx).await,
            }
        })
    }
}

impl AppJobRunner {
    async fn transcribe(&self, job: &Job, ctx: &JobCtx) -> PautaResult<()> {
        let meeting_id = job.meeting_id.as_deref().ok_or_else(|| PautaError::Internal("trabalho sem reunião".into()))?;
        let director = job.kind == JobKind::TranscribeDirector;
        let result = async {
            let settings = self.db.get_openai_settings()?;
            let sent = Arc::new(AtomicU64::new(0));
            let key = openai::load_api_key().ok();
            // Gravação inteira: o motor vem no `arg` (trabalhos antigos, sem ele, usam o
            // local). Canal Eu: o local, se o modelo estiver baixado; senão a OpenAI.
            let ts = self.db.get_transcription_settings()?;
            let local = ts.engine_to_use();
            let engine_id = if director {
                if ts.is_ready(local) { local.id() } else { "openai" }
            } else {
                job.arg.as_deref().unwrap_or(local.id())
            };
            let engine = build_engine(&self.db, &settings, key.as_deref(), sent.clone(), engine_id)
                .await
                .map_err(PautaError::Config)?;
            let dir = crate::audio::recording::meeting_dir(&crate::audio::recording::recordings_dir()?, meeting_id);
            let gap_ms = ChannelConfig::new("", "", "").silence_commit.as_millis() as u64;
            let t0 = job
                .arg
                .as_deref()
                .and_then(|a| chrono::DateTime::parse_from_rfc3339(a).ok())
                .map(|t| t.with_timezone(&chrono::Utc));
            let only = director.then_some(crate::meetings::TurnOrigin::Diretor);
            let n = crate::live::transcribe_recording(Arc::clone(&self.db), meeting_id, &dir, engine.as_ref(), sent, gap_ms, only, t0, ctx)
                .await;
            if engine.billed() {
                let err = n.as_ref().err().map(|e| e.to_string());
                let _ = self.db.note_openai_result(err.as_deref());
            }
            let n = n?;
            log::info!("transcrição da gravação ({}, {}): {n} falas", engine.label(), if director { "canal Eu" } else { "inteira" });
            if let Some((audio, took)) = engine.measured() {
                log::info!("{}: {audio:.0} s de áudio em {took:.0} s", engine.label());
                let _ = self.db.save_engine_speed(engine_id, audio, took);
            }
            Ok(n)
        }
        .await;
        match result {
            Ok(n) => {
                if director {
                    let _ = self.app.emit(LIVE_EVENT, &crate::live::LiveUpdate::Backfilled { turns: n });
                }
                Ok(())
            }
            Err(e) => {
                log::warn!("transcrição da gravação falhou: {e}");
                if director {
                    // A reunião fica marcada, como antes da fila.
                    let msg = format!("As falas do canal Eu não foram transcritas ({e}). Use \"Transcrever depois\".");
                    if let Ok(d) = self.db.get_meeting_detail(meeting_id) {
                        if let (Some(ended), None) = (d.summary.ended_at.as_deref(), d.summary.end_reason.as_deref()) {
                            let _ = self.db.finish_meeting_with_reason(meeting_id, ended, Some(&msg));
                        }
                    }
                    let _ = self.app.emit(LIVE_EVENT, &crate::live::LiveUpdate::Error { message: msg });
                }
                Err(e)
            }
        }
    }

    async fn download(&self, job: &Job, ctx: &JobCtx) -> PautaResult<()> {
        let name = job.arg.as_deref().unwrap_or_default();
        let last = AtomicU64::new(0);
        let progress = |done: u64, total: u64| {
            // Um aviso a cada ~2 MB basta para a barra de progresso.
            if done.saturating_sub(last.load(Ordering::Relaxed)) >= 2 << 20 || done == total {
                last.store(done, Ordering::Relaxed);
                ctx.progress(done, total);
            }
            !ctx.canceled()
        };
        let result = if name == LocalEngine::Parakeet.id() {
            models::download_parakeet(progress).await
        } else {
            let model: models::WhisperModel = serde_json::from_str(&format!("\"{name}\""))
                .map_err(|_| PautaError::Internal("modelo desconhecido no trabalho de download".into()))?;
            models::download(model, progress).await.map(|_| ())
        };
        match &result {
            Ok(()) => log::info!("modelo {name} baixado"),
            Err(e) => log::warn!("download do modelo {name} falhou: {e}"),
        }
        result
    }
}

/// Monta o motor de transcrição pelo id (`openai`, `parakeet`, `whisper_cpu`), já verificado:
/// modelo local baixado (abre na primeira fala), ou chave e modelo da OpenAI aceitos e teto livre. O
/// erro é o motivo, em português, para a transcrição ficar desligada.
async fn build_engine(
    db: &crate::db::Database,
    settings: &openai::OpenAiSettings,
    key: Option<&str>,
    sent: Arc<AtomicU64>,
    engine_id: &str,
) -> Result<Arc<dyn TranscriptionEngine>, String> {
    let ts = db.get_transcription_settings().map_err(|e| e.to_string())?;
    transcription::check_engine(engine_id, key.is_some()).map_err(|e| e.to_string())?;
    match LocalEngine::from_id(engine_id) {
        Some(local) => {
            if !ts.is_ready(local) {
                return Err(format!(
                    "o modelo de transcrição local ({}, cerca de {} MB) ainda não foi baixado. Baixe-o em Preferências.",
                    local.name(),
                    ts.approx_mb(local)
                ));
            }
            let dir = models::models_dir().map_err(|e| e.to_string())?;
            Ok(Arc::new(LazyLocalEngine::new(local, move || match local {
                LocalEngine::WhisperCpu => LocalAsrEngine::load_whisper(&models::model_path(&dir, ts.local_model)),
                LocalEngine::Parakeet => LocalAsrEngine::load_parakeet(&models::parakeet_dir(&dir)),
            })))
        }
        None => {
            let key = key.ok_or_else(|| "não há chave da OpenAI neste computador.".to_string())?;
            db.ensure_budget_allows().map_err(|e| e.to_string())?;
            let client = OpenAiClient::new(key.to_string(), settings.clone()).map_err(|e| e.to_string())?;
            client.check_model(&settings.transcribe_model).await.map_err(|e| e.to_string())?;
            let mut cfg = ChannelConfig::new(&settings.realtime_url, key, &settings.transcribe_model);
            cfg.sent_bytes = sent;
            Ok(Arc::new(OpenAiRealtimeEngine { cfg }))
        }
    }
}

#[tauri::command]
pub fn set_question_state(state: State<'_, AppState>, question_id: String, value: QuestionState) -> PautaResult<()> {
    state.db.update_question_state(&question_id, value)
}

#[tauri::command]
pub fn save_minutes(
    state: State<'_, AppState>,
    meeting_id: String,
    draft: String,
    approved: bool,
) -> PautaResult<MeetingMinutes> {
    state.db.save_meeting_minutes(&meeting_id, &draft, approved)
}

#[tauri::command]
pub fn set_meeting_client(
    app: AppHandle,
    state: State<'_, AppState>,
    live: State<'_, LiveState>,
    meeting_id: String,
    client_name: String,
    client_key: Option<String>,
) -> PautaResult<()> {
    state.db.update_meeting_client_link(&meeting_id, &client_name, client_key.as_deref())?;
    // O cliente reconhecido no meio da reunião aparece também na bandeja e na barra.
    if live.current.lock().unwrap().as_ref().is_some_and(|(id, _)| *id == meeting_id) {
        if let Some(i) = live.info.lock().unwrap().as_mut() {
            i.client = client_name;
        }
        emit_live_state(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn detect_call_platform() -> Option<crate::meetings::MeetingPlatform> {
    crate::meetings::context::detect_call_platform()
}

#[tauri::command]
pub fn suggest_meeting_context(
    state: State<'_, AppState>,
    meeting_id: String,
) -> PautaResult<crate::meetings::context::ContextSuggestion> {
    state.db.suggest_meeting_context(&meeting_id)
}

#[tauri::command]
pub fn update_meeting_info(
    state: State<'_, AppState>,
    meeting_id: String,
    title: Option<String>,
    platform: Option<crate::meetings::MeetingPlatform>,
) -> PautaResult<()> {
    state.db.update_meeting_info(&meeting_id, title.as_deref(), platform)
}

#[tauri::command]
pub fn add_meeting_participant(
    state: State<'_, AppState>,
    meeting_id: String,
    name: String,
    email: Option<String>,
) -> PautaResult<()> {
    state.db.add_meeting_participant(&meeting_id, &name, email.as_deref())
}

// ---------- Ao vivo ----------

#[derive(Debug, Serialize)]
pub struct LiveStatus {
    pub meeting_id: Option<String>,
    pub paused: bool,
}

#[tauri::command]
pub fn get_live_status(live: State<'_, LiveState>) -> LiveStatus {
    match live.current.lock().unwrap().as_ref() {
        Some((id, c)) => LiveStatus { meeting_id: Some(id.clone()), paused: c.paused.load(Ordering::SeqCst) },
        None => LiveStatus { meeting_id: None, paused: false },
    }
}

#[tauri::command]
pub async fn start_live_meeting(
    app: AppHandle,
    state: State<'_, AppState>,
    live: State<'_, LiveState>,
    sound: State<'_, SoundTest>,
    meeting_id: String,
    notice: Option<String>,
) -> PautaResult<LiveStatus> {
    if live.current.lock().unwrap().is_some() {
        return Err(PautaError::Config("Já há uma reunião ao vivo em andamento.".into()));
    }
    sound.stop();
    let detail = state.db.get_meeting_detail(&meeting_id)?;
    // `notice`: o aviso aos participantes, mostrado ao lado do botão Gravar. Ele fica com a
    // reunião; sem aviso, não há gravação.
    let notice = match (detail.consent.as_ref().filter(|c| c.confirmed), notice) {
        (Some(c), _) => c.notice_text.clone(),
        (None, Some(n)) if !n.trim().is_empty() => n,
        _ => return Err(PautaError::Config("A reunião não tem o aviso de gravação aos participantes.".into())),
    };
    // Reunião já encerrada: "Continuar gravando", na mesma página e nas mesmas trilhas.
    let ended = detail.summary.ended_at.clone();
    let mode = match (&ended, detail.summary.platform) {
        (Some(_), _) => detail.summary.mode,
        (None, MeetingPlatform::Presencial) => MeetingMode::Presencial,
        (None, _) => MeetingMode::Remota,
    };
    let settings = state.db.get_openai_settings()?;
    // A gravação local sempre acontece. Ao vivo, o motor de `live_engine`; sem nenhum, a
    // reunião só grava e o motor local transcreve a gravação no fim.
    let live_id = recording_facts(&state.db)?.live;
    let key = openai::load_api_key().ok();
    // As respostas podem ter endereço e chave próprios (ex.: 9Router).
    let client = openai::answer_client(&settings).map(Arc::new).map_err(|e| e.to_string());
    let sent = Arc::new(AtomicU64::new(0));
    let engine = match live_id {
        Some(id) => build_engine(&state.db, &settings, key.as_deref(), sent.clone(), id).await.map(Some),
        None => Ok(None),
    };
    let live_on = matches!(engine, Ok(Some(_)));
    let recording_dir = crate::audio::recording::meeting_dir(&crate::audio::recording::recordings_dir()?, &meeting_id);

    let (director_audio, others_audio, capture) = start_meeting_capture(mode, state.db.get_microphone()?.map(|m| m.id))?;

    // Só depois de a captura abrir: se ela falhar, a página continua "não gravada".
    let started_at = match &ended {
        Some(_) => {
            // A transcrição da primeira parte seria refeita no fim, com a gravação inteira.
            cancel_jobs_of(&app.state::<Arc<JobQueue>>(), &meeting_id)?;
            state.db.reopen_meeting(&meeting_id)?;
            parse_time(&detail.summary.started_at)?
        }
        None => {
            let now = chrono::Utc::now();
            state.db.begin_recording(&meeting_id, mode, &notice, now)?;
            now
        }
    };
    let clock = match &ended {
        Some(e) => LiveClock::resume(
            started_at.timestamp_millis(),
            detail.gaps.clone(),
            parse_time(e)?.timestamp_millis(),
            now_ms(),
        ),
        None => LiveClock::new(started_at.timestamp_millis()),
    };

    let control = Arc::new(LiveControl::default());
    *live.current.lock().unwrap() = Some((meeting_id.clone(), control.clone()));
    *live.info.lock().unwrap() = Some(LiveInfo {
        client: detail.summary.client_name.clone(),
        record_only: !live_on,
        clock,
        stopping: false,
    });
    *live.capture.lock().unwrap() = Some(capture.clone());
    emit_live_state(&app);
    watch_levels(app.clone(), capture.clone(), control.clone(), mode);

    // A economia só faz sentido com o motor pago.
    let live_only_others = live_id == Some("openai") && state.db.get_transcription_settings()?.live_only_others;
    // Economia: só a outra parte ao vivo; o canal Eu é transcrito da gravação no fim,
    // por um trabalho da fila.
    let director_at_end = live_only_others && live_on;
    let live_engine = engine.as_ref().ok().cloned().flatten();
    let mut cfg = match engine {
        Ok(None) => LiveConfig::with_engines(None, None),
        Ok(Some(e)) if live_only_others => LiveConfig::with_engines(None, Some(e)),
        Ok(Some(e)) => LiveConfig::with_engines(Some(e.clone()), Some(e)),
        Err(reason) => {
            let mut c = LiveConfig::with_engines(None, None);
            c.transcription_off_reason = Some(reason);
            c
        }
    };
    // A gravação local cifrada acontece sempre.
    cfg.sent_bytes = sent;
    cfg.recording_dir = Some(recording_dir);
    cfg.origin = Some(started_at);
    let own_answers = settings.has_own_answer_url();
    let db = Arc::clone(&state.db);
    let db_for_answer = Arc::clone(&db);
    let answerer: Answerer = Arc::new(move |input: String| {
        let db = Arc::clone(&db_for_answer);
        let client = client.clone();
        Box::pin(async move {
            match client {
                Ok(c) => {
                    let r = openai_answer(&db, &c, input).await;
                    // Com a transcrição local, é aqui que se descobre que os créditos acabaram.
                    if !own_answers {
                        let _ = db.note_openai_result(r.as_ref().err().map(|e| e.to_string()).as_deref());
                    }
                    r
                }
                Err(reason) => Err(PautaError::Config(reason)),
            }
        }) as AnswerFuture
    });

    let app_events = app.clone();
    let mid = meeting_id.clone();
    tauri::async_runtime::spawn(async move {
        let result = run_live(db.clone(), mid.clone(), cfg, director_audio, others_audio, control.clone(), answerer, move |u| {
            match &u {
                crate::live::LiveUpdate::Error { message } => log::warn!("reunião ao vivo: {message}"),
                crate::live::LiveUpdate::Reconnected { origin } => log::info!("transcrição reconectada ({origin:?})"),
                crate::live::LiveUpdate::Ended => log::info!("reunião ao vivo encerrada"),
                _ => {}
            }
            let _ = app_events.emit(LIVE_EVENT, &u);
        })
        .await;
        capture.stop();
        if let Some((id, audio, took)) = live_engine.as_ref().and_then(|e| e.measured().map(|(a, t)| (e.label(), a, t))) {
            log::info!("{id} ao vivo: {audio:.0} s de voz em {took:.0} s");
            let _ = db.save_engine_speed(id, audio, took);
        }
        // Sucesso: `run_live` já gravou o fim (e o motivo, se a transcrição caiu).
        // O ao vivo funcionou até o fim se ligou e a reunião terminou sem motivo de queda.
        // Trecho perdido no caminho: a gravação tem tudo, e é ela que vale.
        let live_ok = live_on
            && !control.missed.load(Ordering::SeqCst)
            && result.is_ok()
            && db.get_meeting_detail(&mid).map(|d| d.summary.end_reason.is_none()).unwrap_or(false);
        if let Some(jobs) = app.try_state::<Arc<JobQueue>>() {
            if let (Ok(t0), true, true) = (&result, director_at_end, live_ok) {
                if let Err(e) = jobs.enqueue(JobKind::TranscribeDirector, Some(&mid), Some(&t0.to_rfc3339())) {
                    log::warn!("canal Eu não entrou na fila: {e}");
                }
            }
            // Só gravou: transcrição local da gravação inteira, na fila.
            let local_ready = db.get_transcription_settings().map(|t| t.is_ready(t.engine_to_use())).unwrap_or(false);
            if let Err(e) = transcription::enqueue_after_stop(&jobs, &db, &mid, live_ok, local_ready) {
                log::warn!("transcrição local depois da reunião não entrou na fila: {e}");
            }
        }
        if let Err(e) = result {
            let msg = e.to_string();
            let _ = db.finish_meeting_with_reason(&mid, &chrono::Utc::now().to_rfc3339(), Some(&msg));
            let _ = app.emit(LIVE_EVENT, &crate::live::LiveUpdate::Error { message: msg });
            let _ = app.emit(LIVE_EVENT, &crate::live::LiveUpdate::Ended);
        }
        if let Some(state) = app.try_state::<LiveState>() {
            // Do clique em Encerrar até aqui nada foi gravado.
            if let Some(mut i) = state.info.lock().unwrap().take() {
                i.clock.set_paused(false, now_ms());
                let _ = db.set_meeting_gaps(&mid, i.clock.gaps());
            }
            *state.current.lock().unwrap() = None;
            *state.capture.lock().unwrap() = None;
        }
        emit_live_state(&app);
    });

    Ok(LiveStatus { meeting_id: Some(meeting_id), paused: false })
}

#[tauri::command]
pub fn pause_live_meeting(app: AppHandle, live: State<'_, LiveState>, paused: bool) -> PautaResult<LiveStatus> {
    let st = live.set_paused(Some(paused))?;
    emit_live_state(&app);
    Ok(st)
}

#[tauri::command]
pub fn stop_live_meeting(app: AppHandle, live: State<'_, LiveState>) -> PautaResult<()> {
    if live.request_stop() {
        emit_live_state(&app);
    }
    Ok(())
}

/// Liga a captura WASAPI (módulo `audio`) ao motor ao vivo: devolve um receptor de
/// PCM16 24 kHz por canal e o controle da captura.
/// Na reunião presencial só existe o microfone, que capta o cliente: o áudio dele vai
/// para o canal Outros, senão nenhuma pergunta do cliente seria detectada.
fn start_meeting_capture(
    mode: MeetingMode,
    mic_device_id: Option<String>,
) -> PautaResult<(
    tokio::sync::mpsc::Receiver<Vec<u8>>,
    tokio::sync::mpsc::Receiver<Vec<u8>>,
    Arc<CaptureHandle>,
)> {
    let (tx, rx) = tokio::sync::mpsc::channel(256);
    let handle = crate::audio::capture::start_capture(
        crate::audio::capture::CaptureConfig { mode, mic_device_id, ..Default::default() },
        tx,
    )?;
    let (director, others) = crate::audio::capture::demux_chunks_to_channels(rx, 64);
    let (director, others) = match mode {
        MeetingMode::Presencial => (others, director),
        MeetingMode::Remota => (director, others),
    };
    Ok((director, others, Arc::new(handle)))
}

fn parse_time(iso: &str) -> PautaResult<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| t.with_timezone(&chrono::Utc))
        .map_err(|e| PautaError::Internal(format!("horário inválido: {e}")))
}

#[derive(Debug, Clone, Serialize)]
struct LiveLevel {
    mic: f64,
    /// `None` na reunião presencial.
    computer: Option<f64>,
    /// O microfone não captou nada desde que esta gravação começou, ou grava o computador.
    mic_silent: bool,
}

/// Publica os níveis de som enquanto a captura estiver aberta.
fn watch_levels(app: AppHandle, capture: Arc<CaptureHandle>, control: Arc<LiveControl>, mode: MeetingMode) {
    const EVERY_MS: u64 = 120;
    let run = move || {
        let wrong_mic = |id: Option<String>| {
            crate::audio::capture::input_in_use(id.as_deref()).map_or(true, |n| microphone::records_computer_audio(&n))
        };
        let mut mic_id = capture.microphone();
        let (mut watch, mut wrong) = (MicWatch::default(), wrong_mic(mic_id.clone()));
        while !capture.is_stopped() && !control.stopped.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(EVERY_MS));
            if capture.microphone() != mic_id {
                mic_id = capture.microphone();
                (watch, wrong) = (MicWatch::default(), wrong_mic(mic_id.clone()));
            }
            let paused = control.paused.load(Ordering::SeqCst);
            let level = |o| if paused { 0.0 } else { capture.latest_level(o) };
            let mic = level(TurnOrigin::Diretor);
            let _ = app.emit(
                LIVE_LEVEL_EVENT,
                &LiveLevel {
                    mic,
                    computer: (mode == MeetingMode::Remota).then(|| level(TurnOrigin::Outros)),
                    mic_silent: !paused && (watch.tick(mic, EVERY_MS) || wrong),
                },
            );
        }
    };
    if let Err(e) = std::thread::Builder::new().name("pauta-niveis".into()).spawn(run) {
        log::warn!("medidores de som indisponíveis: {e}");
    }
}

// ---------- Microfone ----------
// Assíncronos de propósito: consultar os dispositivos do Windows não pode travar a janela.

#[tauri::command]
pub async fn get_microphone_info(state: State<'_, AppState>) -> PautaResult<MicrophoneInfo> {
    microphone::microphone_info(&state.db)
}

#[tauri::command]
pub async fn choose_microphone(
    state: State<'_, AppState>,
    live: State<'_, LiveState>,
    device_id: Option<String>,
) -> PautaResult<MicrophoneInfo> {
    let info = microphone::choose_microphone(&state.db, device_id.as_deref())?;
    // Com uma gravação correndo, ela passa a usar o novo em instantes.
    if let Some(c) = live.capture.lock().unwrap().as_ref() {
        c.set_microphone(info.chosen.as_ref().map(|m| m.id.clone()));
    }
    Ok(info)
}

// ---------- Antes de gravar ----------

pub const SOUND_LEVEL_EVENT: &str = "pauta://sound-level";

/// Mede o microfone e o som do computador por alguns segundos, pelo mesmo caminho da
/// gravação. Os níveis chegam pelo evento `pauta://sound-level`; nada é gravado.
#[tauri::command]
pub async fn start_sound_test(
    app: AppHandle,
    state: State<'_, AppState>,
    live: State<'_, LiveState>,
    sound: State<'_, SoundTest>,
    mode: MeetingMode,
) -> PautaResult<()> {
    if live.is_live() {
        return Err(PautaError::Config("Há uma gravação em andamento. Teste o som depois de encerrá-la.".into()));
    }
    let mic = state.db.get_microphone()?.map(|m| m.id);
    sound.start(mode, mic, move |level| {
        let _ = app.emit(SOUND_LEVEL_EVENT, &level);
    })
}

#[tauri::command]
pub fn stop_sound_test(sound: State<'_, SoundTest>) {
    sound.stop();
}

fn recording_facts(db: &crate::db::Database) -> PautaResult<Facts> {
    let ts = db.get_transcription_settings()?;
    let local = ts.engine_to_use();
    // Nenhum baixado: oferece o melhor desta versão.
    let best = LocalEngine::default();
    let has_key = openai::load_api_key().is_ok();
    let budget_block = db.ensure_budget_allows().err().map(|e| e.to_string());
    let no_credits = db.no_credits_since()?.is_some();
    let parakeet = LocalEngine::Parakeet;
    Ok(Facts {
        live: transcription::live_engine(
            ts.is_ready(parakeet),
            db.engine_speeds()?.get(parakeet.id()).copied(),
            has_key && budget_block.is_none() && !no_credits,
        ),
        own_answers: openai::answer_client(&db.get_openai_settings()?).is_ok() && db.get_openai_settings()?.has_own_answer_url(),
        has_key,
        budget_block,
        no_credits,
        ready: ts.is_ready(local).then_some(local),
        to_download: transcription::local::compiled(best).then(|| (best, ts.approx_mb(best))),
    })
}

/// O que vai acontecer com a transcrição se a gravação começar agora. Só consulta o que
/// já se sabe neste computador.
#[tauri::command]
pub fn get_recording_readiness(state: State<'_, AppState>) -> PautaResult<Readiness> {
    Ok(readiness(&recording_facts(&state.db)?))
}

/// Confere na OpenAI se a conta tem créditos (uma chamada mínima, que conta no gasto do
/// mês) e devolve a checagem atualizada.
#[tauri::command]
pub async fn check_openai_credits(state: State<'_, AppState>) -> PautaResult<Readiness> {
    if let Ok(key) = openai::load_api_key() {
        let client = OpenAiClient::new(key, state.db.get_openai_settings()?)?;
        openai::credits::check(&state.db, &client).await?;
    }
    Ok(readiness(&recording_facts(&state.db)?))
}

// ---------- Gravações sem transcrição ----------

#[derive(Debug, Serialize)]
pub struct PendingInfo {
    pub items: Vec<PendingRecording>,
    /// Motor que transcreveria todas agora; `None` = falta baixar o local ou a OpenAI
    /// está fora (sem chave, sem créditos ou no teto).
    pub engine: Option<String>,
    /// O motor é pago por minuto de áudio?
    pub billed: bool,
}

fn pending_info(state: &AppState, live: &LiveState) -> PautaResult<PendingInfo> {
    let live_id = live.current.lock().unwrap().as_ref().map(|(id, _)| id.clone());
    let items = pending_recordings(&state.db, &crate::audio::recording::recordings_dir()?, live_id.as_deref())?;
    if items.is_empty() {
        return Ok(PendingInfo { items, engine: None, billed: false });
    }
    let f = recording_facts(&state.db)?;
    // O local primeiro: é de graça e o áudio não sai do computador.
    let engine = match f.ready {
        Some(e) => Some(e.id().to_string()),
        None => (f.has_key && f.budget_block.is_none() && !f.no_credits).then(|| "openai".to_string()),
    };
    Ok(PendingInfo { items, billed: engine.as_deref() == Some("openai"), engine })
}

/// Assíncrono: olhar a pasta de cada gravação não pode travar a janela.
#[tauri::command]
pub async fn get_pending_recordings(state: State<'_, AppState>, live: State<'_, LiveState>) -> PautaResult<PendingInfo> {
    pending_info(&state, &live)
}

/// Põe todas as gravações sem transcrição na fila e devolve quantas entraram.
#[tauri::command]
pub async fn transcribe_pending_recordings(
    state: State<'_, AppState>,
    jobs: State<'_, Arc<JobQueue>>,
    live: State<'_, LiveState>,
) -> PautaResult<usize> {
    let info = pending_info(&state, &live)?;
    let engine = info.engine.ok_or_else(|| {
        PautaError::Config("Nenhum motor de transcrição está pronto. Baixe o motor local em Preferências.".into())
    })?;
    let has_key = openai::load_api_key().is_ok();
    for p in &info.items {
        transcription::enqueue_transcription(&jobs, &state.db, &p.meeting_id, Some(&engine), has_key)?;
    }
    Ok(info.items.len())
}

// ---------- Normas ----------

#[tauri::command]
pub fn list_norms(state: State<'_, AppState>) -> PautaResult<Vec<NormSummary>> {
    state.db.list_norms()
}

#[tauri::command]
pub fn get_norm(state: State<'_, AppState>, norm_id: String) -> PautaResult<NormDetail> {
    state.db.get_norm_detail(&norm_id)
}

#[tauri::command]
pub fn save_norm(state: State<'_, AppState>, input: SaveNormInput) -> PautaResult<NormDetail> {
    state.db.save_norm(&input)
}

#[tauri::command]
pub fn delete_norm(state: State<'_, AppState>, norm_id: String) -> PautaResult<()> {
    state.db.delete_norm(&norm_id)
}

#[tauri::command]
pub fn search_norms(state: State<'_, AppState>, query: String, only_valid: Option<bool>) -> PautaResult<Vec<NormSearchHit>> {
    state.db.search_norms(&query, None, None, 10, only_valid.unwrap_or(false))
}

#[derive(Debug, Deserialize)]
pub struct ImportNormInput {
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub title: String,
    pub subject: String,
    pub source: String,
    pub published: String,
    pub effective: String,
}

fn write_temp_import(file_name: &str, bytes: &[u8]) -> PautaResult<(tempfile_dir::Dir, std::path::PathBuf)> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(PautaError::Config("Arquivo acima do limite de importação (100 MB).".into()));
    }
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let dir = tempfile_dir::Dir::new()?;
    let path = dir.path().join(format!("importar.{ext}"));
    std::fs::write(&path, bytes)?;
    Ok((dir, path))
}

/// Importa PDF/DOCX/XLSX/TXT/MD como norma NOVA em estado pendente: só vale como fonte
/// ao vivo depois que o diretor conferir e marcar como conferida.
#[tauri::command]
pub fn import_norm_file(state: State<'_, AppState>, input: ImportNormInput) -> PautaResult<NormDetail> {
    let (_dir, path) = write_temp_import(&input.file_name, &input.bytes)?;
    let chunks = extract_norm_file(&path)?;
    if chunks.is_empty() {
        return Err(PautaError::Config("Não foi possível extrair texto do arquivo.".into()));
    }
    state.db.save_norm(&SaveNormInput {
        id: None,
        title: input.title,
        subject: input.subject,
        source: input.source,
        state: NormState::Pendente,
        published: input.published,
        effective: input.effective,
        reviewed: String::new(),
        chunks: chunks.into_iter().map(|(locator, text)| NormChunkInput { locator, text }).collect(),
    })
}

/// Importa um seed.json no formato do Diego Copilot. Uso condicionado à autorização do
/// autor (ver README); todas as normas entram pendentes.
#[tauri::command]
pub fn import_seed_json(state: State<'_, AppState>, bytes: Vec<u8>) -> PautaResult<usize> {
    let (_dir, path) = write_temp_import("seed.json", &bytes)?;
    let specs = parse_seed_json_file(&path)?;
    let mut n = 0;
    for spec in specs {
        let mut input = spec.into_save_input();
        input.state = NormState::Pendente;
        state.db.save_norm(&input)?;
        n += 1;
    }
    Ok(n)
}

// ---------- Treinamento ----------

#[tauri::command]
pub fn list_training(state: State<'_, AppState>) -> PautaResult<Vec<TrainingItem>> {
    state.db.seed_builtin_training()?;
    state.db.list_training_items()
}

#[tauri::command]
pub fn submit_training_answer(state: State<'_, AppState>, item_id: String, answer: String) -> PautaResult<TrainingEvaluation> {
    state.db.submit_training_answer(&item_id, &answer)
}

#[tauri::command]
pub fn add_training_item(state: State<'_, AppState>, item: NewTrainingItem) -> PautaResult<String> {
    state.db.add_training_item(&item)
}

#[tauri::command]
pub fn delete_training_item(state: State<'_, AppState>, item_id: String) -> PautaResult<()> {
    state.db.delete_training_item(&item_id)
}

// ---------- OpenAI ----------

#[derive(Debug, Serialize)]
pub struct OpenAiStatus {
    pub has_key: bool,
    pub masked_key: Option<String>,
    /// Chave do endereço próprio das respostas, mascarada.
    pub masked_answer_key: Option<String>,
    pub settings: OpenAiSettings,
    pub pricing: Pricing,
    pub budget: BudgetStatus,
    /// Aviso da conferência da chave ao salvar (rede fora, modelo indisponível).
    pub key_warning: Option<String>,
}

#[tauri::command]
pub fn get_openai_status(state: State<'_, AppState>) -> PautaResult<OpenAiStatus> {
    let masked_key = openai::load_api_key().ok().map(|k| openai::mask_key(&k));
    Ok(OpenAiStatus {
        has_key: masked_key.is_some(),
        masked_key,
        masked_answer_key: openai::load_answer_key().ok().map(|k| openai::mask_key(&k)),
        settings: state.db.get_openai_settings()?,
        pricing: state.db.get_pricing()?,
        budget: state.db.budget_status()?,
        key_warning: None,
    })
}

/// Confere a chave na OpenAI antes de salvar: chave recusada não é salva; outras falhas
/// (rede, modelo) salvam e voltam como aviso.
#[tauri::command]
pub async fn set_openai_key(state: State<'_, AppState>, key: String) -> PautaResult<OpenAiStatus> {
    let key = key.trim().to_string();
    let settings = state.db.get_openai_settings()?;
    let check = OpenAiClient::new(key.clone(), settings.clone())?
        .check_model(&settings.transcribe_model)
        .await;
    if let Err(e) = &check {
        let msg = e.to_string();
        if msg.contains("(invalid_api_key)") || msg.contains("(authentication_error)") {
            return Err(PautaError::Config(msg));
        }
    }
    openai::save_api_key(&key)?;
    // Chave nova pode ser de outra conta: o que se sabia dos créditos não vale mais.
    state.db.note_openai_result(None)?;
    let mut status = get_openai_status(state)?;
    status.key_warning = check.err().map(|e| e.to_string());
    Ok(status)
}

#[tauri::command]
pub fn delete_openai_key(state: State<'_, AppState>) -> PautaResult<OpenAiStatus> {
    openai::delete_api_key()?;
    get_openai_status(state)
}

/// Confere a chave no endereço próprio das respostas antes de salvar, com a mesma regra
/// da chave da OpenAI.
#[tauri::command]
pub async fn set_answer_key(state: State<'_, AppState>, key: String) -> PautaResult<OpenAiStatus> {
    let key = key.trim().to_string();
    let settings = state.db.get_openai_settings()?;
    if !settings.has_own_answer_url() {
        return Err(PautaError::Config("Informe o endereço das respostas antes da chave dele.".into()));
    }
    let check = OpenAiClient::for_answers(key.clone(), &settings)?.check_model(&settings.answer_model).await;
    if let Err(e) = &check {
        let msg = e.to_string();
        if msg.contains("(invalid_api_key)") || msg.contains("(authentication_error)") {
            return Err(PautaError::Config("O endereço das respostas recusou a chave.".into()));
        }
    }
    openai::save_answer_key(&key)?;
    let mut status = get_openai_status(state)?;
    status.key_warning = check.err().map(|e| e.to_string());
    Ok(status)
}

#[tauri::command]
pub fn delete_answer_key(state: State<'_, AppState>) -> PautaResult<OpenAiStatus> {
    openai::delete_answer_key()?;
    get_openai_status(state)
}

#[tauri::command]
pub fn set_openai_settings(state: State<'_, AppState>, settings: OpenAiSettings) -> PautaResult<OpenAiStatus> {
    state.db.set_openai_settings(&settings)?;
    get_openai_status(state)
}

#[tauri::command]
pub fn set_openai_pricing(state: State<'_, AppState>, pricing: Pricing) -> PautaResult<OpenAiStatus> {
    state.db.set_pricing(&pricing)?;
    get_openai_status(state)
}

#[tauri::command]
pub fn set_monthly_limit(state: State<'_, AppState>, limit_usd: f64) -> PautaResult<BudgetStatus> {
    state.db.set_monthly_limit_at(chrono::Utc::now(), limit_usd)
}

#[tauri::command]
pub fn unlock_budget(state: State<'_, AppState>) -> PautaResult<BudgetStatus> {
    state.db.unlock_budget_for_month_at(chrono::Utc::now())
}

/// Pasta temporária apagada ao sair de escopo (sem dependência extra em produção).
mod tempfile_dir {
    use std::path::{Path, PathBuf};

    pub struct Dir(PathBuf);

    impl Dir {
        pub fn new() -> std::io::Result<Self> {
            let p = std::env::temp_dir().join(format!("pauta-import-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p)?;
            Ok(Self(p))
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

// ---------- Motor de transcrição ----------

#[derive(Debug, Serialize)]
pub struct TranscriptionInfo {
    pub settings: TranscriptionSettings,
    /// O motor local está nesta compilação do Pauta?
    pub local_available: bool,
    pub model: ModelStatus,
    /// Custo estimado por hora de reunião, em US$, para cada motor.
    pub cost_per_hour_local: f64,
    pub cost_per_hour_openai: f64,
    /// Os motores, com disponibilidade e download (ver `transcription::engines`).
    pub engines: Vec<EngineInfo>,
}

fn transcription_info(state: &AppState) -> PautaResult<TranscriptionInfo> {
    let settings = state.db.get_transcription_settings()?;
    let price = state.db.get_pricing()?.audio_usd_per_minute;
    let live_channels = if settings.live_only_others { 1 } else { 2 };
    let model = models::status(&models::models_dir()?, settings.local_model);
    let has_key = openai::load_api_key().is_ok();
    let speeds = state.db.engine_speeds()?;
    Ok(TranscriptionInfo {
        engines: transcription::engines(has_key, &settings, |e| settings.is_ready(e), |e| speeds.get(e.id()).copied()),
        model,
        local_available: transcription::local::AVAILABLE,
        cost_per_hour_local: transcription::estimated_cost_per_hour(EngineKind::Local, price, live_channels),
        cost_per_hour_openai: transcription::estimated_cost_per_hour(EngineKind::Openai, price, live_channels),
        settings,
    })
}

#[tauri::command]
pub fn get_transcription_info(state: State<'_, AppState>) -> PautaResult<TranscriptionInfo> {
    transcription_info(&state)
}

#[tauri::command]
pub fn set_transcription_settings(
    state: State<'_, AppState>,
    settings: TranscriptionSettings,
) -> PautaResult<TranscriptionInfo> {
    // O motor local preferido precisa estar disponível (a chave da OpenAI não conta aqui).
    transcription::check_engine(settings.local_engine.id(), false)?;
    state.db.set_transcription_settings(&settings)?;
    transcription_info(&state)
}

/// Põe o download do modelo de um motor local na fila e devolve o id do trabalho na hora.
/// Só é chamado depois do consentimento na interface.
#[tauri::command]
pub fn download_local_model(
    state: State<'_, AppState>,
    jobs: State<'_, Arc<JobQueue>>,
    engine: LocalEngine,
) -> PautaResult<String> {
    transcription::check_engine(engine.id(), false)?;
    let arg = match engine {
        LocalEngine::Parakeet => engine.id().to_string(),
        LocalEngine::WhisperCpu => serde_json::to_value(state.db.get_transcription_settings()?.local_model)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
    };
    Ok(jobs.enqueue(JobKind::DownloadModel, None, Some(&arg))?.id)
}
