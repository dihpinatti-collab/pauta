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
pub mod credits;
pub mod realtime;

use std::path::{Path, PathBuf};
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
/// Chave do endereço próprio das respostas (ex.: 9Router), separada da chave da OpenAI.
const ANSWER_KEY_FILE_NAME: &str = "respostas.bin";

/// Modelos e endereço. Os padrões seguem os nomes usados no Diego Copilot e precisam ser
/// conferidos na documentação oficial antes da homologação real.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OpenAiSettings {
    pub base_url: String,
    pub realtime_url: String,
    pub transcribe_model: String,
    pub answer_model: String,
    pub embed_model: String,
    /// Endereço próprio das respostas, compatível com a OpenAI (ex.: 9Router). Vazio = as
    /// respostas usam a OpenAI, como a transcrição.
    #[serde(default)]
    pub answer_url: String,
}

impl Default for OpenAiSettings {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com/v1".into(),
            realtime_url: "wss://api.openai.com/v1/realtime?intent=transcription".into(),
            transcribe_model: "gpt-live-transcribe".into(),
            answer_model: "gpt-5.4-mini".into(),
            embed_model: "text-embedding-3-small".into(),
            answer_url: String::new(),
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
        if self.has_own_answer_url() && !ok_http(self.answer_url.trim()) {
            return Err(PautaError::Config("O endereço das respostas deve começar com https://.".into()));
        }
        for m in [&self.transcribe_model, &self.answer_model, &self.embed_model] {
            if m.trim().is_empty() || m.len() > 100 {
                return Err(PautaError::Config("Nome de modelo inválido.".into()));
            }
        }
        Ok(())
    }

    /// As respostas saem por um endereço próprio, com chave própria?
    pub fn has_own_answer_url(&self) -> bool {
        !self.answer_url.trim().is_empty()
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

pub fn save_answer_key_in_dir(dir: &Path, key: &str) -> PautaResult<()> {
    let key = key.trim();
    if key.len() < 16 || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(PautaError::Config("Chave das respostas com formato inválido.".into()));
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(ANSWER_KEY_FILE_NAME), protect_string(key)?)?;
    Ok(())
}

pub fn load_answer_key_in_dir(dir: &Path) -> PautaResult<String> {
    let bytes = std::fs::read(dir.join(ANSWER_KEY_FILE_NAME)).map_err(|_| {
        PautaError::Config("Falta a chave das respostas em Reuniões › OpenAI e custos.".into())
    })?;
    unprotect_string(&bytes)
}

pub fn save_answer_key(key: &str) -> PautaResult<()> {
    save_answer_key_in_dir(&secrets_dir()?, key)
}
pub fn load_answer_key() -> PautaResult<String> {
    load_answer_key_in_dir(&secrets_dir()?)
}
pub fn delete_answer_key() -> PautaResult<()> {
    let p = secrets_dir()?.join(ANSWER_KEY_FILE_NAME);
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

/// Cliente das respostas (cartões e aprofundamento). Com endereço próprio, usa só a chave
/// dele: a chave da OpenAI nunca é enviada a outro endereço.
pub fn answer_client(settings: &OpenAiSettings) -> PautaResult<OpenAiClient> {
    answer_client_in_dir(&secrets_dir()?, settings)
}

pub fn answer_client_in_dir(dir: &Path, settings: &OpenAiSettings) -> PautaResult<OpenAiClient> {
    if settings.has_own_answer_url() {
        OpenAiClient::for_answers(load_answer_key_in_dir(dir)?, settings)
    } else {
        OpenAiClient::new(load_api_key_in_dir(dir)?, settings.clone())
    }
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
}

impl OpenAiClient {
    pub fn new(key: String, settings: OpenAiSettings) -> PautaResult<Self> {
        settings.validate()?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| PautaError::Internal(e.to_string()))?;
        Ok(Self { http, key, settings })
    }

    /// Cliente apontado para o endereço próprio das respostas.
    pub fn for_answers(key: String, settings: &OpenAiSettings) -> PautaResult<Self> {
        let base_url = settings.answer_url.trim().to_string();
        Self::new(key, OpenAiSettings { base_url, ..settings.clone() })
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
            let code = value["error"]["code"].as_str().or_else(|| value["error"]["type"].as_str()).unwrap_or("");
            if credits::is_no_credits(&format!("({code})")) {
                return Err(PautaError::Api(friendly_error(code, msg)));
            }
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
        let code = v["error"]["code"].as_str().filter(|c| !c.is_empty()).unwrap_or(match status.as_u16() {
            401 => "invalid_api_key",
            403 => "authentication_error",
            404 => "model_not_found",
            429 => "rate_limit_exceeded",
            _ => "",
        });
        let msg = v["error"]["message"].as_str().unwrap_or("sem mensagem");
        Err(PautaError::Api(friendly_error(code, &format!("{status}: {msg}"))))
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
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let routes = routes.clone();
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
                    reqs.lock().unwrap().push((line.clone(), auth, body));
                    let path = line.split_whitespace().nth(1).unwrap_or("");
                    let (status, json) = routes.iter()
                        .find(|(suffix, _, _)| path.ends_with(suffix))
                        .map(|(_, s, j)| (*s, j.clone()))
                        .unwrap_or((404, "{\"error\":{\"message\":\"rota\"}}".into()));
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
    fn old_settings_without_answer_url_keep_answers_on_openai() {
        let old = r#"{"base_url":"https://api.openai.com/v1","realtime_url":"wss://x/v1","transcribe_model":"m","answer_model":"a","embed_model":"e"}"#;
        let s: OpenAiSettings = serde_json::from_str(old).unwrap();
        assert!(!s.has_own_answer_url());
        s.validate().unwrap();
        assert!(OpenAiSettings { answer_url: "http://exemplo.com/v1".into(), ..s }.validate().is_err());
    }

    /// Com endereço próprio, a chave da OpenAI não serve de reserva: ela iria para fora.
    #[tokio::test]
    async fn answers_use_their_own_address_and_never_the_openai_key() {
        let dir = tempfile::tempdir().unwrap();
        save_api_key_in_dir(dir.path(), "sk-openai-0123456789abcdef").unwrap();
        let fake = fake_server::start(vec![("/responses", 200, r#"{"output_text":"Dois meses."}"#.into())]).await;
        let own = OpenAiSettings { answer_url: fake.base_url.clone(), answer_model: "cx/gpt-6-luna".into(), ..Default::default() };
        let err = answer_client_in_dir(dir.path(), &own).err().unwrap().to_string();
        assert!(err.contains("Falta a chave das respostas"), "{err}");

        save_answer_key_in_dir(dir.path(), "sk-roteador-0123456789").unwrap();
        let a = answer_client_in_dir(dir.path(), &own).unwrap().respond("i", "p", 100).await.unwrap();
        assert_eq!(a.text, "Dois meses.");
        let reqs = fake.requests.lock().unwrap();
        assert_eq!(reqs[0].1, "Bearer sk-roteador-0123456789");
        assert!(reqs[0].2.contains("cx/gpt-6-luna"));

        // Sem endereço próprio, tudo continua na OpenAI, com a chave dela.
        let c = answer_client_in_dir(dir.path(), &OpenAiSettings::default()).unwrap();
        assert_eq!(c.key, "sk-openai-0123456789abcdef");
        assert_eq!(c.settings.base_url, "https://api.openai.com/v1");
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
}
