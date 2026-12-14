//! Motor da reunião ao vivo: junta os dois canais de transcrição, filtra eco, grava as
//! falas cifradas, dispara o pipeline de perguntas e controla o gasto durante a reunião.
//!
//! Independente de Tauri e da captura: recebe PCM16 24 kHz por canal e publica
//! `LiveUpdate` por um callback. A interface (comandos) e a captura (módulo `audio`)
//! só ligam as pontas.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::{mpsc, Mutex};

use crate::assistant::{handle_final_turn, RecentQuestions, TurnOutcome};
use crate::db::Database;
use crate::error::PautaResult;
use crate::meetings::{MeetingQuestion, MeetingTurn, TurnOrigin};
use crate::openai::budget::{UsageDelta, BLOCKED_MESSAGE};
use crate::openai::realtime::{
    is_permanent_failure, run_channel, ChannelConfig, EchoFilter, RealtimeEvent, BYTES_PER_SECOND,
};

pub type AnswerFuture = Pin<Box<dyn Future<Output = PautaResult<(String, f64)>> + Send>>;
pub type Answerer = Arc<dyn Fn(String) -> AnswerFuture + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveUpdate {
    Partial { origin: TurnOrigin, text: String },
    Turn { turn: MeetingTurn },
    Question { question: MeetingQuestion },
    Cost { month_spent_usd: f64, month_limit_usd: f64, warn: bool },
    Error { message: String },
    /// A transcrição ao vivo voltou depois de uma queda.
    Reconnected { origin: TurnOrigin },
    Ended,
}

/// Pausar (descarta o áudio, nada é enviado) e encerrar.
#[derive(Default)]
pub struct LiveControl {
    pub paused: AtomicBool,
    pub stopped: AtomicBool,
    /// Teto de gasto atingido: o áudio deixa de ir para a API, a reunião continua.
    pub transcribe_blocked: AtomicBool,
}

pub struct LiveConfig {
    pub director: ChannelConfig,
    pub others: ChannelConfig,
    /// De quanto em quanto tempo o áudio enviado entra no teto (e o teto é conferido).
    pub budget_tick: Duration,
    /// Espera entre reconexões: começa em `retry_min` e dobra até `retry_max`.
    pub retry_min: Duration,
    pub retry_max: Duration,
    /// Tempo de conexão estável depois de uma queda para considerar a transcrição de volta.
    pub recovered_after: Duration,
}

impl LiveConfig {
    pub fn new(director: ChannelConfig, others: ChannelConfig) -> Self {
        Self {
            director,
            others,
            budget_tick: Duration::from_secs(30),
            retry_min: Duration::from_secs(1),
            retry_max: Duration::from_secs(20),
            recovered_after: Duration::from_secs(3),
        }
    }
}

/// Repassa o áudio da captura para a transcrição; para quando a reunião é encerrada;
/// descarta tudo enquanto pausada ou com o teto atingido.
async fn forward(mut rx: mpsc::Receiver<Vec<u8>>, tx: mpsc::Sender<Vec<u8>>, control: Arc<LiveControl>) {
    loop {
        if control.stopped.load(Ordering::SeqCst) {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
            Ok(Some(pcm)) => {
                if control.paused.load(Ordering::SeqCst)
                    || control.stopped.load(Ordering::SeqCst)
                    || control.transcribe_blocked.load(Ordering::SeqCst)
                {
                    continue;
                }
                if tx.send(pcm).await.is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => {}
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
    cfg: ChannelConfig,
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
            let run = run_channel(cfg.clone(), &mut audio, rt_tx.clone());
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
) -> PautaResult<()>
where
    U: Fn(LiveUpdate) + Send + Sync + 'static,
{
    let on_update = Arc::new(on_update);
    db.ensure_budget_allows()?;

    // Um contador só para os dois canais: é o áudio que de fato foi para a API.
    let bytes = Arc::new(AtomicU64::new(0));
    let (ev_tx, mut ev_rx) = mpsc::channel::<ChannelEvent>(256);

    let mut channel_tasks = Vec::new();
    for (origin, audio, mut ccfg) in [
        (TurnOrigin::Diretor, director_audio, cfg.director),
        (TurnOrigin::Outros, others_audio, cfg.others),
    ] {
        ccfg.sent_bytes = bytes.clone();
        let (to_engine_tx, to_engine_rx) = mpsc::channel::<Vec<u8>>(64);
        tokio::spawn(forward(audio, to_engine_tx, control.clone()));
        channel_tasks.push(tokio::spawn(supervise(
            origin,
            ccfg,
            to_engine_rx,
            ev_tx.clone(),
            cfg.retry_min,
            cfg.retry_max,
            cfg.recovered_after,
        )));
    }
    drop(ev_tx);

    let recent = Arc::new(Mutex::new(RecentQuestions::default()));
    let mut echo = EchoFilter::default();
    let mut billed_bytes = 0u64;
    let mut tick = tokio::time::interval(cfg.budget_tick);
    tick.tick().await;
    let mut blocked_reason: Option<String> = None;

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

    loop {
        tokio::select! {
            ev = ev_rx.recv() => match ev {
                None => break,
                Some((origin, ChannelSignal::Reconnected)) => on_update(LiveUpdate::Reconnected { origin }),
                Some((origin, ChannelSignal::Event(RealtimeEvent::Partial { text, .. }))) => on_update(LiveUpdate::Partial { origin, text }),
                Some((_, ChannelSignal::Event(RealtimeEvent::Error { message }))) => on_update(LiveUpdate::Error { message }),
                Some((origin, ChannelSignal::Event(RealtimeEvent::Final { text, .. }))) => {
                    if !echo.accept(origin, &text, Instant::now()) {
                        continue;
                    }
                    let at = chrono::Utc::now().to_rfc3339();
                    match db.append_meeting_turn(&meeting_id, origin, &at, &text) {
                        Ok(turn) => on_update(LiveUpdate::Turn { turn }),
                        Err(e) => on_update(LiveUpdate::Error { message: e.to_string() }),
                    }
                    if origin == TurnOrigin::Outros {
                        let (db, recent, answerer, on_update, mid) =
                            (db.clone(), recent.clone(), answerer.clone(), on_update.clone(), meeting_id.clone());
                        tokio::spawn(async move {
                            let mut guard = recent.lock().await;
                            let outcome = handle_final_turn(&db, &mut guard, &mid, origin, &text, &at, |input| answerer(input)).await;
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
                if s.blocked && !control.transcribe_blocked.swap(true, Ordering::SeqCst) {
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
    db.finish_meeting_with_reason(&meeting_id, &chrono::Utc::now().to_rfc3339(), reason.as_deref())?;
    on_update(LiveUpdate::Ended);
    Ok(())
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
        assert!(ups.iter().any(|u| matches!(u, LiveUpdate::Question { .. })));
        assert!(matches!(ups.iter().rev().find(|u| !matches!(u, LiveUpdate::Question { .. })), Some(LiveUpdate::Ended)));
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
