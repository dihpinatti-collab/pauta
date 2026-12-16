//! Transcrição ao vivo pela Realtime API da OpenAI, uma conexão WebSocket por canal
//! ("Eu" = microfone do diretor, "Outros" = saída do sistema).
//!
//! Protocolo conferido em developers.openai.com/api/docs/guides/realtime-transcription
//! (11/12/2026): `session.update` com `type: "transcription"`, áudio `audio/pcm` 24 kHz,
//! `turn_detection: null` (o Pauta decide o fim da fala pelo silêncio local e envia
//! `input_audio_buffer.commit`), texto final em
//! `conversation.item.input_audio_transcription.completed`.
//! As mensagens ficam isoladas em funções puras para ajuste rápido se a API mudar.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use crate::error::{PautaError, PautaResult};
use crate::meetings::signals::{jaccard_similarity, normalize_pt};
use crate::meetings::TurnOrigin;

/// PCM16 mono 24 kHz = 48.000 bytes por segundo.
pub const BYTES_PER_SECOND: f64 = 48_000.0;

/// Vocabulário enviado como dica ao modelo de transcrição.
pub const TAX_VOCABULARY_PROMPT: &str = "Reunião de consultoria tributária em português do Brasil. \
Termos frequentes: Reforma Tributária, IBS, CBS, Imposto Seletivo, EC 132/2023, LC 214/2025, \
PIS, Cofins, ICMS, ISS, IPI, split payment, crédito presumido, não cumulatividade, NCM, CST, CFOP, \
EFD-Contribuições, SPED, PER/DCOMP, e-CAC, Receita Federal, Comitê Gestor, alíquota de referência, \
regime regular, Simples Nacional, ressarcimento, compensação.";

#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeEvent {
    /// Texto parcial (pode mudar).
    Partial { item_id: String, text: String },
    /// Fala concluída. `began`: quando ela começou, se o motor souber (o local sabe).
    Final { item_id: String, text: String, began: Option<Instant> },
    /// Erro informado pela API (sem dados sensíveis).
    Error { message: String },
}

// ---------- Mensagens (funções puras) ----------

pub fn session_update_message(model: &str, language: &str, prompt: &str) -> Value {
    json!({
        "type": "session.update",
        "session": {
            "type": "transcription",
            "audio": {
                "input": {
                    "format": { "type": "audio/pcm", "rate": 24000 },
                    "transcription": { "model": model, "language": language, "prompt": prompt },
                    "turn_detection": null
                }
            }
        }
    })
}

pub fn append_message(pcm: &[u8]) -> Value {
    json!({
        "type": "input_audio_buffer.append",
        "audio": base64::engine::general_purpose::STANDARD.encode(pcm)
    })
}

pub fn commit_message() -> Value {
    json!({ "type": "input_audio_buffer.commit" })
}

pub fn parse_server_event(raw: &str) -> Option<RealtimeEvent> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let item_id = v["item_id"].as_str().unwrap_or("").to_string();
    match v["type"].as_str()? {
        "conversation.item.input_audio_transcription.delta" => Some(RealtimeEvent::Partial {
            item_id,
            text: v["delta"].as_str().unwrap_or("").to_string(),
        }),
        "conversation.item.input_audio_transcription.completed" => {
            let text = v["transcript"].as_str().unwrap_or("").trim().to_string();
            (!text.is_empty()).then_some(RealtimeEvent::Final { item_id, text, began: None })
        }
        "conversation.item.input_audio_transcription.failed" | "error" => {
            let msg = v["error"]["message"].as_str().unwrap_or("erro na transcrição");
            let code = v["error"]["code"].as_str().or_else(|| v["error"]["type"].as_str()).unwrap_or("");
            Some(RealtimeEvent::Error { message: friendly_error(code, msg) })
        }
        _ => None,
    }
}

/// Marca do erro ao abrir o modelo local: tentar de novo na mesma reunião não resolve.
pub const LOCAL_MODEL_FAILED: &str = "(local_model)";

/// Falhas que não se resolvem reconectando (chave recusada, sem créditos, modelo
/// indisponível): a transcrição ao vivo desliga e a gravação segue.
pub fn is_permanent_failure(message: &str) -> bool {
    [
        "(insufficient_quota)",
        "(credit_balance_exhausted)",
        "(invalid_api_key)",
        "(authentication_error)",
        "(model_not_found)",
        LOCAL_MODEL_FAILED,
    ]
        .iter()
        .any(|c| message.contains(c))
}

