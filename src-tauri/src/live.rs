//! Motor da reunião ao vivo: junta os dois canais de transcrição, filtra eco, grava as
//! falas cifradas, dispara o pipeline de perguntas e controla o gasto durante a reunião.
//!
//! Independente de Tauri e da captura: recebe PCM16 24 kHz por canal e publica
//! `LiveUpdate` por um callback. A interface (comandos) e a captura (módulo `audio`)
//! só ligam as pontas.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::{mpsc, Mutex};

use crate::assistant::{handle_final_turn, RecentQuestions, TurnOutcome};
use crate::audio::recording::{read_track, track_name, utterances, TrackWriter};
use crate::transcription::{OpenAiRealtimeEngine, TranscriptionEngine};
use crate::db::Database;
use crate::error::PautaResult;
use crate::meetings::{MeetingQuestion, MeetingTurn, TurnOrigin};
use crate::openai::budget::{UsageDelta, BLOCKED_MESSAGE};
use crate::openai::realtime::{
    is_permanent_failure, ChannelConfig, EchoFilter, RealtimeEvent, BYTES_PER_SECOND,
};

pub type AnswerFuture = Pin<Box<dyn Future<Output = PautaResult<(String, f64)>> + Send>>;
pub type Answerer = Arc<dyn Fn(String) -> AnswerFuture + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveUpdate {
    Partial { origin: TurnOrigin, text: String },
    Turn { turn: MeetingTurn },
    Question { question: MeetingQuestion },
    /// Pergunta do cliente com base na norma: a resposta está sendo buscada. A pergunta
    /// pronta chega depois em `Question`, com o mesmo `at_iso`.
    Searching { excerpt: String, at_iso: String },
    Cost { month_spent_usd: f64, month_limit_usd: f64, warn: bool },
    Error { message: String },
    /// Nenhuma voz captada desde o início: microfone ou saída de áudio errados.
    NoVoice { message: String },
    /// A transcrição ao vivo voltou depois de uma queda.
    Reconnected { origin: TurnOrigin },
    Ended,
    /// Depois do fim: o canal Eu foi transcrito a partir da gravação.
    Backfilled { turns: usize },
}

/// Pausar (descarta o áudio, nada é enviado) e encerrar.
#[derive(Default)]
pub struct LiveControl {
    pub paused: AtomicBool,
    pub stopped: AtomicBool,
    /// Teto de gasto atingido: o áudio deixa de ir para a API, a reunião continua.
    pub transcribe_blocked: AtomicBool,
    /// A transcrição ao vivo perdeu algum trecho (computador ocupado ou fim cortado): a
    /// gravação tem tudo e precisa ser transcrita de novo depois.
    pub missed: AtomicBool,
}

pub struct LiveConfig {
    /// Motor de transcrição ao vivo de cada canal; `None` = só grava (transcreve depois).
    pub director: Option<Arc<dyn TranscriptionEngine>>,
    pub others: Option<Arc<dyn TranscriptionEngine>>,
    /// Áudio que de fato foi para uma API paga (os motores pagos contam aqui).
    pub sent_bytes: Arc<AtomicU64>,
    /// Pasta da gravação local desta reunião (uma trilha por canal). `None` = não grava.
    pub recording_dir: Option<PathBuf>,
    /// Pausa que separa duas falas na gravação.
    pub utterance_gap_ms: u64,
    /// Transcrição ao vivo já desligada desde o início (sem chave, chave recusada…).
    pub transcription_off_reason: Option<String>,
    /// De quanto em quanto tempo o áudio enviado entra no teto (e o teto é conferido).
    pub budget_tick: Duration,
    /// Espera entre reconexões: começa em `retry_min` e dobra até `retry_max`.
    pub retry_min: Duration,
    pub retry_max: Duration,
    /// Tempo de conexão estável depois de uma queda para considerar a transcrição de volta.
    pub recovered_after: Duration,
    /// Depois de "Encerrar", quanto a transcrição ainda pode levar para entregar as últimas
    /// falas. Passou disso, o resto fica só na gravação ("Transcrever depois"): um motor
    /// local atrasado não segura o fim da reunião.
    pub stop_grace: Duration,
    /// Sem nenhuma voz captada por este tempo (fora da pausa), avisa uma vez: microfone
    /// desligado ou saída de áudio errada deixariam a gravação vazia sem ninguém notar.
    pub silence_warning: Duration,
    /// Início da reunião, a posição zero das trilhas. `None` = agora. Numa gravação
    /// continuada, o áudio novo entra na posição certa, depois do que já existe.
    pub origin: Option<chrono::DateTime<chrono::Utc>>,
}

impl LiveConfig {
    /// Os dois canais pela OpenAI Realtime, contando o áudio enviado num só contador.
    pub fn new(mut director: ChannelConfig, mut others: ChannelConfig) -> Self {
        let sent_bytes = Arc::new(AtomicU64::new(0));
        director.sent_bytes = sent_bytes.clone();
        others.sent_bytes = sent_bytes.clone();
        let mut cfg = Self::with_engines(
            Some(Arc::new(OpenAiRealtimeEngine { cfg: director })),
            Some(Arc::new(OpenAiRealtimeEngine { cfg: others })),
        );
        cfg.sent_bytes = sent_bytes;
        cfg
    }

    pub fn with_engines(
        director: Option<Arc<dyn TranscriptionEngine>>,
        others: Option<Arc<dyn TranscriptionEngine>>,
    ) -> Self {
        Self {
            director,
            others,
            sent_bytes: Arc::new(AtomicU64::new(0)),
            recording_dir: None,
            utterance_gap_ms: 700,
            transcription_off_reason: None,
            budget_tick: Duration::from_secs(30),
            retry_min: Duration::from_secs(1),
            retry_max: Duration::from_secs(20),
            recovered_after: Duration::from_secs(3),
            stop_grace: Duration::from_secs(3),
            silence_warning: Duration::from_secs(15),
            origin: None,
        }
    }
}

/// Repassa o áudio da captura: primeiro para a gravação local, depois para a
/// transcrição. A transcrição nunca segura a captura: se estiver atrasada ou fora do
/// ar, o trecho fica só na gravação. Pausada, nada é gravado nem enviado.
#[allow(clippy::too_many_arguments)]
async fn forward(
    origin: TurnOrigin,
    mut rx: mpsc::Receiver<Vec<u8>>,
    engine: Option<mpsc::Sender<Vec<u8>>>,
    mut recorder: Option<TrackWriter>,
    (t0, base_ms): (Instant, u64),
    control: Arc<LiveControl>,
    events: mpsc::Sender<ChannelEvent>,
    heard: Arc<AtomicU64>,
) {
    loop {
        if control.stopped.load(Ordering::SeqCst) {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
            Ok(Some(pcm)) => {
                if control.paused.load(Ordering::SeqCst) || control.stopped.load(Ordering::SeqCst) {
                    continue;
                }
                heard.fetch_add(pcm.len() as u64, Ordering::SeqCst);
                if let Some(w) = recorder.as_mut() {
                    if let Err(e) = w.push(base_ms + t0.elapsed().as_millis() as u64, &pcm) {
                        recorder = None;
                        let message = format!("A gravação local do canal parou: {e}");
                        let _ = events.send((origin, ChannelSignal::Event(RealtimeEvent::Error { message }))).await;
                    }
                }
                if control.transcribe_blocked.load(Ordering::SeqCst) {
                    continue;
                }
                if let Some(tx) = &engine {
                    if tx.try_send(pcm).is_err() && !control.missed.swap(true, Ordering::SeqCst) {
                        log::warn!("transcrição ao vivo atrasada: um trecho ficou só na gravação");
                    }
                }
            }
            Ok(None) => break,
            Err(_) => {}
        }
    }
    if let Some(mut w) = recorder {
        if let Err(e) = w.flush() {
            let message = format!("A gravação local do canal parou: {e}");
            let _ = events.send((origin, ChannelSignal::Event(RealtimeEvent::Error { message }))).await;
        }
    }
}

