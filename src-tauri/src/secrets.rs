use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::config::data_dir;
use crate::error::{PautaError, PautaResult};

const SERVICE_NAME: &str = "PautaDesktopMail";

/// Retorno em memória do fluxo OAuth2 (usado no login/renovação; nunca salvo completo em disco).
#[derive(Debug, Clone)]
pub struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix: i64,
}

/// Payload persistido: contém EXCLUSIVAMENTE o refresh_token (jamais o access_token).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredRefreshToken {
    refresh_token: String,
}

#[derive(Debug, Clone)]
pub struct CachedAccessToken {
    pub access_token: String,
    pub expires_at_unix: i64,
}

/// Cache em memória de access_tokens + lock assíncrono por conta para impedir
/// renovações simultâneas da mesma conta Microsoft.
#[derive(Default)]
pub struct TokenCache {
    tokens: RwLock<HashMap<String, CachedAccessToken>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl TokenCache {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn get_valid(&self, account_id: &str) -> Option<String> {
        let now = Utc::now().timestamp();
        let guard = self.tokens.read().ok()?;
        let entry = guard.get(account_id)?;
        if entry.expires_at_unix > now + 120 {
            Some(entry.access_token.clone())
        } else {
            None
        }
    }

    pub fn put(&self, account_id: &str, access_token: String, expires_at_unix: i64) {
        if let Ok(mut guard) = self.tokens.write() {
            guard.insert(
                account_id.to_string(),
                CachedAccessToken {
                    access_token,
                    expires_at_unix,
                },
            );
        }
    }

    pub fn remove(&self, account_id: &str) {
        if let Ok(mut guard) = self.tokens.write() {
            guard.remove(account_id);
        }
        if let Ok(mut guard) = self.locks.lock() {
            guard.remove(account_id);
        }
    }

    pub fn account_lock(&self, account_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self.locks.lock().expect("TokenCache lock poisoned");
        guard
            .entry(account_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

fn password_key(account_id: &str) -> String {
    format!("pauta:account:{account_id}:password")
}

#[cfg(not(windows))]
fn oauth_refresh_key(account_id: &str) -> String {
    format!("pauta:account:{account_id}:oauth_refresh")
}

fn serialize_refresh_payload(refresh_token: &str) -> PautaResult<Vec<u8>> {
    let payload = StoredRefreshToken {
        refresh_token: refresh_token.to_string(),
    };
    serde_json::to_vec(&payload)
        .map_err(|e| PautaError::Internal(format!("Falha ao serializar refresh_token: {e}")))
}

fn deserialize_refresh_payload(bytes: &[u8]) -> PautaResult<String> {
    let parsed: StoredRefreshToken = serde_json::from_slice(bytes)
        .map_err(|e| PautaError::Keyring(format!("refresh_token armazenado inválido: {e}")))?;
    if parsed.refresh_token.trim().is_empty() {
        return Err(PautaError::Keyring("refresh_token vazio no cofre.".into()));
    }
    Ok(parsed.refresh_token)
}

pub fn secrets_dir() -> PautaResult<PathBuf> {
    let dir = data_dir()?.join("secrets");
    if !dir.exists() {
        std::fs::create_dir_all(&dir)?;
    }
    Ok(dir)
}

fn secret_file_path(base_dir: &Path, account_id: &str) -> PathBuf {
    let safe_id: String = account_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    base_dir.join(format!("{safe_id}.bin"))
}

#[cfg(windows)]
mod dpapi {
    use std::ptr;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    use crate::error::{PautaError, PautaResult};

    pub fn protect(plaintext: &[u8]) -> PautaResult<Vec<u8>> {
        let mut input = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len() as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &mut input,
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(PautaError::Keyring(
                "DPAPI CryptProtectData falhou ao cifrar token.".into(),
            ));
        }

        let bytes = unsafe {
            let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
            let copy = slice.to_vec();
            LocalFree(output.pbData as _);
            copy
        };
        Ok(bytes)
    }

    pub fn unprotect(ciphertext: &[u8]) -> PautaResult<Vec<u8>> {
        let mut input = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len() as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &mut input,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(PautaError::Keyring(
                "DPAPI CryptUnprotectData falhou ao decifrar token.".into(),
            ));
        }

        let bytes = unsafe {
            let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
            let copy = slice.to_vec();
            LocalFree(output.pbData as _);
            copy
        };
        Ok(bytes)
    }
}

/// Cifra bytes sensíveis (falas, perguntas, respostas, ata, chave OpenAI).
/// No Windows usa DPAPI (`CryptProtectData`, escopo do usuário Windows).
/// Fora do Windows (testes em Docker Linux) usa envelope local próprio para garantir
/// que texto puro nunca é persistido diretamente.
pub fn protect_bytes(plaintext: &[u8]) -> PautaResult<Vec<u8>> {
    #[cfg(windows)]
    {
        dpapi::protect(plaintext)
    }
    #[cfg(not(windows))]
    {
        const MAGIC: &[u8] = b"PAUTA_DPAPI_SIM_V1:";
        const MASK: &[u8] = b"PautaLocalEnvelopeKey2026!";
        let mut out = Vec::with_capacity(MAGIC.len() + plaintext.len());
        out.extend_from_slice(MAGIC);
        for (i, b) in plaintext.iter().enumerate() {
            out.push(b ^ MASK[i % MASK.len()]);
        }
        Ok(out)
    }
}

pub fn unprotect_bytes(ciphertext: &[u8]) -> PautaResult<Vec<u8>> {
    #[cfg(windows)]
    {
        dpapi::unprotect(ciphertext)
    }
    #[cfg(not(windows))]
    {
        const MAGIC: &[u8] = b"PAUTA_DPAPI_SIM_V1:";
        const MASK: &[u8] = b"PautaLocalEnvelopeKey2026!";
        let rest = ciphertext.strip_prefix(MAGIC).ok_or_else(|| {
            PautaError::Keyring("Envelope cifrado inválido ao ler dados locais.".into())
        })?;
        let mut out = Vec::with_capacity(rest.len());
        for (i, b) in rest.iter().enumerate() {
            out.push(b ^ MASK[i % MASK.len()]);
        }
        Ok(out)
    }
}

pub fn protect_string(plaintext: &str) -> PautaResult<Vec<u8>> {
    protect_bytes(plaintext.as_bytes())
}

pub fn unprotect_string(ciphertext: &[u8]) -> PautaResult<String> {
    let bytes = unprotect_bytes(ciphertext)?;
    String::from_utf8(bytes)
        .map_err(|e| PautaError::Keyring(format!("Dados decifrados inválidos (UTF-8): {e}")))
}

/// Senhas curtas (Gmail senha de app e IMAP) permanecem no Gerenciador de Credenciais do Windows.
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

/// Salva somente o refresh_token cifrado com DPAPI do Windows em %APPDATA%\Pauta\secrets\<id>.bin
/// (sem o limite de 2560 bytes do Windows Credential Manager). Fora do Windows usa keyring.
#[cfg(windows)]
pub fn save_refresh_token_in_dir(base_dir: &Path, account_id: &str, refresh_token: &str) -> PautaResult<()> {
    if !base_dir.exists() {
        std::fs::create_dir_all(base_dir)?;
    }
    let payload = serialize_refresh_payload(refresh_token)?;
    let encrypted = dpapi::protect(&payload)?;
    let path = secret_file_path(base_dir, account_id);
    std::fs::write(&path, encrypted)?;
    Ok(())
}

#[cfg(windows)]
pub fn get_refresh_token_in_dir(base_dir: &Path, account_id: &str) -> PautaResult<String> {
    let path = secret_file_path(base_dir, account_id);
    let encrypted = std::fs::read(&path).map_err(|_| {
        PautaError::Keyring("Token Microsoft não encontrado. Refaça o login.".into())
    })?;
    let decrypted = dpapi::unprotect(&encrypted)?;
    deserialize_refresh_payload(&decrypted)
}

pub fn save_refresh_token(account_id: &str, refresh_token: &str) -> PautaResult<()> {
    #[cfg(windows)]
    {
        let dir = secrets_dir()?;
        save_refresh_token_in_dir(&dir, account_id, refresh_token)
    }
    #[cfg(not(windows))]
    {
        let payload = String::from_utf8(serialize_refresh_payload(refresh_token)?)
            .map_err(|e| PautaError::Internal(e.to_string()))?;
        let entry = keyring::Entry::new(SERVICE_NAME, &oauth_refresh_key(account_id))
            .map_err(|e| PautaError::Keyring(e.to_string()))?;
        entry
            .set_password(&payload)
            .map_err(|e| PautaError::Keyring(e.to_string()))
    }
}

pub fn get_refresh_token(account_id: &str) -> PautaResult<String> {
    #[cfg(windows)]
    {
        let dir = secrets_dir()?;
        get_refresh_token_in_dir(&dir, account_id)
    }
    #[cfg(not(windows))]
    {
        let entry = keyring::Entry::new(SERVICE_NAME, &oauth_refresh_key(account_id))
            .map_err(|e| PautaError::Keyring(e.to_string()))?;
        let raw = entry
            .get_password()
            .map_err(|e| PautaError::Keyring(format!("Token Microsoft não encontrado ({e})")))?;
        deserialize_refresh_payload(raw.as_bytes())
    }
}

pub fn delete_account_secrets(account_id: &str) {
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, &password_key(account_id)) {
        let _ = entry.delete_credential();
    }
    #[cfg(not(windows))]
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, &oauth_refresh_key(account_id)) {
        let _ = entry.delete_credential();
    }
    // Remove também eventual arquivo DPAPI em %APPDATA%\Pauta\secrets\<id>.bin
    if let Ok(dir) = secrets_dir() {
        let path = secret_file_path(&dir, account_id);
        let _ = std::fs::remove_file(path);
    }
    // Limpeza de eventual chave legada da v0 inicial no keyring
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, &format!("pauta:account:{account_id}:oauth")) {
        let _ = entry.delete_credential();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_json_contains_only_refresh_token_and_never_access_token() {
        let bytes = serialize_refresh_payload("rt_exemplo_super_longo").unwrap();
        let json = String::from_utf8(bytes).unwrap();
        assert!(json.contains("refresh_token"));
        assert!(!json.contains("access_token"));
        assert!(!json.contains("expires_at"));
        assert_eq!(
            deserialize_refresh_payload(json.as_bytes()).unwrap(),
            "rt_exemplo_super_longo"
        );
    }

    #[test]
    fn token_cache_respects_expiry_margin() {
        let cache = TokenCache::new();
        let now = Utc::now().timestamp();
        cache.put("acc-1", "tok-valido".into(), now + 3600);
        assert_eq!(cache.get_valid("acc-1").as_deref(), Some("tok-valido"));

        cache.put("acc-2", "tok-vencendo".into(), now + 60);
        assert_eq!(cache.get_valid("acc-2"), None);

        cache.remove("acc-1");
        assert_eq!(cache.get_valid("acc-1"), None);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip_handles_4000_char_token() {
        let dir = tempfile::tempdir().unwrap();
        let huge_token: String = (0..4000)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        assert_eq!(huge_token.len(), 4000);

        save_refresh_token_in_dir(dir.path(), "acc-ms-test", &huge_token).unwrap();

        // Garante que o arquivo em disco não está em texto puro.
        let raw_disk = std::fs::read(secret_file_path(dir.path(), "acc-ms-test")).unwrap();
        assert!(!String::from_utf8_lossy(&raw_disk).contains(&huge_token[..64]));

        let read_back = get_refresh_token_in_dir(dir.path(), "acc-ms-test").unwrap();
        assert_eq!(read_back, huge_token);
    }

    #[test]
    fn protect_and_unprotect_string_hides_plaintext() {
        let secret = "Transcrição confidencial sobre crédito presumido de CBS do cliente.";
        let enc = protect_string(secret).unwrap();
        assert!(!String::from_utf8_lossy(&enc).contains("confidencial"));
        assert!(!String::from_utf8_lossy(&enc).contains("presumido"));
        assert_eq!(unprotect_string(&enc).unwrap(), secret);
    }
}