/// Traduz os códigos de erro mais comuns da OpenAI para uma frase que o usuário entende,
/// mantendo o código entre parênteses para suporte.
pub fn friendly_error(code: &str, message: &str) -> String {
    let base = match code {
        "insufficient_quota" | "credit_balance_exhausted" => "A conta da OpenAI está sem créditos ou atingiu a cota da API.",
        "invalid_api_key" | "authentication_error" => "A OpenAI recusou a chave. Confira a chave em Preferências.",
        "rate_limit_exceeded" => "Limite de uso da API da OpenAI atingido. Tente de novo em instantes.",
        "model_not_found" => "O modelo de transcrição não está disponível para esta chave da OpenAI.",
        _ => "",
    };
    let detail: String = redact(message).chars().take(300).collect();
    match (base.is_empty(), code.is_empty()) {
        (true, true) => detail,
        (true, false) => format!("{detail} ({code})"),
        (false, _) => format!("{base} ({code})"),
    }
}

// ---------- Conexão ----------

#[derive(Clone)]
pub struct ChannelConfig {
    pub url: String,
    pub api_key: String,
    pub model: String,
    pub language: String,
    pub prompt: String,
    /// Silêncio (sem áudio chegando) que encerra a fala e dispara o commit.
    pub silence_commit: Duration,
    /// Quanto esperar pelos textos finais depois que o áudio acabou.
    pub drain_timeout: Duration,
    /// Bytes de áudio efetivamente enviados à API (base do custo). Compartilhado entre
    /// reconexões e com o controle de gasto da reunião.
    pub sent_bytes: Arc<AtomicU64>,
}

impl ChannelConfig {
    pub fn new(url: &str, api_key: &str, model: &str) -> Self {
        Self {
            url: url.into(),
            api_key: api_key.into(),
            model: model.into(),
            language: "pt".into(),
            prompt: TAX_VOCABULARY_PROMPT.into(),
            silence_commit: Duration::from_millis(700),
            drain_timeout: Duration::from_secs(5),
            sent_bytes: Arc::new(AtomicU64::new(0)),
        }
    }
}

