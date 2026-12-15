//! Créditos da conta da OpenAI. A API não informa o saldo: só se descobre que acabou ao
//! usar. O Pauta guarda a última resposta para avisar antes da próxima gravação.

use rusqlite::{params, OptionalExtension};

use super::{guarded, OpenAiClient};
use crate::db::Database;
use crate::error::PautaResult;

const KEY: &str = "openai_no_credits_since";

/// A mensagem de erro é de conta sem créditos ou sem cota?
pub fn is_no_credits(message: &str) -> bool {
    message.contains("(insufficient_quota)") || message.contains("(credit_balance_exhausted)")
}

impl Database {
    /// Desde quando a conta está sem créditos, pelo que a OpenAI respondeu por último.
    pub fn no_credits_since(&self) -> PautaResult<Option<String>> {
        Ok(self
            .lock()?
            .query_row("SELECT value FROM app_preferences WHERE key = ?1", params![KEY], |r| r.get(0))
            .optional()?)
    }

    /// Um uso da OpenAI funcionou (`None`) ou falhou com esta mensagem. Falhas que não são
    /// de crédito (rede, modelo) não dizem nada sobre o saldo.
    pub fn note_openai_result(&self, error: Option<&str>) -> PautaResult<()> {
        let conn = self.lock()?;
        match error {
            None => {
                conn.execute("DELETE FROM app_preferences WHERE key = ?1", params![KEY])?;
            }
            Some(e) if is_no_credits(e) => {
                conn.execute(
                    "INSERT OR IGNORE INTO app_preferences (key, value) VALUES (?1, ?2)",
                    params![KEY, chrono::Utc::now().to_rfc3339()],
                )?;
            }
            Some(_) => {}
        }
        Ok(())
    }
}

/// Confere os créditos com a menor chamada paga que existe (um vetor de uma palavra, muito
/// abaixo de um centavo). Outras falhas, como rede fora, não mudam o que já se sabia.
pub async fn check(db: &Database, client: &OpenAiClient) -> PautaResult<()> {
    let word = ["ok".to_string()];
    match guarded(db, || client.embed(&word)).await {
        Ok(_) => db.note_openai_result(None),
        Err(e) => db.note_openai_result(Some(&e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openai::{fake_server, OpenAiSettings};

    #[test]
    fn remembers_the_first_no_credits_answer_until_something_works() {
        let db = Database::open_in_memory().unwrap();
        db.note_openai_result(Some("falha de rede")).unwrap();
        assert_eq!(db.no_credits_since().unwrap(), None);
        db.note_openai_result(Some("sem créditos (credit_balance_exhausted)")).unwrap();
        let since = db.no_credits_since().unwrap().unwrap();
        db.note_openai_result(Some("sem créditos (insufficient_quota)")).unwrap();
        db.note_openai_result(Some("falha de rede")).unwrap();
        assert_eq!(db.no_credits_since().unwrap(), Some(since));
        db.note_openai_result(None).unwrap();
        assert_eq!(db.no_credits_since().unwrap(), None);
    }

    #[tokio::test]
    async fn check_updates_what_is_known_about_the_credits() {
        let db = Database::open_in_memory().unwrap();
        let out = r#"{"error":{"code":"insufficient_quota","message":"You exceeded your current quota"}}"#;
        let fake = fake_server::start(vec![("/embeddings", 429, out.into())]).await;
        let client = |url: &str| OpenAiClient::new("sk-teste-000000000000000000".into(), OpenAiSettings { base_url: url.into(), ..Default::default() }).unwrap();
        check(&db, &client(&fake.base_url)).await.unwrap();
        assert!(db.no_credits_since().unwrap().is_some());
        let ok = r#"{"data":[{"index":0,"embedding":[0.1]}],"usage":{"total_tokens":1}}"#;
        let fake = fake_server::start(vec![("/embeddings", 200, ok.into())]).await;
        check(&db, &client(&fake.base_url)).await.unwrap();
        assert!(db.no_credits_since().unwrap().is_none());
    }
}
