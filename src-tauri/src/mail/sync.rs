use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::Utc;
use futures::future::join_all;

use crate::config::load_config;
use crate::db::Database;
use crate::mail::imap::{sync_account_readonly, ImapAuth};
use crate::mail::oauth::ensure_fresh_microsoft_token;
use crate::mail::{Account, AccountSyncStatus, Provider};
use crate::secrets;

pub type StatusMap = Arc<RwLock<HashMap<String, AccountSyncStatus>>>;

pub fn new_status_map() -> StatusMap {
    Arc::new(RwLock::new(HashMap::new()))
}

fn update_status(map: &StatusMap, status: AccountSyncStatus) {
    if let Ok(mut guard) = map.write() {
        guard.insert(status.account_id.clone(), status);
    }
}

pub fn snapshot_statuses(map: &StatusMap, accounts: &[Account]) -> Vec<AccountSyncStatus> {
    let guard = map.read().ok();
    accounts
        .iter()
        .map(|acc| {
            if let Some(ref g) = guard {
                if let Some(existing) = g.get(&acc.id) {
                    return existing.clone();
                }
            }
            AccountSyncStatus {
                account_id: acc.id.clone(),
                label: acc.provider.short_label().to_string(),
                provider: acc.provider,
                state: "ok".into(),
                detail: Some("aguardando sincronização".into()),
                last_sync_iso: None,
            }
        })
        .collect()
}

/// Sincroniza uma única conta isoladamente. Erros ficam restritos ao status dela.
pub async fn sync_one_account(account: Account, db: Arc<Database>, statuses: StatusMap) {
    let label = account.provider.short_label().to_string();

    update_status(
        &statuses,
        AccountSyncStatus {
            account_id: account.id.clone(),
            label: label.clone(),
            provider: account.provider,
            state: "syncing".into(),
            detail: Some("sincronizando…".into()),
            last_sync_iso: None,
        },
    );

    let auth_result = match account.provider {
        Provider::Hotmail => {
            let cfg = load_config();
            match (cfg.microsoft_client_id, secrets::get_oauth_tokens(&account.id)) {
                (Some(client_id), Ok(tokens)) => {
                    match ensure_fresh_microsoft_token(&client_id, &tokens).await {
                        Ok(fresh) => {
                            let _ = secrets::save_oauth_tokens(&account.id, &fresh);
                            Ok(ImapAuth::XOAuth2 {
                                access_token: fresh.access_token,
                            })
                        }
                        Err(e) => Err(e.to_string()),
                    }
                }
                (None, _) => Err("Client ID Microsoft não configurado".into()),
                (_, Err(_)) => Err("login Microsoft ausente no keyring".into()),
            }
        }
        Provider::Gmail | Provider::Imap => match secrets::get_password(&account.id) {
            Ok(pass) => Ok(ImapAuth::Password(pass)),
            Err(_) => Err("senha ausente no keyring".into()),
        },
    };

    let auth = match auth_result {
        Ok(a) => a,
        Err(err_msg) => {
            update_status(
                &statuses,
                AccountSyncStatus {
                    account_id: account.id.clone(),
                    label,
                    provider: account.provider,
                    state: "error".into(),
                    detail: Some(err_msg),
                    last_sync_iso: None,
                },
            );
            return;
        }
    };

    match sync_account_readonly(&account, auth, &db).await {
        Ok(_) => {
            update_status(
                &statuses,
                AccountSyncStatus {
                    account_id: account.id.clone(),
                    label,
                    provider: account.provider,
                    state: "ok".into(),
                    detail: None,
                    last_sync_iso: Some(Utc::now().to_rfc3339()),
                },
            );
        }
        Err(e) => {
            let msg = e
                .to_string()
                .replace("Erro de conexão IMAP: ", "")
                .replace("Erro de autenticação: ", "");
            let state = if msg.contains("sem conexão") || msg.contains("tempo esgotado") {
                "offline"
            } else {
                "error"
            };
            update_status(
                &statuses,
                AccountSyncStatus {
                    account_id: account.id.clone(),
                    label,
                    provider: account.provider,
                    state: state.into(),
                    detail: Some(msg),
                    last_sync_iso: None,
                },
            );
        }
    }
}

/// Sincroniza todas as contas em paralelo, isolando falhas por conta.
pub async fn sync_all_accounts(db: Arc<Database>, statuses: StatusMap) -> Vec<AccountSyncStatus> {
    let accounts = match db.list_accounts() {
        Ok(list) => list,
        Err(_) => return Vec::new(),
    };

    let tasks = accounts
        .iter()
        .cloned()
        .map(|acc| sync_one_account(acc, Arc::clone(&db), Arc::clone(&statuses)));

    join_all(tasks).await;
    snapshot_statuses(&statuses, &accounts)
}