/// Mantém um canal: recebe PCM16 24 kHz em `audio_rx` (só trechos com voz; o silêncio
/// é cortado antes pela captura), envia à API e publica os textos em `events_tx`.
/// Termina quando `audio_rx` fecha. Devolve os segundos de áudio enviados (para o custo).
/// O receptor é emprestado: numa queda, quem chamou reconecta com o mesmo canal de áudio.
pub async fn run_channel(
    cfg: ChannelConfig,
    audio_rx: &mut mpsc::Receiver<Vec<u8>>,
    events_tx: mpsc::Sender<RealtimeEvent>,
) -> PautaResult<f64> {
    let mut request = cfg
        .url
        .as_str()
        .into_client_request()
        .map_err(|e| PautaError::Config(format!("endereço Realtime inválido: {e}")))?;
    let auth = HeaderValue::from_str(&format!("Bearer {}", cfg.api_key))
        .map_err(|_| PautaError::Config("Chave da OpenAI inválida.".into()))?;
    request.headers_mut().insert("Authorization", auth);

    let (ws, _) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(|e| PautaError::Api(format!("não foi possível abrir a transcrição ao vivo: {}", redact(&e.to_string()))))?;
    let (mut sink, mut stream) = ws.split();

    let send = |v: Value| Message::Text(v.to_string());
    sink.send(send(session_update_message(&cfg.model, &cfg.language, &cfg.prompt)))
        .await
        .map_err(ws_err)?;

    let mut seconds = 0.0f64;
    let mut pending = false;
    let mut last_audio = Instant::now();
    let mut audio_open = true;
    let mut drain_deadline: Option<Instant> = None;
    let mut awaiting = 0usize;
    let mut last_error: Option<String> = None;

    loop {
        let commit_at = last_audio + cfg.silence_commit;
        tokio::select! {
            chunk = audio_rx.recv(), if audio_open => match chunk {
                Some(pcm) if !pcm.is_empty() => {
                    sink.send(send(append_message(&pcm))).await.map_err(ws_err)?;
                    seconds += pcm.len() as f64 / BYTES_PER_SECOND;
                    cfg.sent_bytes.fetch_add(pcm.len() as u64, Ordering::SeqCst);
                    pending = true;
                    last_audio = Instant::now();
                }
                Some(_) => {}
                None => {
                    audio_open = false;
                    if pending {
                        sink.send(send(commit_message())).await.map_err(ws_err)?;
                        pending = false;
                        awaiting += 1;
                    }
                    drain_deadline = Some(Instant::now() + cfg.drain_timeout);
                }
            },
            _ = tokio::time::sleep_until(commit_at.into()), if pending => {
                sink.send(send(commit_message())).await.map_err(ws_err)?;
                pending = false;
                awaiting += 1;
            },
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(t))) => {
                    if let Some(ev) = parse_server_event(&t) {
                        if matches!(ev, RealtimeEvent::Final { .. }) {
                            awaiting = awaiting.saturating_sub(1);
                        }
                        if let RealtimeEvent::Error { message } = &ev {
                            last_error = Some(message.clone());
                        }
                        let _ = events_tx.send(ev).await;
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    // Fechamento pelo servidor com a gravação ainda aberta é falha, não fim normal.
                    if audio_open {
                        return Err(server_closed(last_error, frame.map(|f| (u16::from(f.code), f.reason.to_string()))));
                    }
                    break;
                }
                None => {
                    if audio_open {
                        return Err(server_closed(last_error, None));
                    }
                    break;
                }
                Some(Ok(_)) => {}
                // Depois de recusar (ex.: sem créditos), a OpenAI derruba a conexão sem o
                // fechamento normal: o motivo que vale é o erro que ela mandou antes.
                Some(Err(e)) => {
                    return Err(if last_error.is_some() { server_closed(last_error, None) } else { ws_err(e) });
                }
            },
            _ = tokio::time::sleep_until(drain_deadline.unwrap_or_else(Instant::now).into()), if drain_deadline.is_some() => break,
        }
        if !audio_open && awaiting == 0 {
            break;
        }
    }
    let _ = sink.send(Message::Close(None)).await;
    Ok(seconds)
}

fn server_closed(last_error: Option<String>, close: Option<(u16, String)>) -> PautaError {
    let why = match (last_error, close) {
        (Some(e), _) => e,
        (None, Some((code, reason))) if !reason.trim().is_empty() => format!("{} (código {code})", redact(reason.trim())),
        (None, Some((code, _))) => format!("o servidor da OpenAI fechou a conexão (código {code})"),
        (None, None) => "o servidor da OpenAI fechou a conexão sem informar o motivo".into(),
    };
    PautaError::Api(format!("transcrição ao vivo interrompida: {why}"))
}

fn ws_err(e: tokio_tungstenite::tungstenite::Error) -> PautaError {
    PautaError::Api(format!("transcrição ao vivo interrompida: {}", redact(&e.to_string())))
}

