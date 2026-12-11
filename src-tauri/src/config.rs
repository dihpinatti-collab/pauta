use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{PautaError, PautaResult};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    pub microsoft_client_id: Option<String>,
}

/// Diretório persistente de dados em %APPDATA%\Pauta (no Windows).
pub fn data_dir() -> PautaResult<PathBuf> {
    let dir = if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("Pauta")
    } else if let Some(base) = directories::BaseDirs::new() {
        base.config_dir().join("Pauta")
    } else {
        return Err(PautaError::Config(
            "Não foi possível localizar %APPDATA% para gravar os dados locais.".into(),
        ));
    };

    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }
    Ok(dir)
}

pub fn db_path() -> PautaResult<PathBuf> {
    Ok(data_dir()?.join("pauta.db"))
}

pub fn attachments_temp_dir() -> PautaResult<PathBuf> {
    let dir = std::env::temp_dir().join("Pauta").join("anexos");
    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }
    Ok(dir)
}

fn is_valid_client_id(val: &str) -> bool {
    let trimmed = val.trim();
    !trimmed.is_empty() && !trimmed.starts_with("COLE-AQUI")
}

/// Lê o ID do cliente Microsoft Entra a partir de:
/// 1) variável de ambiente PAUTA_MICROSOFT_CLIENT_ID
/// 2) %APPDATA%\Pauta\pauta.config.json
/// 3) pauta.config.json ao lado do executável ou no diretório atual
pub fn load_config() -> AppConfig {
    if let Ok(env_id) = std::env::var("PAUTA_MICROSOFT_CLIENT_ID") {
        if is_valid_client_id(&env_id) {
            return AppConfig {
                microsoft_client_id: Some(env_id.trim().to_string()),
            };
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = data_dir() {
        candidates.push(dir.join("pauta.config.json"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("pauta.config.json"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("pauta.config.json"));
    }

    for path in candidates {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&raw) {
                if let Some(id) = cfg.microsoft_client_id.as_deref() {
                    if is_valid_client_id(id) {
                        cfg.microsoft_client_id = Some(id.trim().to_string());
                        return cfg;
                    }
                }
            }
        }
    }

    AppConfig::default()
}
