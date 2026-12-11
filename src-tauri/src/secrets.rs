use serde::{Deserialize, Serialize};

use crate::error::{PautaError, PautaResult};

const SERVICE_NAME: &str = "PautaDesktopMail";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix: i64,
}

fn password_key(account_id: &str) -> String {
    format!("pauta:account:{account_id}:password")
}

fn oauth_key(account_id: &str) -> String {
    format!("pauta:account:{account_id}:oauth")
}

/// Armazena segredos exclusivamente no Gerenciador de Credenciais do Windows.
/// Nunca grava em disco em texto puro e nunca registra valores em log.
pub fn save_password(account_id: &str, password: &str) -> PautaResult<()> {
    let entry = keyring::Entry::new(SERVICE_NAME, &password_key(account_id))
        .map_err(|e| PautaError::Keyring(e.to_string()))?;
    entry
        .set_password(password)
        .map_err(|e| PautaError::Keyring(e.to_string()))
}

pub fn get_password(account_id: &str) -> PautaResult<String> {
    let entry = keyring::Entry::new(SERVICE_NAME, &password_key(account_id))
        .map_err(|e| PautaError::Keyring(e.to_string()))?;
    entry
        .get_password()
        .map_err(|e| PautaError::Keyring(format!("Credencial não encontrada ({e})")))
}

pub fn save_oauth_tokens(account_id: &str, tokens: &OAuthTokens) -> PautaResult<()> {
    let serialized = serde_json::to_string(tokens)
        .map_err(|e| PautaError::Internal(format!("Falha ao serializar token: {e}")))?;
    let entry = keyring::Entry::new(SERVICE_NAME, &oauth_key(account_id))
        .map_err(|e| PautaError::Keyring(e.to_string()))?;
    entry
        .set_password(&serialized)
        .map_err(|e| PautaError::Keyring(e.to_string()))
}

pub fn get_oauth_tokens(account_id: &str) -> PautaResult<OAuthTokens> {
    let entry = keyring::Entry::new(SERVICE_NAME, &oauth_key(account_id))
        .map_err(|e| PautaError::Keyring(e.to_string()))?;
    let raw = entry
        .get_password()
        .map_err(|e| PautaError::Keyring(format!("Token Microsoft não encontrado ({e})")))?;
    serde_json::from_str(&raw)
        .map_err(|e| PautaError::Keyring(format!("Token armazenado inválido: {e}")))
}

pub fn delete_account_secrets(account_id: &str) {
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, &password_key(account_id)) {
        let _ = entry.delete_credential();
    }
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, &oauth_key(account_id)) {
        let _ = entry.delete_credential();
    }
}