/// Garante que nenhum trecho parecido com chave aparece em mensagens de erro.
fn redact(s: &str) -> String {
    s.split_whitespace()
        .map(|w| if w.contains("sk-") { "[chave]" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------- Eco ----------

/// Descarta no canal "Outros" a fala que é só o eco do diretor (alto-falante captado
/// pelo microfone ou vice-versa) dentro de uma janela curta.
pub struct EchoFilter {
    window: Duration,
    recent_director: VecDeque<(Instant, String)>,
}

impl Default for EchoFilter {
    fn default() -> Self {
        Self { window: Duration::from_secs(8), recent_director: VecDeque::new() }
    }
}

impl EchoFilter {
    /// Devolve `true` se o texto deve ser mantido.
    pub fn accept(&mut self, origin: TurnOrigin, text: &str, now: Instant) -> bool {
        while let Some((t, _)) = self.recent_director.front() {
            if now.duration_since(*t) > self.window {
                self.recent_director.pop_front();
            } else {
                break;
            }
        }
        match origin {
            TurnOrigin::Diretor => {
                self.recent_director.push_back((now, text.to_string()));
                true
            }
            TurnOrigin::Outros => {
                let n = normalize_pt(text);
                !self.recent_director.iter().any(|(_, d)| {
                    let nd = normalize_pt(d);
                    (n.len() >= 12 && nd.contains(&n)) || jaccard_similarity(text, d) >= 0.6
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn session_update_matches_documented_shape() {
        let v = session_update_message("gpt-live-transcribe", "pt", "dica");
        assert_eq!(v["type"], "session.update");
        assert_eq!(v["session"]["type"], "transcription");
        assert_eq!(v["session"]["audio"]["input"]["format"]["rate"], 24000);
        assert!(v["session"]["audio"]["input"]["turn_detection"].is_null());
        assert_eq!(v["session"]["audio"]["input"]["transcription"]["language"], "pt");
    }

    #[test]
    fn parses_completed_delta_and_error() {
        let done = r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"i1","transcript":" Tem crédito? "}"#;
        assert_eq!(
            parse_server_event(done),
            Some(RealtimeEvent::Final { item_id: "i1".into(), text: "Tem crédito?".into(), began: None })
        );
        let empty = r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"i2","transcript":""}"#;
        assert_eq!(parse_server_event(empty), None);
        let err = r#"{"type":"error","error":{"message":"Invalid"}}"#;
        assert!(matches!(parse_server_event(err), Some(RealtimeEvent::Error { .. })));
        assert_eq!(parse_server_event(r#"{"type":"session.updated"}"#), None);
    }

    #[test]
    fn echo_of_director_is_dropped_on_other_channel() {
        let mut f = EchoFilter::default();
        let t0 = Instant::now();
        assert!(f.accept(TurnOrigin::Diretor, "O crédito do estoque depende do inventário", t0));
        assert!(!f.accept(TurnOrigin::Outros, "o crédito do estoque depende do inventário", t0 + Duration::from_secs(1)));
        assert!(f.accept(TurnOrigin::Outros, "E quanto ao split payment no varejo?", t0 + Duration::from_secs(2)));
        // Fora da janela, a mesma frase vale como fala do cliente.
        assert!(f.accept(TurnOrigin::Outros, "o crédito do estoque depende do inventário", t0 + Duration::from_secs(20)));
    }

    #[test]
    fn redact_hides_keys() {
        assert_eq!(redact("falhou com sk-abc123 aqui"), "falhou com [chave] aqui");
    }

    /// Servidor WebSocket falso: confere o session.update, conta os appends e responde
    /// a cada commit com um texto final.
    #[tokio::test]
    async fn channel_streams_audio_and_receives_final_text() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut auth = String::new();
            let ws = tokio_tungstenite::accept_hdr_async(sock, |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                auth = req.headers().get("authorization").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
                Ok(resp)
            })
            .await
            .unwrap();
            let (mut tx, mut rx) = ws.split();
            let mut appends = 0;
            let mut first_type = String::new();
            let mut n = 0;
            while let Some(Ok(Message::Text(t))) = rx.next().await {
                let v: Value = serde_json::from_str(&t).unwrap();
                let ty = v["type"].as_str().unwrap().to_string();
                if first_type.is_empty() {
                    first_type = ty.clone();
                }
                match ty.as_str() {
                    "input_audio_buffer.append" => appends += 1,
                    "input_audio_buffer.commit" => {
                        n += 1;
                        let ev = json!({"type":"conversation.item.input_audio_transcription.completed","item_id":format!("i{n}"),"transcript":format!("fala {n}")});
                        tx.send(Message::Text(ev.to_string())).await.unwrap();
                    }
                    _ => {}
                }
            }
            (first_type, appends, auth)
        });

        let (audio_tx, audio_rx) = mpsc::channel(16);
        let (ev_tx, mut ev_rx) = mpsc::channel(16);
        let mut cfg = ChannelConfig::new(&format!("ws://127.0.0.1:{port}"), "sk-test-0123456789", "gpt-live-transcribe");
        cfg.silence_commit = Duration::from_millis(80);
        let client = tokio::spawn(async move {
            let mut audio_rx = audio_rx;
            run_channel(cfg, &mut audio_rx, ev_tx).await
        });

        // Primeira fala (1 s), pausa que dispara o commit, segunda fala (0,5 s).
        for _ in 0..10 {
            audio_tx.send(vec![0u8; 4800]).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        for _ in 0..5 {
            audio_tx.send(vec![0u8; 4800]).await.unwrap();
        }
        drop(audio_tx);

        let seconds = client.await.unwrap().unwrap();
        assert!((seconds - 1.5).abs() < 1e-9);
        let mut finals = Vec::new();
        while let Ok(ev) = ev_rx.try_recv() {
            if let RealtimeEvent::Final { text, .. } = ev {
                finals.push(text);
            }
        }
        assert_eq!(finals, vec!["fala 1".to_string(), "fala 2".to_string()]);
        let (first, appends, auth) = server.await.unwrap();
        assert_eq!(first, "session.update");
        assert_eq!(appends, 15);
        assert_eq!(auth, "Bearer sk-test-0123456789");
    }

    #[test]
    fn friendly_error_explains_known_codes() {
        let m = friendly_error("insufficient_quota", "You exceeded your current quota");
        assert!(m.contains("sem créditos") && m.contains("insufficient_quota"), "{m}");
        assert_eq!(friendly_error("", "algo"), "algo");
        assert_eq!(friendly_error("xyz", "algo"), "algo (xyz)");
        let ev = r#"{"type":"error","error":{"type":"invalid_request_error","code":"invalid_api_key","message":"Incorrect API key provided: sk-abc"}}"#;
        match parse_server_event(ev) {
            Some(RealtimeEvent::Error { message }) => assert!(message.contains("recusou a chave"), "{message}"),
            other => panic!("esperava Error, veio {other:?}"),
        }
    }

    /// Sem créditos, a OpenAI manda `error` e fecha a conexão logo depois de aberta.
    /// Isso tem de virar falha com o motivo, não fim normal da reunião.
    #[tokio::test]
    async fn server_close_during_recording_is_an_error_with_reason() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(sock).await.unwrap();
            let _ = ws.next().await; // session.update
            let ev = json!({"type":"error","error":{"type":"insufficient_quota","code":"insufficient_quota","message":"You exceeded your current quota"}});
            ws.send(Message::Text(ev.to_string())).await.unwrap();
            let _ = ws.close(None).await;
        });

        let (audio_tx, mut audio_rx) = mpsc::channel(16);
        let (ev_tx, mut ev_rx) = mpsc::channel(16);
        let cfg = ChannelConfig::new(&format!("ws://127.0.0.1:{port}"), "sk-test-0123456789", "gpt-live-transcribe");
        let res = tokio::time::timeout(Duration::from_secs(5), run_channel(cfg, &mut audio_rx, ev_tx))
            .await
            .expect("o canal não pode ficar pendurado");
        drop(audio_tx);
        let err = res.expect_err("fechamento pelo servidor durante a gravação é falha").to_string();
        assert!(err.contains("interrompida") && err.contains("insufficient_quota"), "{err}");
        assert!(is_permanent_failure(&err));
        assert!(matches!(ev_rx.try_recv(), Ok(RealtimeEvent::Error { .. })));
    }

    /// Visto em 15/12/2026: com o saldo zerado, a OpenAI manda `credit_balance_exhausted`
    /// e derruba a conexão sem fechamento. O motivo não pode virar "connection reset",
    /// senão o canal fica reconectando a reunião inteira.
    #[tokio::test]
    async fn dropped_connection_after_no_credits_keeps_the_reason() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(sock).await.unwrap();
            let _ = ws.next().await; // session.update
            let ev = json!({"type":"error","error":{"code":"credit_balance_exhausted","message":"You have no credits remaining."}});
            ws.send(Message::Text(ev.to_string())).await.unwrap();
            drop(ws);
        });

        let (_audio_tx, mut audio_rx) = mpsc::channel(16);
        let (ev_tx, _ev_rx) = mpsc::channel(16);
        let cfg = ChannelConfig::new(&format!("ws://127.0.0.1:{port}"), "sk-test-0123456789", "gpt-live-transcribe");
        let err = tokio::time::timeout(Duration::from_secs(5), run_channel(cfg, &mut audio_rx, ev_tx))
            .await
            .expect("o canal não pode ficar pendurado")
            .unwrap_err()
            .to_string();
        assert!(err.contains("sem créditos"), "{err}");
        assert!(is_permanent_failure(&err), "{err}");
    }
}
