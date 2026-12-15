//! Cliente da API da OpenAI usado só na seção Reuniões (exceção paga aprovada pelo
//! diretor, teto de US$ 50/mês).
//!
//! - A chave fica cifrada com DPAPI em `%APPDATA%\Pauta\secrets\openai.bin`; nunca vai
//!   para o banco, para log ou para a interface.
//! - Os nomes de modelo e o endereço base são configuráveis (Preferências), porque mudam
//!   com frequência; os testes apontam o endereço para um servidor falso local.
//! - Toda chamada paga passa antes por `ensure_budget_allows` e registra o consumo
//!   devolvido pela API em `record_api_usage`.
//! - Respostas usam `store: false`: a OpenAI não guarda a conversa.

pub mod budget;
pub mod realtime;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::openai::realtime::friendly_error;
use crate::secrets::{protect_string, secrets_dir, unprotect_string};

use budget::UsageDelta;

const SETTINGS_PREF_KEY: &str = "openai_settings";
const KEY_FILE_NAME: &str = "openai.bin";

/// Modelos e endereço. Os padrões seguem os nomes usados no Diego Copilot e precisam ser
/// conferidos na documentação oficial antes da homologação real.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpenAiSettings {
    pub base_url: String,
    pub realtime_url: String,
    pub transcribe_model: String,
    pub answer_model: String,
    pub embed_model: String,
    /// Como a transcrição ao vivo chega à nuvem. Preferências antigas não têm o campo.
    #[serde(default)]
    pub transcribe_api: TranscribeApi,
}

/// `realtime`: WebSocket da OpenAI (só a OpenAI oferece). `chunks`: cada fala vai,
/// ao fim da pausa, a `POST /audio/transcriptions` (formato Whisper), que a OpenAI e os
/// roteadores compatíveis (9Router, Groq...) aceitam.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TranscribeApi {
    #[default]
    Realtime,
    Chunks,
}

impl Default for OpenAiSettings {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com/v1".into(),
            realtime_url: "wss://api.openai.com/v1/realtime?intent=transcription".into(),
            transcribe_model: "gpt-live-transcribe".into(),
            answer_model: "gpt-5.4-mini".into(),
            embed_model: "text-embedding-3-small".into(),
            transcribe_api: TranscribeApi::Realtime,
        }
    }
}

impl OpenAiSettings {
    pub fn validate(&self) -> PautaResult<()> {
        let ok_http = |u: &str| u.starts_with("https://") || is_loopback_url(u, "http://");
        let ok_ws = |u: &str| u.starts_with("wss://") || is_loopback_url(u, "ws://");
        if !ok_http(&self.base_url) || !ok_ws(&self.realtime_url) {
            return Err(PautaError::Config(
                "Endereço da OpenAI deve usar HTTPS/WSS (http/ws só para 127.0.0.1 em testes).".into(),
            ));
        }
        for m in [&self.transcribe_model, &self.answer_model, &self.embed_model] {
            if m.trim().is_empty() || m.len() > 100 {
                return Err(PautaError::Config("Nome de modelo inválido.".into()));
            }
        }
        Ok(())
    }
}

fn is_loopback_url(u: &str, scheme: &str) -> bool {
    u.strip_prefix(scheme)
        .map(|rest| rest.starts_with("127.0.0.1:") || rest.starts_with("localhost:"))
        .unwrap_or(false)
}

// ---------- Chave ----------

fn key_path(dir: &Path) -> PathBuf {
    dir.join(KEY_FILE_NAME)
}