type ChannelEvent = (TurnOrigin, ChannelSignal);

enum ChannelSignal {
    Event(RealtimeEvent),
    Reconnected,
}

/// Mantém a transcrição de um canal viva: numa queda, avisa o motivo e reconecta com
/// espera crescente; numa falha permanente (chave, créditos), desliga só a transcrição
/// deste canal. Nunca encerra a reunião: só termina quando o áudio do canal acaba.
/// Devolve o motivo da falha que ainda estava ativa no fim, se houver.
async fn supervise(
    origin: TurnOrigin,
    engine: Arc<dyn TranscriptionEngine>,
    mut audio: mpsc::Receiver<Vec<u8>>,
    events: mpsc::Sender<ChannelEvent>,
    retry_min: Duration,
    retry_max: Duration,
    recovered_after: Duration,
) -> Option<String> {
    let (rt_tx, mut rt_rx) = mpsc::channel::<RealtimeEvent>(64);
    let pump = events.clone();
    tokio::spawn(async move {
        while let Some(e) = rt_rx.recv().await {
            if pump.send((origin, ChannelSignal::Event(e))).await.is_err() {
                break;
            }
        }
    });
    let error = |message: String| (origin, ChannelSignal::Event(RealtimeEvent::Error { message }));

    let mut delay = retry_min;
    let mut failing: Option<String> = None;
    loop {
        let opened = Instant::now();
        let result = {
            let run = engine.run_live(&mut audio, rt_tx.clone());
            tokio::pin!(run);
            loop {
                tokio::select! {
                    r = &mut run => break r,
                    // Conexão de pé há alguns segundos depois de uma queda: voltou.
                    _ = tokio::time::sleep(recovered_after), if failing.is_some() => {
                        failing = None;
                        let _ = events.send((origin, ChannelSignal::Reconnected)).await;
                    }
                }
            }
        };
        let msg = match result {
            Ok(_) => return failing,
            Err(e) => e.to_string(),
        };
        if is_permanent_failure(&msg) {
            let _ = events
                .send(error(format!("{msg} A transcrição ao vivo deste canal foi desligada; a reunião continua.")))
                .await;
            while audio.recv().await.is_some() {}
            return Some(msg);
        }
        if opened.elapsed() > Duration::from_secs(30) {
            delay = retry_min;
        }
        let _ = events.send(error(format!("{msg} Nova tentativa em {} s.", delay.as_secs().max(1)))).await;
        failing = Some(msg);
        // Espera descartando o áudio do canal; se o áudio acabar, a reunião acabou.
        let until = tokio::time::Instant::now() + delay;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(until) => break,
                chunk = audio.recv() => if chunk.is_none() { return failing; },
            }
        }
        delay = (delay * 2).min(retry_max);
    }
}