pub fn save_api_key_in_dir(dir: &Path, key: &str) -> PautaResult<()> {
    let key = key.trim();
    if !key.starts_with("sk-") || key.len() < 20 || key.chars().any(char::is_whitespace) {
        return Err(PautaError::Config("Chave da OpenAI com formato inválido (começa com sk-).".into()));
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(key_path(dir), protect_string(key)?)?;
    Ok(())
}

pub fn load_api_key_in_dir(dir: &Path) -> PautaResult<String> {
    let bytes = std::fs::read(key_path(dir)).map_err(|_| {
        PautaError::Config("Chave da OpenAI não cadastrada. Informe em Preferências.".into())
    })?;
    unprotect_string(&bytes)
}

pub fn has_api_key_in_dir(dir: &Path) -> bool {
    key_path(dir).exists()
}

pub fn delete_api_key_in_dir(dir: &Path) -> PautaResult<()> {
    let p = key_path(dir);
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

pub fn save_api_key(key: &str) -> PautaResult<()> {
    save_api_key_in_dir(&secrets_dir()?, key)
}
pub fn load_api_key() -> PautaResult<String> {
    load_api_key_in_dir(&secrets_dir()?)
}
pub fn has_api_key() -> bool {
    secrets_dir().map(|d| has_api_key_in_dir(&d)).unwrap_or(false)
}
pub fn delete_api_key() -> PautaResult<()> {
    delete_api_key_in_dir(&secrets_dir()?)
}

/// Mostra só o fim da chave na interface.
pub fn mask_key(key: &str) -> String {
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("sk-…{tail}")
}

// ---------- Configuração ----------

impl Database {
    pub fn get_openai_settings(&self) -> PautaResult<OpenAiSettings> {
        let conn = self.lock()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_preferences WHERE key = ?1",
                params![SETTINGS_PREF_KEY],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    pub fn set_openai_settings(&self, s: &OpenAiSettings) -> PautaResult<()> {
        s.validate()?;
        let json = serde_json::to_string(s).map_err(|e| PautaError::Internal(e.to_string()))?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_preferences (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SETTINGS_PREF_KEY, json],
        )?;
        Ok(())
    }
}

// ---------- Chamadas HTTP ----------

#[derive(Debug, Clone, PartialEq)]
pub struct TextAnswer {
    pub text: String,
    pub usage: UsageDelta,
}

pub struct OpenAiClient {
    http: reqwest::Client,
    key: String,
    pub settings: OpenAiSettings,
    /// O endereço recusou os campos opcionais da transcrição (idioma, vocabulário): as
    /// próximas falas já vão só com modelo e arquivo.
    bare_transcription: AtomicBool,
}

impl OpenAiClient {
    pub fn new(key: String, settings: OpenAiSettings) -> PautaResult<Self> {
        settings.validate()?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| PautaError::Internal(e.to_string()))?;
        Ok(Self { http, key, settings, bare_transcription: AtomicBool::new(false) })
    }

    async fn post(&self, path: &str, body: &Value) -> PautaResult<Value> {
        let url = format!("{}/{}", self.settings.base_url.trim_end_matches('/'), path);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.key)
            .json(body)
            .send()
            .await
            .map_err(|e| PautaError::Api(format!("falha de rede: {}", e.without_url())))?;
        let status = resp.status();
        let value: Value = resp
            .json()
            .await
            .map_err(|e| PautaError::Api(format!("resposta ilegível ({status}): {}", e.without_url())))?;
        if !status.is_success() {
            let msg = value["error"]["message"].as_str().unwrap_or("erro sem mensagem");
            return Err(PautaError::Api(format!("{status}: {msg}")));
        }
        Ok(value)
    }

    /// Confere a chave e o acesso ao modelo (`GET /v1/models/{modelo}`) sem gastar nada.
    /// Não detecta falta de créditos: isso a OpenAI só informa no uso.
    pub async fn check_model(&self, model: &str) -> PautaResult<()> {
        let url = format!("{}/models/{}", self.settings.base_url.trim_end_matches('/'), model);
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| PautaError::Api(format!("não foi possível falar com a OpenAI: {}", e.without_url())))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        // Roteadores compatíveis usam ids com prefixo (`cx/...`, `groq/...`) que não cabem
        // em `/models/{id}`: antes de dizer que o modelo não existe, procura nas listas.
        if status.as_u16() == 404 && self.listed_model(model).await {
            return Ok(());
        }
        Err(api_error(status, &v))
    }

    /// O modelo aparece em `GET /models` ou em `GET /models/stt` (lista de voz do 9Router)?
    async fn listed_model(&self, model: &str) -> bool {
        let base = self.settings.base_url.trim_end_matches('/');
        for url in [format!("{base}/models"), format!("{base}/models/stt")] {
            let Ok(resp) = self.http.get(&url).bearer_auth(&self.key).timeout(Duration::from_secs(15)).send().await else {
                continue;
            };
            let v: Value = resp.json().await.unwrap_or(Value::Null);
            if v["data"].as_array().into_iter().flatten().any(|m| m["id"] == model) {
                return true;
            }
        }
        false
    }

    /// Transcreve uma fala (PCM16 mono 24 kHz) em `POST /audio/transcriptions`, no
    /// formato Whisper: idioma português e o vocabulário tributário como dica. Há modelo
    /// que recusa esses campos com 400 (`cx/transcribe`, no 9Router): a fala é reenviada
    /// só com modelo e arquivo.
    pub async fn transcribe_pcm(&self, pcm: &[u8]) -> PautaResult<String> {
        let wav = wav_pcm16_mono_24k(pcm);
        if !self.bare_transcription.load(Ordering::SeqCst) {
            let hints = [
                ("language", "pt"),
                ("prompt", crate::openai::realtime::TAX_VOCABULARY_PROMPT),
                ("response_format", "json"),
            ];
            let (status, v) = self.post_audio(&hints, &wav).await?;
            if status.as_u16() != 400 {
                return transcription_text(status, &v);
            }
        }
        let (status, v) = self.post_audio(&[], &wav).await?;
        let text = transcription_text(status, &v)?;
        // Só guarda depois de funcionar: um 400 por outro motivo não tira as dicas.
        self.bare_transcription.store(true, Ordering::SeqCst);
        Ok(text)
    }

    async fn post_audio(&self, hints: &[(&str, &str)], wav: &[u8]) -> PautaResult<(reqwest::StatusCode, Value)> {
        let url = format!("{}/audio/transcriptions", self.settings.base_url.trim_end_matches('/'));
        let boundary = format!("pauta-{:016x}", rand_u64());
        let mut fields = vec![("model", self.settings.transcribe_model.as_str())];
        fields.extend_from_slice(hints);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.key)
            .header("content-type", format!("multipart/form-data; boundary={boundary}"))
            .body(multipart_body(&boundary, &fields, wav))
            .send()
            .await
            .map_err(|e| PautaError::Api(format!("falha de rede: {}", e.without_url())))?;
        let status = resp.status();
        Ok((status, resp.json().await.unwrap_or(Value::Null)))
    }

    /// Resposta de texto (Responses API) sem guardar nada do lado da OpenAI.
    pub async fn respond(&self, instructions: &str, input: &str, max_output_tokens: u32) -> PautaResult<TextAnswer> {
        let body = json!({
            "model": self.settings.answer_model,
            "instructions": instructions,
            "input": input,
            "store": false,
            "max_output_tokens": max_output_tokens,
        });
        let v = self.post("responses", &body).await?;
        let text = extract_output_text(&v);
        if text.trim().is_empty() {
            return Err(PautaError::Api("resposta vazia".into()));
        }
        Ok(TextAnswer {
            text,
            usage: UsageDelta {
                input_tokens: v["usage"]["input_tokens"].as_u64().unwrap_or(0),
                output_tokens: v["usage"]["output_tokens"].as_u64().unwrap_or(0),
                ..Default::default()
            },
        })
    }

    pub async fn embed(&self, inputs: &[String]) -> PautaResult<(Vec<Vec<f32>>, UsageDelta)> {
        if inputs.is_empty() {
            return Ok((Vec::new(), UsageDelta::default()));
        }
        let body = json!({ "model": self.settings.embed_model, "input": inputs });
        let v = self.post("embeddings", &body).await?;
        let mut rows: Vec<(usize, Vec<f32>)> = v["data"]
            .as_array()
            .ok_or_else(|| PautaError::Api("embeddings sem dados".into()))?
            .iter()
            .map(|d| {
                let idx = d["index"].as_u64().unwrap_or(0) as usize;
                let vec = d["embedding"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect())
                    .unwrap_or_default();
                (idx, vec)
            })
            .collect();
        rows.sort_by_key(|(i, _)| *i);
        if rows.len() != inputs.len() {
            return Err(PautaError::Api("quantidade de vetores diferente da pedida".into()));
        }
        let usage = UsageDelta {
            embed_tokens: v["usage"]["total_tokens"].as_u64().unwrap_or(0),
            ..Default::default()
        };
        Ok((rows.into_iter().map(|(_, v)| v).collect(), usage))
    }
}

fn transcription_text(status: reqwest::StatusCode, v: &Value) -> PautaResult<String> {
    if !status.is_success() {
        return Err(api_error(status, v));
    }
    // Sem `text`, a resposta não é uma transcrição: melhor avisar do que sumir com a fala.
    v["text"]
        .as_str()
        .map(|t| t.trim().to_string())
        .ok_or_else(|| PautaError::Api("a transcrição voltou sem texto".into()))
}

/// Erro de uma chamada, com o código entre parênteses que a reconexão entende como
/// permanente ou não (`is_permanent_failure`).
fn api_error(status: reqwest::StatusCode, v: &Value) -> PautaError {
    let code = v["error"]["code"].as_str().filter(|c| !c.is_empty()).unwrap_or(match status.as_u16() {
        401 => "invalid_api_key",
        403 => "authentication_error",
        404 => "model_not_found",
        429 => "rate_limit_exceeded",
        _ => "",
    });
    let msg = v["error"]["message"].as_str().unwrap_or("sem mensagem");
    PautaError::Api(friendly_error(code, &format!("{status}: {msg}")))
}

fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish()
}

/// Cabeçalho WAV (RIFF, PCM 16 bits, mono, 24 kHz) na frente do áudio cru.
pub fn wav_pcm16_mono_24k(pcm: &[u8]) -> Vec<u8> {
    const RATE: u32 = 24_000;
    let len = pcm.len() as u32;
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes por segundo
    w.extend_from_slice(&2u16.to_le_bytes()); // bytes por amostra
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&len.to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

/// Corpo `multipart/form-data` com campos de texto e o arquivo `fala.wav`.
fn multipart_body(boundary: &str, fields: &[(&str, &str)], wav: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(wav.len() + 1024);
    for (name, value) in fields {
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    b.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"fala.wav\"\r\nContent-Type: audio/wav\r\n\r\n")
            .as_bytes(),
    );
    b.extend_from_slice(wav);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

fn extract_output_text(v: &Value) -> String {
    if let Some(s) = v["output_text"].as_str() {
        return s.to_string();
    }
    let mut out = String::new();
    for item in v["output"].as_array().into_iter().flatten() {
        for c in item["content"].as_array().into_iter().flatten() {
            if c["type"] == "output_text" {
                out.push_str(c["text"].as_str().unwrap_or(""));
            }
        }
    }
    out
}

/// Faz uma chamada paga respeitando o teto: recusa antes de sair e registra o custo depois.
pub async fn guarded<T, F, Fut>(db: &Database, call: F) -> PautaResult<(T, f64)>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = PautaResult<(T, UsageDelta)>>,
{
    db.ensure_budget_allows()?;
    let (value, usage) = call().await?;
    let cost = db.record_api_usage(&usage)?;
    Ok((value, cost))
}

#[cfg(test)]
pub(crate) mod fake_server {
    //! Servidor HTTP falso em 127.0.0.1 para os testes (nenhuma chamada real).
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    pub struct Fake {
        pub base_url: String,
        pub requests: Arc<Mutex<Vec<(String, String, String)>>>, // (linha, autorização, corpo)
    }

    /// Responde cada pedido com o JSON da rota (por sufixo do caminho).
    pub async fn start(routes: Vec<(&'static str, u16, String)>) -> Fake {
        start_with(move |path, _| {
            routes.iter()
                .find(|(suffix, _, _)| path.ends_with(suffix))
                .map(|(_, s, j)| (*s, j.clone()))
                .unwrap_or((404, "{\"error\":{\"message\":\"rota\"}}".into()))
        })
        .await
    }

    /// Responde conforme o caminho e o corpo do pedido.
    pub async fn start_with(reply: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static) -> Fake {
        let reply = Arc::new(reply);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let reply = reply.clone();
                let reqs = reqs.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let (head_end, len) = loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 { return; }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_string();
                            let len = head.lines()
                                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                                .unwrap_or(0);
                            break (p + 4, len);
                        }
                    };
                    while buf.len() < head_end + len {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 { break; }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let line = head.lines().next().unwrap_or("").to_string();
                    let auth = head.lines()
                        .find_map(|l| l.strip_prefix("authorization: ").or_else(|| l.strip_prefix("Authorization: ")))
                        .unwrap_or("").to_string();
                    let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
                    let (status, json) = reply(line.split_whitespace().nth(1).unwrap_or(""), &body);
                    reqs.lock().unwrap().push((line, auth, body));
                    let resp = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                        json.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        Fake { base_url: format!("http://127.0.0.1:{}/v1", addr.port()), requests }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_for(base: &str) -> OpenAiSettings {
        OpenAiSettings { base_url: base.into(), ..OpenAiSettings::default() }
    }

    #[test]
    fn key_is_stored_encrypted_and_masked() {
        let dir = tempfile::tempdir().unwrap();
        let key = "sk-test-0123456789abcdefWXYZ";
        assert!(save_api_key_in_dir(dir.path(), "chave ruim").is_err());
        save_api_key_in_dir(dir.path(), key).unwrap();
        let raw = std::fs::read(dir.path().join(KEY_FILE_NAME)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains(key), "chave gravada em texto puro");
        assert_eq!(load_api_key_in_dir(dir.path()).unwrap(), key);
        assert_eq!(mask_key(key), "sk-…WXYZ");
        delete_api_key_in_dir(dir.path()).unwrap();
        assert!(!has_api_key_in_dir(dir.path()));
    }

    #[test]
    fn settings_reject_plain_http_except_loopback() {
        assert!(settings_for("http://api.exemplo.com/v1").validate().is_err());
        assert!(settings_for("http://127.0.0.1:9999/v1").validate().is_ok());
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_openai_settings().unwrap(), OpenAiSettings::default());
        let s = OpenAiSettings { answer_model: "outro-modelo".into(), ..OpenAiSettings::default() };
        db.set_openai_settings(&s).unwrap();
        assert_eq!(db.get_openai_settings().unwrap().answer_model, "outro-modelo");
    }

    #[tokio::test]
    async fn respond_sends_store_false_and_reads_usage() {
        let body = r#"{"output":[{"type":"message","content":[{"type":"output_text","text":"Sim, com crédito."}]}],"usage":{"input_tokens":120,"output_tokens":30}}"#;
        let fake = fake_server::start(vec![("/responses", 200, body.into())]).await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&fake.base_url)).unwrap();
        let a = c.respond("instr", "pergunta", 300).await.unwrap();
        assert_eq!(a.text, "Sim, com crédito.");
        assert_eq!(a.usage.input_tokens, 120);
        let reqs = fake.requests.lock().unwrap();
        let sent: Value = serde_json::from_str(&reqs[0].2).unwrap();
        assert_eq!(sent["store"], json!(false));
        assert_eq!(reqs[0].1, "Bearer sk-test-0123456789abcdef");
    }

    #[tokio::test]
    async fn api_error_is_reported_without_key() {
        let fake = fake_server::start(vec![("/responses", 401, r#"{"error":{"message":"Incorrect API key"}}"#.into())]).await;
        let key = "sk-test-SEGREDO-0123456789";
        let c = OpenAiClient::new(key.into(), settings_for(&fake.base_url)).unwrap();
        let err = c.respond("i", "p", 10).await.unwrap_err().to_string();
        assert!(err.contains("401") && !err.contains("SEGREDO"));
    }

    #[tokio::test]
    async fn check_model_explains_rejected_key_and_missing_model() {
        let ok = fake_server::start(vec![("/models/gpt-live-transcribe", 200, r#"{"id":"gpt-live-transcribe"}"#.into())]).await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&ok.base_url)).unwrap();
        c.check_model("gpt-live-transcribe").await.unwrap();
        assert!(ok.requests.lock().unwrap()[0].0.starts_with("GET /v1/models/gpt-live-transcribe"));

        let bad = fake_server::start(vec![("/models/m", 401, r#"{"error":{"message":"Incorrect API key provided: sk-test-SEGREDO"}}"#.into())]).await;
        let c = OpenAiClient::new("sk-test-SEGREDO-0123456789".into(), settings_for(&bad.base_url)).unwrap();
        let err = c.check_model("m").await.unwrap_err().to_string();
        assert!(err.contains("recusou a chave") && !err.contains("SEGREDO"), "{err}");

        let missing = fake_server::start(vec![]).await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&missing.base_url)).unwrap();
        let err = c.check_model("nao-existe").await.unwrap_err().to_string();
        assert!(err.contains("modelo de transcrição não está disponível"), "{err}");
    }

    #[tokio::test]
    async fn embed_orders_by_index() {
        let body = r#"{"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}],"usage":{"total_tokens":8}}"#;
        let fake = fake_server::start(vec![("/embeddings", 200, body.into())]).await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&fake.base_url)).unwrap();
        let (vecs, usage) = c.embed(&["a".into(), "b".into()]).await.unwrap();
        assert_eq!(vecs[0], vec![1.0, 0.0]);
        assert_eq!(usage.embed_tokens, 8);
    }

    #[tokio::test]
    async fn guarded_refuses_before_calling_when_blocked() {
        let db = Database::open_in_memory().unwrap();
        db.set_monthly_limit_at(chrono::Utc::now(), 0.01).unwrap();
        db.record_api_usage(&UsageDelta { output_tokens: 1_000_000, ..Default::default() }).unwrap();
        let called = std::sync::atomic::AtomicBool::new(false);
        let r: PautaResult<((), f64)> = guarded(&db, || async {
            called.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(((), UsageDelta::default()))
        })
        .await;
        assert!(matches!(r, Err(PautaError::BudgetBlocked(_))));
        assert!(!called.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn old_settings_without_transcribe_api_use_realtime() {
        let old = r#"{"base_url":"https://api.openai.com/v1","realtime_url":"wss://x/v1/realtime","transcribe_model":"m","answer_model":"a","embed_model":"e"}"#;
        let s: OpenAiSettings = serde_json::from_str(old).unwrap();
        assert_eq!(s.transcribe_api, TranscribeApi::Realtime);
    }

    #[test]
    fn wav_header_describes_pcm16_mono_24k() {
        let w = wav_pcm16_mono_24k(&[1, 2, 3, 4]);
        assert_eq!(w.len(), 48);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 40);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 24_000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 4);
        assert_eq!(&w[44..], &[1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn transcribe_pcm_posts_whisper_multipart() {
        let fake = fake_server::start(vec![("/audio/transcriptions", 200, r#"{"text":" Prazo de dois meses. "}"#.into())]).await;
        let settings = OpenAiSettings {
            transcribe_model: "groq/whisper-large-v3-turbo".into(),
            transcribe_api: TranscribeApi::Chunks,
            ..settings_for(&fake.base_url)
        };
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings).unwrap();
        let text = c.transcribe_pcm(&[0u8; 4_800]).await.unwrap();
        assert_eq!(text, "Prazo de dois meses.");
        let reqs = fake.requests.lock().unwrap();
        let (line, auth, body) = &reqs[0];
        assert!(line.starts_with("POST /v1/audio/transcriptions"), "{line}");
        assert_eq!(auth, "Bearer sk-test-0123456789abcdef");
        for part in ["name=\"model\"\r\n\r\ngroq/whisper-large-v3-turbo", "name=\"language\"\r\n\r\npt", "filename=\"fala.wav\"", "RIFF", "WAVEfmt "] {
            assert!(body.contains(part), "faltou {part}");
        }
    }

    /// Como o `cx/transcribe` do 9Router: 400 se vier algo além de modelo e arquivo.
    #[tokio::test]
    async fn transcribe_pcm_drops_refused_fields_and_remembers() {
        let fake = fake_server::start_with(|_, body| {
            if body.contains("name=\"language\"") {
                (400, r#"{"error":{"message":"language is not supported","code":"bad_request"}}"#.into())
            } else {
                (200, r#"{"text":"Bom dia."}"#.into())
            }
        })
        .await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&fake.base_url)).unwrap();
        assert_eq!(c.transcribe_pcm(&[0u8; 4_800]).await.unwrap(), "Bom dia.");
        assert_eq!(c.transcribe_pcm(&[0u8; 4_800]).await.unwrap(), "Bom dia.");
        let reqs = fake.requests.lock().unwrap();
        assert_eq!(reqs.len(), 3, "só a primeira fala tenta com os campos opcionais");
        assert!(!reqs[2].2.contains("name=\"prompt\"") && !reqs[2].2.contains("response_format"));
    }

    #[tokio::test]
    async fn transcribe_pcm_marks_rejected_key_as_permanent() {
        let fake = fake_server::start(vec![("/audio/transcriptions", 401, r#"{"error":{"message":"bad key"}}"#.into())]).await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&fake.base_url)).unwrap();
        let err = c.transcribe_pcm(&[0u8; 4_800]).await.unwrap_err().to_string();
        assert!(crate::openai::realtime::is_permanent_failure(&err), "{err}");
        assert!(!err.contains("0123456789abcdef"));
    }

    #[tokio::test]
    async fn check_model_finds_prefixed_ids_in_the_lists() {
        // /models/groq/whisper-large-v3-turbo dá 404 (rota inexistente); a lista de voz tem o id.
        let fake = fake_server::start(vec![
            ("/models/stt", 200, r#"{"data":[{"id":"groq/whisper-large-v3-turbo"}]}"#.into()),
            ("/v1/models", 200, r#"{"data":[{"id":"cx/gpt-6-luna"}]}"#.into()),
        ])
        .await;
        let c = OpenAiClient::new("sk-test-0123456789abcdef".into(), settings_for(&fake.base_url)).unwrap();
        c.check_model("groq/whisper-large-v3-turbo").await.unwrap();
        c.check_model("cx/gpt-6-luna").await.unwrap();
        let err = c.check_model("groq/nao-existe").await.unwrap_err().to_string();
        assert!(err.contains("(model_not_found)"), "{err}");
    }
}