pub async fn run_live<U>(
    db: Arc<Database>,
    meeting_id: String,
    cfg: LiveConfig,
    director_audio: mpsc::Receiver<Vec<u8>>,
    others_audio: mpsc::Receiver<Vec<u8>>,
    control: Arc<LiveControl>,
    answerer: Answerer,
    on_update: U,
) -> PautaResult<chrono::DateTime<chrono::Utc>>
where
    U: Fn(LiveUpdate) + Send + Sync + 'static,
{
    let on_update = Arc::new(on_update);
    let billed = [&cfg.director, &cfg.others].iter().any(|e| e.as_ref().map(|e| e.billed()).unwrap_or(false));
    if billed {
        db.ensure_budget_allows()?;
    }
    if let Some(r) = &cfg.transcription_off_reason {
        on_update(LiveUpdate::Error {
            message: format!("Transcrição ao vivo desligada: {r} A gravação local continua; ao final, use \"Transcrever depois\"."),
        });
    }

    // Um contador só para os dois canais: é o áudio que de fato foi para a API.
    let bytes = cfg.sent_bytes.clone();
    let (ev_tx, mut ev_rx) = mpsc::channel::<ChannelEvent>(256);

    let t0 = Instant::now();
    let now_utc = chrono::Utc::now();
    let t0_utc = cfg.origin.unwrap_or(now_utc);
    let base_ms = (now_utc - t0_utc).num_milliseconds().max(0) as u64;
    let mut channel_tasks = Vec::new();
    let mut forward_tasks = Vec::new();
    // Bytes de voz que chegaram dos dois canais (fora da pausa): zero por muito tempo
    // quer dizer microfone ou saída de áudio errados.
    let heard = Arc::new(AtomicU64::new(0));
    for (origin, audio, engine_cfg) in [
        (TurnOrigin::Diretor, director_audio, cfg.director),
        (TurnOrigin::Outros, others_audio, cfg.others),
    ] {
        let recorder = match &cfg.recording_dir {
            Some(dir) => match TrackWriter::create(dir.join(track_name(origin))) {
                Ok(w) => Some(w),
                Err(e) => {
                    on_update(LiveUpdate::Error { message: format!("Não foi possível iniciar a gravação local: {e}") });
                    None
                }
            },
            None => None,
        };
        let engine_tx = engine_cfg.map(|engine| {
            let (to_engine_tx, to_engine_rx) = mpsc::channel::<Vec<u8>>(256);
            channel_tasks.push(tokio::spawn(supervise(
                origin,
                engine,
                to_engine_rx,
                ev_tx.clone(),
                cfg.retry_min,
                cfg.retry_max,
                cfg.recovered_after,
            )));
            to_engine_tx
        });
        forward_tasks.push(tokio::spawn(forward(origin, audio, engine_tx, recorder, (t0, base_ms), control.clone(), ev_tx.clone(), heard.clone())));
    }
    drop(ev_tx);

    let recent = Arc::new(Mutex::new(RecentQuestions::default()));
    let mut echo = EchoFilter::default();
    let mut billed_bytes = 0u64;
    let mut tick = tokio::time::interval(cfg.budget_tick);
    tick.tick().await;
    let mut blocked_reason: Option<String> = cfg.transcription_off_reason.clone();
    // A primeira fala transcrita (no começo e depois de um erro) prova que há créditos.
    let mut credits_confirmed = false;

    let bill = |db: &Database, billed: &mut u64| -> PautaResult<()> {
        let now_bytes = bytes.load(Ordering::SeqCst);
        if now_bytes > *billed {
            let seconds = (now_bytes - *billed) as f64 / BYTES_PER_SECOND;
            *billed = now_bytes;
            let cost = db.record_api_usage(&UsageDelta { audio_seconds: seconds, ..Default::default() })?;
            db.add_meeting_cost(&meeting_id, cost)?;
        }
        Ok(())
    };

    let mut stop_check = tokio::time::interval(Duration::from_millis(200));
    let mut stop_deadline: Option<tokio::time::Instant> = None;
    let mut silence_warned = false;
    loop {
        tokio::select! {
            _ = stop_check.tick() => {
                if !silence_warned
                    && heard.load(Ordering::SeqCst) == 0
                    && t0.elapsed() >= cfg.silence_warning
                    && !control.paused.load(Ordering::SeqCst)
                    && !control.stopped.load(Ordering::SeqCst)
                {
                    silence_warned = true;
                    log::warn!("nenhuma voz captada nos primeiros {} s", cfg.silence_warning.as_secs());
                    on_update(LiveUpdate::NoVoice {
                        message: "Nenhuma voz captada até agora. Confira o microfone e a saída de áudio do Windows; sem som, não haverá o que transcrever.".into(),
                    });
                }
                if control.stopped.load(Ordering::SeqCst) {
                    let deadline = *stop_deadline.get_or_insert_with(|| tokio::time::Instant::now() + cfg.stop_grace);
                    if tokio::time::Instant::now() >= deadline {
                        let pending = channel_tasks.iter().filter(|t| !t.is_finished()).count();
                        if pending > 0 {
                            log::info!("encerrar: transcrição ao vivo atrasada cortada; o resto fica na gravação");
                            control.missed.store(true, Ordering::SeqCst);
                            channel_tasks.iter().for_each(|t| t.abort());
                        }
                        break;
                    }
                }
            },
            ev = ev_rx.recv() => match ev {
                None => break,
                Some((origin, ChannelSignal::Reconnected)) => on_update(LiveUpdate::Reconnected { origin }),
                Some((origin, ChannelSignal::Event(RealtimeEvent::Partial { text, .. }))) => on_update(LiveUpdate::Partial { origin, text }),
                Some((_, ChannelSignal::Event(RealtimeEvent::Error { message }))) => {
                    credits_confirmed = false;
                    if billed {
                        let _ = db.note_openai_result(Some(&message));
                    }
                    on_update(LiveUpdate::Error { message });
                }
                Some((origin, ChannelSignal::Event(RealtimeEvent::Final { text, began, .. }))) => {
                    if billed && !credits_confirmed {
                        credits_confirmed = true;
                        let _ = db.note_openai_result(None);
                    }
                    if !echo.accept(origin, &text, Instant::now()) {
                        continue;
                    }
                    // A hora é a do começo da fala: é ela que casa com as anotações.
                    let ago = began.map(|b| b.elapsed().as_millis() as i64).unwrap_or(0);
                    let at = (chrono::Utc::now() - chrono::Duration::milliseconds(ago)).to_rfc3339();
                    match db.append_meeting_turn(&meeting_id, origin, &at, &text) {
                        Ok(turn) => on_update(LiveUpdate::Turn { turn }),
                        Err(e) => on_update(LiveUpdate::Error { message: e.to_string() }),
                    }
                    if origin == TurnOrigin::Outros {
                        let (db, recent, answerer, on_update, mid) =
                            (db.clone(), recent.clone(), answerer.clone(), on_update.clone(), meeting_id.clone());
                        tokio::spawn(async move {
                            let mut guard = recent.lock().await;
                            let searching = (on_update.clone(), text.clone(), at.clone());
                            let outcome = handle_final_turn(&db, &mut guard, &mid, origin, &text, &at, |input| {
                                let (notify, excerpt, at_iso) = searching;
                                notify(LiveUpdate::Searching { excerpt, at_iso });
                                answerer(input)
                            })
                            .await;
                            drop(guard);
                            match outcome {
                                Ok(TurnOutcome::Question { question_id, .. }) => {
                                    if let Ok(d) = db.get_meeting_detail(&mid) {
                                        if let Some(q) = d.questions.into_iter().find(|q| q.id == question_id) {
                                            on_update(LiveUpdate::Question { question: q });
                                        }
                                    }
                                }
                                Ok(_) => {}
                                Err(e) => on_update(LiveUpdate::Error { message: e.to_string() }),
                            }
                        });
                    }
                }
            },
            _ = tick.tick() => {
                bill(&db, &mut billed_bytes)?;
                let s = db.budget_status()?;
                on_update(LiveUpdate::Cost { month_spent_usd: s.spent_usd, month_limit_usd: s.limit_usd, warn: s.warn });
                if billed && s.blocked && !control.transcribe_blocked.swap(true, Ordering::SeqCst) {
                    blocked_reason = Some(BLOCKED_MESSAGE.to_string());
                    on_update(LiveUpdate::Error {
                        message: format!("{BLOCKED_MESSAGE} A transcrição ao vivo foi desligada; a reunião continua."),
                    });
                }
            },
        }
    }

    // Falha da transcrição que ainda estava ativa no fim vira o motivo da interrupção.
    let mut reason = blocked_reason;
    for t in forward_tasks {
        let _ = t.await;
    }
    for t in channel_tasks {
        if let Ok(Some(msg)) = t.await {
            reason.get_or_insert(msg);
        }
    }
    bill(&db, &mut billed_bytes)?;
    let s = db.budget_status()?;
    on_update(LiveUpdate::Cost { month_spent_usd: s.spent_usd, month_limit_usd: s.limit_usd, warn: s.warn });
    // O fim fica gravado antes de avisar a interface: senão a lista recarrega e ainda
    // mostra a reunião "ao vivo".
    // Uma fala longa chega depois de uma curta do outro canal que começou mais tarde.
    db.renumber_turns_by_time(&meeting_id)?;
    let ended_at = chrono::Utc::now().to_rfc3339();
    db.finish_meeting_with_reason(&meeting_id, &ended_at, reason.as_deref())?;
    on_update(LiveUpdate::Ended);

    // "Só a outra parte ao vivo": o canal Eu é transcrito da gravação depois do fim, por
    // um trabalho da fila (`crate::jobs`), sem segurar o "Encerrar". Devolve o horário
    // da posição zero das trilhas, para encaixar essas falas entre as ao vivo.
    Ok(t0_utc)
}

// ---------- Transcrever depois ----------

/// Teto de áudio por chamada ao motor local: cabe numa janela de 30 s do whisper.
const LOCAL_BLOCK_MS: u64 = 25_000;

/// Motor local: junta falas seguidas do mesmo canal em blocos de até `max_ms` de áudio,
/// com `gap_ms` de silêncio entre elas. O whisper processa cada chamada numa janela de
/// 30 s; uma fala de 5 s custa quase o mesmo que 30 s, então menos chamadas é mais rápido.
/// Cada bloco vira uma fala na transcrição, com o horário da primeira.
pub(crate) fn group_for_local(
    items: Vec<(TurnOrigin, crate::audio::recording::Frame)>,
    max_ms: u64,
    gap_ms: u64,
) -> Vec<(TurnOrigin, crate::audio::recording::Frame)> {
    let ms = |bytes: usize| (bytes as f64 / BYTES_PER_SECOND * 1000.0) as u64;
    let gap = vec![0u8; ((gap_ms as f64 / 1000.0) * BYTES_PER_SECOND) as usize & !1];
    let mut out: Vec<(TurnOrigin, crate::audio::recording::Frame)> = Vec::new();
    for (origin, f) in items {
        if let Some((last_origin, last)) = out.last_mut() {
            if *last_origin == origin && ms(last.pcm.len() + gap.len() + f.pcm.len()) <= max_ms {
                last.pcm.extend_from_slice(&gap);
                last.pcm.extend_from_slice(&f.pcm);
                continue;
            }
        }
        out.push((origin, f));
    }
    out
}


/// Começo da mensagem de uma gravação sem voz: transcrever de novo não muda nada.
pub const NO_VOICE_IN_RECORDING: &str = "Nenhuma voz foi captada nesta reunião";

/// Transcreve a gravação local da reunião, fala por fala e em ordem de horário, e grava
/// cada fala assim que sai (horário = início da reunião + posição na gravação).
///
/// `t0`: horário da posição zero das trilhas (devolvido por `run_live`); sem ele, o
/// início da reunião.
/// `only = None` ("Transcrever depois"): a gravação inteira substitui as falas atuais,
/// de uma vez, só quando termina com sucesso (cancelada ou com falha, nada muda). `only = Some(Diretor)`: só o canal Eu é ACRESCENTADO (as falas
/// ao vivo da outra parte ficam) e tudo é renumerado pelo horário no fim.
///
/// Progresso = falas processadas de total. O cancelamento é conferido entre falas; na
/// retomada (`ctx.resume_from`), as falas já processadas não são refeitas. Devolve
/// quantas falas com texto entraram nesta execução.
#[allow(clippy::too_many_arguments)]
pub async fn transcribe_recording(
    db: Arc<Database>,
    meeting_id: &str,
    recording_dir: &std::path::Path,
    engine: &dyn TranscriptionEngine,
    sent: Arc<AtomicU64>,
    gap_ms: u64,
    only: Option<TurnOrigin>,
    t0: Option<chrono::DateTime<chrono::Utc>>,
    ctx: &crate::jobs::JobCtx,
) -> PautaResult<usize> {
    if engine.billed() {
        db.ensure_budget_allows()?;
    }
    let started = db.get_meeting_detail(meeting_id)?.summary.started_at;
    let t0 = match t0 {
        Some(t) => t,
        None => chrono::DateTime::parse_from_rfc3339(&started)
            .map_err(|e| crate::error::PautaError::Internal(format!("início da reunião inválido: {e}")))?
            .with_timezone(&chrono::Utc),
    };
    let mut all: Vec<(TurnOrigin, crate::audio::recording::Frame)> = Vec::new();
    for origin in [TurnOrigin::Diretor, TurnOrigin::Outros] {
        if only.is_some_and(|o| o != origin) {
            continue;
        }
        for u in utterances(&read_track(&recording_dir.join(track_name(origin)))?, gap_ms) {
            all.push((origin, u));
        }
    }
    if all.is_empty() {
        return match only {
            None => Err(crate::error::PautaError::NoVoice(format!(
                "{NO_VOICE_IN_RECORDING}, então não há o que transcrever. Confira o microfone e a saída de áudio do Windows antes da próxima."
            ))),
            Some(_) => Ok(0),
        };
    }
    all.sort_by_key(|(_, u)| u.start_ms);
    if engine.prefers_blocks() {
        all = group_for_local(all, LOCAL_BLOCK_MS, 300);
    }
    let (origins, frames): (Vec<TurnOrigin>, Vec<_>) = all.into_iter().unzip();
    let total = frames.len();
    let mut i = (ctx.resume_from as usize).min(total);
    // Gravação inteira: as falas novas ficam em espera e só substituem as atuais no fim,
    // com sucesso. Começo do zero descarta a espera de uma tentativa anterior; retomada
    // depois de um reinício continua dela.
    let staged = only.is_none();
    if i == 0 {
        match only {
            None => db.clear_staged_turns(meeting_id)?,
            // Gravação continuada: a trilha inteira é refeita, e as falas deste canal da
            // primeira parte não podem ficar em dobro.
            Some(origin) => db.delete_channel_turns(meeting_id, origin)?,
        }
    }
    ctx.progress(i as u64, total as u64);
    // Motor local: uma fala por vez. OpenAI: até 10 falas seguidas do mesmo canal por
    // conexão (abrir uma conexão por fala seria lento).
    let step = if engine.billed() { 10 } else { 1 };
    let mut n = 0;
    while i < total && !ctx.canceled() {
        let mut j = i + 1;
        while j < total && j - i < step && origins[j] == origins[i] {
            j += 1;
        }
        if engine.billed() {
            db.ensure_budget_allows()?;
        }
        let texts = engine.transcribe_batch(&frames[i..j]).await;
        let seconds = sent.swap(0, Ordering::SeqCst) as f64 / BYTES_PER_SECOND;
        if seconds > 0.0 {
            let cost = db.record_api_usage(&UsageDelta { audio_seconds: seconds, ..Default::default() })?;
            db.add_meeting_cost(meeting_id, cost)?;
        }
        // Uma fala sem texto (só ruído) pode deslocar os horários seguintes do lote,
        // nunca o conteúdo.
        for (u, text) in frames[i..j].iter().zip(texts?) {
            if text.trim().is_empty() {
                continue;
            }
            let at = (t0 + chrono::Duration::milliseconds(u.start_ms as i64)).to_rfc3339();
            if staged {
                db.append_staged_turn(meeting_id, origins[i], &at, &text)?;
            } else {
                db.append_meeting_turn(meeting_id, origins[i], &at, &text)?;
            }
            n += 1;
        }
        i = j;
        ctx.progress(i as u64, total as u64);
    }
    if staged {
        // Cancelada: as falas atuais ficam; a espera é descartada na próxima tentativa.
        if !ctx.canceled() {
            db.commit_staged_turns(meeting_id)?;
        }
    } else {
        db.renumber_turns_by_time(meeting_id)?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    use crate::meetings::{CreateMeetingInput, MeetingMode, MeetingPlatform, ParticipantInput, LGPD_NOTICE_TEXT};
    use crate::norms::{NormChunkInput, NormState, SaveNormInput};

    fn fr(start_ms: u64, secs: f64) -> crate::audio::recording::Frame {
        crate::audio::recording::Frame { start_ms, pcm: vec![1u8; (secs * BYTES_PER_SECOND) as usize] }
    }

    #[test]
    fn local_groups_consecutive_same_channel_utterances_up_to_the_limit() {
        use TurnOrigin::*;
        let items = vec![
            (Outros, fr(0, 5.0)),
            (Outros, fr(6_000, 5.0)),
            (Outros, fr(12_000, 5.0)),
            (Diretor, fr(18_000, 4.0)),
            (Outros, fr(23_000, 10.0)),
            (Outros, fr(34_000, 10.0)),
            (Outros, fr(45_000, 10.0)),
        ];
        let g = group_for_local(items, 25_000, 300);
        let summary: Vec<(TurnOrigin, u64)> = g.iter().map(|(o, f)| (*o, f.start_ms)).collect();
        // 3 falas de 5 s cabem num bloco; o canal muda; 10+10 cabe, o terceiro passa de 25 s.
        assert_eq!(summary, vec![(Outros, 0), (Diretor, 18_000), (Outros, 23_000), (Outros, 45_000)]);
        let gap = (0.3 * BYTES_PER_SECOND) as usize;
        let five = (5.0 * BYTES_PER_SECOND) as usize;
        assert_eq!(g[0].1.pcm.len(), 3 * five + 2 * gap);
        assert!(g[0].1.pcm[five..five + gap].iter().all(|b| *b == 0), "silêncio entre as falas");
    }

    #[test]
    fn local_grouping_keeps_a_long_utterance_alone() {
        let items = vec![(TurnOrigin::Outros, fr(0, 40.0)), (TurnOrigin::Outros, fr(41_000, 2.0))];
        let g = group_for_local(items, 25_000, 300);
        assert_eq!(g.len(), 2);
    }

    /// Servidor Realtime falso: aceita várias conexões; a cada commit responde com o
    /// próximo texto da fila da conexão (na ordem em que as conexões chegam).
    async fn fake_realtime(scripts: Vec<Vec<&'static str>>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for script in scripts {
                let (sock, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let ws = tokio_tungstenite::accept_async(sock).await.unwrap();
                    let (mut tx, mut rx) = ws.split();
                    let mut queue = script.into_iter();
                    while let Some(Ok(Message::Text(t))) = rx.next().await {
                        let v: Value = serde_json::from_str(&t).unwrap();
                        if v["type"] == "input_audio_buffer.commit" {
                            if let Some(text) = queue.next() {
                                let ev = json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"x","transcript":text});
                                let _ = tx.send(Message::Text(ev.to_string())).await;
                            }
                        }
                    }
                });
            }
        });
        port
    }

    /// Servidor Realtime instável: as `failing` primeiras conexões recebem `error` e são
    /// fechadas logo depois de abertas; as seguintes respondem "texto N" a cada commit.
    async fn flaky_realtime(failing: usize, error_code: &'static str) -> (u16, Arc<AtomicU64>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let conns = Arc::new(AtomicU64::new(0));
        let counter = conns.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                let n = counter.fetch_add(1, Ordering::SeqCst) as usize;
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(sock).await else { return };
                    if n < failing {
                        let _ = ws.next().await;
                        let ev = json!({"type":"error","error":{"code":error_code,"message":"falha simulada"}});
                        let _ = ws.send(Message::Text(ev.to_string())).await;
                        let _ = ws.close(None).await;
                        return;
                    }
                    let (mut tx, mut rx) = ws.split();
                    let mut k = 0;
                    while let Some(Ok(Message::Text(t))) = rx.next().await {
                        let v: Value = serde_json::from_str(&t).unwrap();
                        if v["type"] == "input_audio_buffer.commit" {
                            k += 1;
                            let ev = json!({"type":"conversation.item.input_audio_transcription.completed","item_id":format!("x{k}"),"transcript":format!("texto {k}")});
                            let _ = tx.send(Message::Text(ev.to_string())).await;
                        }
                    }
                });
            }
        });
        (port, conns)
    }

    fn quick_cfg(url: &str) -> LiveConfig {
        let mk = || {
            let mut c = ChannelConfig::new(url, "sk-test-0123456789", "m");
            c.silence_commit = Duration::from_millis(60);
            c.drain_timeout = Duration::from_secs(2);
            c
        };
        let mut cfg = LiveConfig::new(mk(), mk());
        cfg.budget_tick = Duration::from_millis(100);
        cfg.retry_min = Duration::from_millis(50);
        cfg.retry_max = Duration::from_millis(200);
        cfg.recovered_after = Duration::from_millis(150);
        cfg
    }

    fn no_answer() -> Answerer {
        Arc::new(|_| Box::pin(async { Err::<(String, f64), _>(crate::error::PautaError::Internal("x".into())) }) as AnswerFuture)
    }

    /// O servidor fecha a conexão logo depois de aberta: aparece o erro com o motivo,
    /// a transcrição reconecta sozinha e a reunião só termina quando o áudio acaba.
    #[tokio::test]
    async fn server_drop_reports_reason_reconnects_and_keeps_meeting() {
        let (db, mid) = setup();
        let (port, conns) = flaky_realtime(2, "server_error").await;
        let cfg = quick_cfg(&format!("ws://127.0.0.1:{port}"));
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let updates = Arc::new(std::sync::Mutex::new(Vec::<LiveUpdate>::new()));
        let sink = updates.clone();
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, Arc::new(LiveControl::default()), no_answer(), move |u| {
            sink.lock().unwrap().push(u)
        }));

        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(!task.is_finished(), "a queda da transcrição não pode encerrar a reunião");
        d_tx.send(vec![0u8; 48_000]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(d_tx);
        drop(o_tx);
        task.await.unwrap().unwrap();

        assert!(conns.load(Ordering::SeqCst) >= 4, "cada canal deveria reconectar");
        let ups = updates.lock().unwrap();
        let err = ups.iter().find_map(|u| match u { LiveUpdate::Error { message } => Some(message.clone()), _ => None }).expect("erro visível");
        assert!(err.contains("falha simulada") && err.contains("Nova tentativa"), "{err}");
        assert!(ups.iter().any(|u| matches!(u, LiveUpdate::Reconnected { .. })));
        assert!(matches!(ups.last(), Some(LiveUpdate::Ended)));
        let d = db.get_meeting_detail(&mid).unwrap();
        assert_eq!(d.turns.len(), 1);
        assert!(d.summary.ended_at.is_some(), "fim gravado antes do Ended");
        assert_eq!(d.summary.end_reason, None, "transcrição voltou: fim normal");
    }

    /// Sem créditos não adianta reconectar: a transcrição do canal desliga com o motivo e
    /// a reunião continua até ser encerrada.
    #[tokio::test]
    async fn permanent_failure_turns_off_transcription_but_not_the_meeting() {
        let (db, mid) = setup();
        let (port, conns) = flaky_realtime(usize::MAX, "insufficient_quota").await;
        let cfg = quick_cfg(&format!("ws://127.0.0.1:{port}"));
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let updates = Arc::new(std::sync::Mutex::new(Vec::<LiveUpdate>::new()));
        let sink = updates.clone();
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, Arc::new(LiveControl::default()), no_answer(), move |u| {
            sink.lock().unwrap().push(u)
        }));

        tokio::time::sleep(Duration::from_millis(500)).await;
        d_tx.send(vec![0u8; 4_800]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!task.is_finished(), "sem créditos a reunião continua");
        drop(d_tx);
        drop(o_tx);
        task.await.unwrap().unwrap();

        assert_eq!(conns.load(Ordering::SeqCst), 2, "falha permanente não reconecta");
        let ups = updates.lock().unwrap();
        assert!(ups.iter().any(|u| matches!(u, LiveUpdate::Error { message } if message.contains("sem créditos") && message.contains("desligada"))));
        assert!(matches!(ups.last(), Some(LiveUpdate::Ended)));
        assert_eq!(db.budget_status().unwrap().spent_usd, 0.0, "nada foi enviado, nada é cobrado");
        let reason = db.get_meeting_detail(&mid).unwrap().summary.end_reason.expect("reunião interrompida");
        assert!(reason.contains("insufficient_quota"), "{reason}");
    }

    /// A transcrição cai de vez (sem créditos), mas a gravação local guarda o áudio todo;
    /// depois, "Transcrever depois" refaz as falas a partir da gravação.
    #[tokio::test]
    async fn recording_survives_transcription_outage_and_can_be_transcribed_later() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        let (port, _) = flaky_realtime(usize::MAX, "insufficient_quota").await;
        let mut cfg = quick_cfg(&format!("ws://127.0.0.1:{port}"));
        cfg.recording_dir = Some(rec.path().to_path_buf());
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, Arc::new(LiveControl::default()), no_answer(), |_| {}));
        tokio::time::sleep(Duration::from_millis(300)).await; // transcrição já caiu
        o_tx.send(vec![1u8; 24_000]).await.unwrap(); // 0,5 s do cliente
        tokio::time::sleep(Duration::from_millis(900)).await;
        o_tx.send(vec![2u8; 24_000]).await.unwrap(); // outra fala, depois da pausa
        d_tx.send(vec![3u8; 48_000]).await.unwrap(); // 1 s do diretor
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(d_tx);
        drop(o_tx);
        task.await.unwrap().unwrap();

        let others = read_track(&rec.path().join("outros")).unwrap();
        assert_eq!(others.len(), 2, "a gravação seguiu com a transcrição fora do ar");
        assert_eq!(read_track(&rec.path().join("eu")).unwrap().len(), 1);
        assert_eq!(db.get_meeting_detail(&mid).unwrap().turns.len(), 0);
        db.append_meeting_turn(&mid, TurnOrigin::Diretor, &chrono::Utc::now().to_rfc3339(), "fala antiga").unwrap();

        let (port, _) = flaky_realtime(0, "").await;
        let mut c = ChannelConfig::new(&format!("ws://127.0.0.1:{port}"), "sk-test-0123456789", "m");
        c.silence_commit = Duration::from_millis(60);
        c.drain_timeout = Duration::from_secs(2);
        let sent = Arc::new(AtomicU64::new(0));
        c.sent_bytes = sent.clone();
        let engine = OpenAiRealtimeEngine { cfg: c };
        let ctx = crate::jobs::JobCtx::new(Arc::new(AtomicBool::new(false)), 0, |_, _| {});
        let n = transcribe_recording(db.clone(), &mid, rec.path(), &engine, sent, 60, None, None, &ctx).await.unwrap();
        assert_eq!(n, 3);
        let d = db.get_meeting_detail(&mid).unwrap();
        let got: Vec<(TurnOrigin, String)> = d.turns.iter().map(|t| (t.origin, t.text.clone())).collect();
        // Ordenadas pelo horário da gravação; a fala antiga foi substituída.
        assert_eq!(got[0], (TurnOrigin::Outros, "texto 1".to_string()));
        assert_eq!(got.iter().filter(|(o, _)| *o == TurnOrigin::Outros).count(), 2);
        assert!(!got.iter().any(|(_, t)| t == "fala antiga"));
        assert!(db.budget_status().unwrap().spent_usd > 0.0, "o envio à API é cobrado");
    }

    /// Motor de teste: ao vivo, uma fala por trecho recebido; em lote, "eu N" (N conta
    /// as falas transcritas por este motor).
    #[derive(Default)]
    struct FakeEngine(std::sync::atomic::AtomicUsize);
    impl TranscriptionEngine for FakeEngine {
        fn label(&self) -> &'static str {
            "teste"
        }
        fn billed(&self) -> bool {
            false
        }
        fn run_live<'a>(
            &'a self,
            audio: &'a mut mpsc::Receiver<Vec<u8>>,
            events: mpsc::Sender<RealtimeEvent>,
        ) -> crate::transcription::BoxFuture<'a, PautaResult<()>> {
            Box::pin(async move {
                let mut n = 0;
                while audio.recv().await.is_some() {
                    n += 1;
                    let _ = events.send(RealtimeEvent::Final { item_id: n.to_string(), text: format!("outros {n}"), began: None }).await;
                }
                Ok(())
            })
        }
        fn transcribe_batch<'a>(
            &'a self,
            utts: &'a [crate::audio::recording::Frame],
        ) -> crate::transcription::BoxFuture<'a, PautaResult<Vec<String>>> {
            Box::pin(async move {
                Ok(utts.iter().map(|_| format!("eu {}", self.0.fetch_add(1, Ordering::SeqCst) + 1)).collect())
            })
        }
    }

    /// "Só a outra parte ao vivo": o canal Eu não vai ao vivo, fica na gravação e é
    /// transcrito no fim, encaixado entre as falas ao vivo pelo horário.
    #[tokio::test]
    async fn live_only_others_transcribes_director_at_the_end_in_time_order() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        let engine: Arc<dyn TranscriptionEngine> = Arc::new(FakeEngine::default());
        let mut cfg = LiveConfig::with_engines(None, Some(engine.clone()));
        cfg.recording_dir = Some(rec.path().to_path_buf());
        cfg.utterance_gap_ms = 100;
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, Arc::new(LiveControl::default()), no_answer(), |_| {}));
        d_tx.send(vec![1u8; 4_800]).await.unwrap(); // eu fala primeiro
        tokio::time::sleep(Duration::from_millis(300)).await;
        o_tx.send(vec![2u8; 4_800]).await.unwrap(); // a outra parte responde
        tokio::time::sleep(Duration::from_millis(300)).await;
        d_tx.send(vec![3u8; 4_800]).await.unwrap(); // eu de novo
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(d_tx);
        drop(o_tx);
        // O fim sai antes; o canal Eu é transcrito depois, por um trabalho da fila.
        let t0 = task.await.unwrap().unwrap();
        let ctx = crate::jobs::JobCtx::new(Arc::new(AtomicBool::new(false)), 0, |_, _| {});
        let n = transcribe_recording(db.clone(), &mid, rec.path(), engine.as_ref(), Arc::new(AtomicU64::new(0)), 100, Some(TurnOrigin::Diretor), Some(t0), &ctx)
            .await
            .unwrap();
        assert_eq!(n, 2);
        let d = db.get_meeting_detail(&mid).unwrap();
        let texts: Vec<&str> = d.turns.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, vec!["eu 1", "outros 1", "eu 2"]);
        assert_eq!(d.turns.iter().map(|t| t.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(d.summary.end_reason.is_none());
    }

    /// Grava três falas do canal Eu, separadas por pausas.
    fn three_utterances(dir: &std::path::Path) {
        let mut w = TrackWriter::create(dir.join("eu")).unwrap();
        for (k, ms) in [0u64, 2_000, 4_000].into_iter().enumerate() {
            w.push(ms, &vec![k as u8 + 1; 4_800]).unwrap();
        }
    }

    /// Cada fala entra no banco assim que sai; a retomada pula o que já foi feito e o
    /// cancelamento para entre falas.
    #[tokio::test]
    async fn transcription_saves_each_utterance_resumes_and_cancels() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        three_utterances(rec.path());
        let engine = FakeEngine::default();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (db2, mid2, s2) = (db.clone(), mid.clone(), seen.clone());
        // Retomada depois de um reinício na fala 1 de 3: só as duas últimas são feitas.
        let ctx = crate::jobs::JobCtx::new(Arc::new(AtomicBool::new(false)), 1, move |d, t| {
            s2.lock().unwrap().push((d, t, db2.get_meeting_detail(&mid2).unwrap().turns.len()));
        });
        let n = transcribe_recording(db.clone(), &mid, rec.path(), &engine, Arc::new(AtomicU64::new(0)), 100, None, None, &ctx)
            .await
            .unwrap();
        assert_eq!(n, 2);
        // (feito, total, falas visíveis) a cada passo: as falas novas só aparecem no fim,
        // todas de uma vez (troca atômica).
        assert_eq!(*seen.lock().unwrap(), vec![(1, 3, 0), (2, 3, 0), (3, 3, 0)]);
        assert_eq!(db.get_meeting_detail(&mid).unwrap().turns.len(), 2);

        // Cancelar depois da primeira fala: a segunda não é transcrita.
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let ctx = crate::jobs::JobCtx::new(cancel, 0, move |d, _| {
            if d == 1 {
                c2.store(true, Ordering::SeqCst);
            }
        });
        let n = transcribe_recording(db.clone(), &mid, rec.path(), &engine, Arc::new(AtomicU64::new(0)), 100, None, None, &ctx)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(db.get_meeting_detail(&mid).unwrap().turns.len(), 2, "cancelada: as falas anteriores ficam");
    }

    /// Motor que falha a partir da segunda fala.
    #[derive(Default)]
    struct FailingEngine(std::sync::atomic::AtomicUsize);
    impl TranscriptionEngine for FailingEngine {
        fn label(&self) -> &'static str {
            "falho"
        }
        fn billed(&self) -> bool {
            false
        }
        fn run_live<'a>(
            &'a self,
            _audio: &'a mut mpsc::Receiver<Vec<u8>>,
            _events: mpsc::Sender<RealtimeEvent>,
        ) -> crate::transcription::BoxFuture<'a, PautaResult<()>> {
            Box::pin(async move { Ok(()) })
        }
        fn transcribe_batch<'a>(
            &'a self,
            utts: &'a [crate::audio::recording::Frame],
        ) -> crate::transcription::BoxFuture<'a, PautaResult<Vec<String>>> {
            Box::pin(async move {
                if self.0.fetch_add(1, Ordering::SeqCst) >= 1 {
                    return Err(crate::error::PautaError::Api("motor caiu".into()));
                }
                Ok(utts.iter().map(|_| "nova".to_string()).collect())
            })
        }
    }

    fn turn_texts(db: &Database, mid: &str) -> Vec<String> {
        db.get_meeting_detail(mid).unwrap().turns.into_iter().map(|t| t.text).collect()
    }

    /// Troca atômica: cancelada, a transcrição nova não substitui as falas atuais; na
    /// execução seguinte, bem-sucedida, elas são trocadas de uma vez.
    #[tokio::test]
    async fn canceled_retranscription_keeps_current_turns() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        three_utterances(rec.path());
        db.append_meeting_turn(&mid, TurnOrigin::Outros, &chrono::Utc::now().to_rfc3339(), "fala antiga").unwrap();
        let engine = FakeEngine::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let ctx = crate::jobs::JobCtx::new(cancel, 0, move |d, _| {
            if d == 2 {
                c2.store(true, Ordering::SeqCst);
            }
        });
        transcribe_recording(db.clone(), &mid, rec.path(), &engine, Arc::new(AtomicU64::new(0)), 100, None, None, &ctx)
            .await
            .unwrap();
        assert_eq!(turn_texts(&db, &mid), vec!["fala antiga"]);

        let ctx = crate::jobs::JobCtx::new(Arc::new(AtomicBool::new(false)), 0, |_, _| {});
        let n = transcribe_recording(db.clone(), &mid, rec.path(), &engine, Arc::new(AtomicU64::new(0)), 100, None, None, &ctx)
            .await
            .unwrap();
        assert_eq!(n, 3);
        assert_eq!(turn_texts(&db, &mid), vec!["eu 3", "eu 4", "eu 5"], "a parcial cancelada não sobra");
    }

    /// Troca atômica: com falha no meio, as falas atuais ficam intactas.
    #[tokio::test]
    async fn failed_retranscription_keeps_current_turns() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        three_utterances(rec.path());
        db.append_meeting_turn(&mid, TurnOrigin::Outros, &chrono::Utc::now().to_rfc3339(), "fala antiga").unwrap();
        let ctx = crate::jobs::JobCtx::new(Arc::new(AtomicBool::new(false)), 0, |_, _| {});
        let r = transcribe_recording(db.clone(), &mid, rec.path(), &FailingEngine::default(), Arc::new(AtomicU64::new(0)), 100, None, None, &ctx).await;
        assert!(r.is_err());
        assert_eq!(turn_texts(&db, &mid), vec!["fala antiga"]);
    }

    /// Motor que leva 30 s por fala: imita o whisper local atrasado numa CPU fraca.
    struct SlowEngine;
    impl TranscriptionEngine for SlowEngine {
        fn label(&self) -> &'static str {
            "lento"
        }
        fn billed(&self) -> bool {
            false
        }
        fn run_live<'a>(
            &'a self,
            audio: &'a mut mpsc::Receiver<Vec<u8>>,
            events: mpsc::Sender<RealtimeEvent>,
        ) -> crate::transcription::BoxFuture<'a, PautaResult<()>> {
            Box::pin(async move {
                while audio.recv().await.is_some() {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    let _ = events.send(RealtimeEvent::Final { item_id: "x".into(), text: "atrasada".into(), began: None }).await;
                }
                Ok(())
            })
        }
        fn transcribe_batch<'a>(&'a self, u: &'a [crate::audio::recording::Frame]) -> crate::transcription::BoxFuture<'a, PautaResult<Vec<String>>> {
            Box::pin(async move { Ok(vec![String::new(); u.len()]) })
        }
    }

    /// "Encerrar" com a transcrição atrasada: a reunião termina em poucos segundos, sem
    /// esperar a fila; o áudio fica na gravação.
    #[tokio::test]
    async fn stop_does_not_wait_for_a_slow_engine() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        let engine: Arc<dyn TranscriptionEngine> = Arc::new(SlowEngine);
        let mut cfg = LiveConfig::with_engines(Some(engine.clone()), Some(engine));
        cfg.recording_dir = Some(rec.path().to_path_buf());
        cfg.stop_grace = Duration::from_millis(300);
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let control = Arc::new(LiveControl::default());
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, control.clone(), no_answer(), |_| {}));
        o_tx.send(vec![2u8; 4_800]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let asked = Instant::now();
        control.stopped.store(true, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(3), task).await.expect("encerrou sem esperar o motor").unwrap().unwrap();
        assert!(asked.elapsed() < Duration::from_secs(2));
        let d = db.get_meeting_detail(&mid).unwrap();
        assert!(d.summary.ended_at.is_some());
        assert!(d.turns.is_empty(), "a fala atrasada não entra depois do fim");
        assert_eq!(read_track(&rec.path().join("outros")).unwrap().len(), 1, "o áudio ficou na gravação");
        drop((d_tx, o_tx));
    }

    /// Nenhuma voz nos primeiros segundos: um aviso só, para conferir microfone e saída.
    #[tokio::test]
    async fn warns_once_when_no_voice_is_heard() {
        let (db, mid) = setup();
        let mut cfg = LiveConfig::with_engines(None, None);
        cfg.silence_warning = Duration::from_millis(300);
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let control = Arc::new(LiveControl::default());
        let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let s2 = seen.clone();
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, control.clone(), no_answer(), move |u| {
            if let LiveUpdate::NoVoice { message } = u {
                s2.lock().unwrap().push(message);
            }
        }));
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        control.stopped.store(true, Ordering::SeqCst);
        task.await.unwrap().unwrap();
        let msgs = seen.lock().unwrap().clone();
        assert_eq!(msgs.iter().filter(|m| m.contains("Nenhuma voz")).count(), 1, "{msgs:?}");
        drop((d_tx, o_tx));
    }

    #[tokio::test]
    async fn no_silence_warning_when_voice_arrives() {
        let (db, mid) = setup();
        let mut cfg = LiveConfig::with_engines(None, None);
        cfg.silence_warning = Duration::from_millis(300);
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let control = Arc::new(LiveControl::default());
        let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let s2 = seen.clone();
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, control.clone(), no_answer(), move |u| {
            if let LiveUpdate::NoVoice { message } = u {
                s2.lock().unwrap().push(message);
            }
        }));
        o_tx.send(vec![3u8; 4_800]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        control.stopped.store(true, Ordering::SeqCst);
        task.await.unwrap().unwrap();
        assert!(seen.lock().unwrap().iter().all(|m| !m.contains("Nenhuma voz")));
        drop((d_tx, o_tx));
    }

    /// Sem transcrição ao vivo (sem chave), a reunião só grava e fica marcada com o motivo.
    #[tokio::test]
    async fn record_only_meeting_keeps_audio_and_reason() {
        let (db, mid) = setup();
        let rec = tempfile::tempdir().unwrap();
        let mut cfg = quick_cfg("ws://127.0.0.1:9");
        cfg.director = None;
        cfg.others = None;
        cfg.recording_dir = Some(rec.path().to_path_buf());
        cfg.transcription_off_reason = Some("Sem chave da OpenAI.".into());
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let task = tokio::spawn(run_live(db.clone(), mid.clone(), cfg, d_rx, o_rx, Arc::new(LiveControl::default()), no_answer(), |_| {}));
        d_tx.send(vec![5u8; 4_800]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(d_tx);
        drop(o_tx);
        task.await.unwrap().unwrap();
        assert_eq!(read_track(&rec.path().join("eu")).unwrap().len(), 1);
        assert_eq!(db.get_meeting_detail(&mid).unwrap().summary.end_reason.as_deref(), Some("Sem chave da OpenAI."));
    }

    fn setup() -> (Arc<Database>, String) {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let today = chrono::Utc::now().date_naive().format("%Y-%m-%d").to_string();
        db.save_norm(&SaveNormInput {
            id: Some("n1".into()),
            title: "LC 214/2025".into(),
            subject: "Reforma".into(),
            source: "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm".into(),
            state: NormState::Conferida,
            published: "2025-01-16".into(),
            effective: "2025-01-16".into(),
            reviewed: today,
            chunks: vec![NormChunkInput {
                locator: "art. 381".into(),
                text: "O contribuinte pode apurar crédito relativo ao estoque de abertura de bens existentes na extinção do PIS e da Cofins, observado o inventário.".into(),
            }],
        })
        .unwrap();
        let m = db
            .create_meeting(&CreateMeetingInput {
                title: "Cliente".into(),
                client_name: "Empresa".into(),
                platform: MeetingPlatform::Teams,
                mode: MeetingMode::Remota,
                scope: "".into(),
                client_key: None,
                participants: vec![ParticipantInput { name: "Cliente".into(), email: None }],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap();
        (db, m.id)
    }

    #[tokio::test]
    async fn live_meeting_transcribes_answers_and_bills() {
        let (db, mid) = setup();
        // A primeira conexão é a do diretor, a segunda a do cliente.
        let port = fake_realtime(vec![
            vec!["Bom dia, vamos começar."],
            vec!["Tem crédito do estoque de abertura?"],
        ])
        .await;
        let url = format!("ws://127.0.0.1:{port}");
        let mk = || {
            let mut c = ChannelConfig::new(&url, "sk-test-0123456789", "gpt-live-transcribe");
            c.silence_commit = Duration::from_millis(60);
            c.drain_timeout = Duration::from_secs(2);
            c
        };
        let mut cfg = LiveConfig::new(mk(), mk());
        cfg.budget_tick = Duration::from_millis(100);

        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let control = Arc::new(LiveControl::default());
        let answerer: Answerer = Arc::new(|_input: String| {
            Box::pin(async { Ok(("Sim, crédito do estoque de abertura com inventário [1].".to_string(), 0.002)) }) as AnswerFuture
        });
        let updates = Arc::new(std::sync::Mutex::new(Vec::<LiveUpdate>::new()));
        let sink = updates.clone();

        let task = tokio::spawn(run_live(
            db.clone(), mid.clone(), cfg, d_rx, o_rx, control.clone(), answerer,
            move |u| sink.lock().unwrap().push(u),
        ));

        d_tx.send(vec![0u8; 48_000]).await.unwrap(); // 1 s do diretor
        tokio::time::sleep(Duration::from_millis(300)).await;
        o_tx.send(vec![0u8; 96_000]).await.unwrap(); // 2 s do cliente
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(d_tx);
        drop(o_tx);
        task.await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;

        let d = db.get_meeting_detail(&mid).unwrap();
        assert_eq!(d.turns.len(), 2);
        assert_eq!(d.questions.len(), 1);
        assert!(d.questions[0].answer.is_some());
        let s = db.budget_status().unwrap();
        // 3 s de áudio a US$ 0,017/min + 0,002 da resposta
        let expected = 3.0 / 60.0 * 0.017 + 0.002;
        assert!((s.spent_usd - 3.0 / 60.0 * 0.017).abs() < 1e-9, "áudio cobrado: {}", s.spent_usd);
        assert!((d.summary.cost_usd - expected).abs() < 1e-9, "custo da reunião: {}", d.summary.cost_usd);
        let ups = updates.lock().unwrap();
        let searching = ups.iter().position(|u| matches!(u, LiveUpdate::Searching { .. })).expect("avisa que está buscando");
        let question = ups.iter().position(|u| matches!(u, LiveUpdate::Question { .. })).expect("a pergunta chega");
        assert!(searching < question, "o aviso de busca vem antes da pergunta pronta");
        assert!(matches!(
            ups.iter().rev().find(|u| !matches!(u, LiveUpdate::Question { .. } | LiveUpdate::Searching { .. })),
            Some(LiveUpdate::Ended)
        ));
    }

    #[tokio::test]
    async fn paused_audio_is_not_sent_nor_billed() {
        let (db, mid) = setup();
        let port = fake_realtime(vec![vec![], vec![]]).await;
        let url = format!("ws://127.0.0.1:{port}");
        let mk = || {
            let mut c = ChannelConfig::new(&url, "sk-test-0123456789", "m");
            c.drain_timeout = Duration::from_millis(300);
            c
        };
        let mut cfg = LiveConfig::new(mk(), mk());
        cfg.budget_tick = Duration::from_millis(100);
        let (d_tx, d_rx) = mpsc::channel(16);
        let (o_tx, o_rx) = mpsc::channel(16);
        let control = Arc::new(LiveControl::default());
        control.paused.store(true, Ordering::SeqCst);
        let answerer: Answerer = Arc::new(|_| Box::pin(async { Err::<(String, f64), _>(crate::error::PautaError::Internal("não deve responder".into())) }) as AnswerFuture);
        let task = tokio::spawn(run_live(db.clone(), mid, cfg, d_rx, o_rx, control, answerer, |_| {}));
        d_tx.send(vec![0u8; 48_000]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(d_tx);
        drop(o_tx);
        task.await.unwrap().unwrap();
        assert_eq!(db.budget_status().unwrap().spent_usd, 0.0);
    }

    #[tokio::test]
    async fn refuses_to_start_when_budget_blocked() {
        let (db, mid) = setup();
        db.set_monthly_limit_at(chrono::Utc::now(), 0.01).unwrap();
        db.record_api_usage(&UsageDelta { output_tokens: 1_000_000, ..Default::default() }).unwrap();
        let mk = || ChannelConfig::new("ws://127.0.0.1:9", "sk-test-0123456789", "m");
        let cfg = LiveConfig::new(mk(), mk());
        let (_d_tx, d_rx) = mpsc::channel(1);
        let (_o_tx, o_rx) = mpsc::channel(1);
        let answerer: Answerer = Arc::new(|_| Box::pin(async { Err::<(String, f64), _>(crate::error::PautaError::Internal("x".into())) }) as AnswerFuture);
        let r = run_live(db, mid, cfg, d_rx, o_rx, Arc::new(LiveControl::default()), answerer, |_| {}).await;
        assert!(matches!(r, Err(crate::error::PautaError::BudgetBlocked(_))));
    }
}
