use std::time::Duration;

use chrono::Utc;
use oauth2::basic::BasicClient;
use oauth2::reqwest::async_http_client;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, CsrfToken, PkceCodeChallenge, RedirectUrl, RefreshToken,
    Scope, TokenResponse, TokenUrl,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::error::{PautaError, PautaResult};
use crate::secrets::OAuthTokens;

const MS_AUTH_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
const MS_TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

const SCOPE_OFFLINE: &str = "offline_access";
const SCOPE_IMAP: &str = "https://outlook.office.com/IMAP.AccessAsUser.All";
const SCOPE_SMTP: &str = "https://outlook.office.com/SMTP.Send";

fn build_microsoft_client(client_id: &str, redirect_url: Option<String>) -> PautaResult<BasicClient> {
    let auth_url = AuthUrl::new(MS_AUTH_URL.to_string())
        .map_err(|e| PautaError::Config(format!("URL de autorização inválida: {e}")))?;
    let token_url = TokenUrl::new(MS_TOKEN_URL.to_string())
        .map_err(|e| PautaError::Config(format!("URL de token inválida: {e}")))?;

    // Cliente público (sem client_secret), conforme especificação Microsoft Entra Desktop/Mobile.
    let mut client = BasicClient::new(
        ClientId::new(client_id.to_string()),
        None,
        auth_url,
        Some(token_url),
    );
    if let Some(redir) = redirect_url {
        let parsed = RedirectUrl::new(redir)
            .map_err(|e| PautaError::Config(format!("Redirect URI inválida: {e}")))?;
        client = client.set_redirect_uri(parsed);
    }
    Ok(client)
}

/// Aguarda em laço o retorno OAuth2 no loopback até receber `code` ou `error`
/// dentro do prazo total (`timeout`). Ignora conexões vazias antecipadas do navegador
/// e responde 404 para `/favicon.ico` ou outras rotas auxiliares.
async fn wait_for_oauth_callback(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
) -> PautaResult<String> {
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(PautaError::Auth(
                "Tempo esgotado aguardando o login Microsoft no navegador.".into(),
            ));
        }
        let remaining = deadline - now;

        let (mut stream, _) = tokio::time::timeout(remaining, listener.accept())
            .await
            .map_err(|_| {
                PautaError::Auth("Tempo esgotado aguardando o login Microsoft no navegador.".into())
            })??;

        let mut buf = vec![0u8; 8192];
        let read_res = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await;
        let n = match read_res {
            Ok(Ok(n)) if n > 0 => n,
            // Conexão antecipada vazia (preconnect) ou fechada pelo navegador: segue aguardando.
            _ => continue,
        };

        let req_str = String::from_utf8_lossy(&buf[..n]);
        let request_line = req_str.lines().next().unwrap_or("");
        let path_and_query = request_line.split_whitespace().nth(1).unwrap_or("/");

        let Ok(parsed) = Url::parse(&format!("http://127.0.0.1{path_and_query}")) else {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            let _ = stream.shutdown().await;
            continue;
        };

        let mut code: Option<String> = None;
        let mut returned_state: Option<String> = None;
        let mut oauth_error: Option<String> = None;

        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => returned_state = Some(v.into_owned()),
                "error_description" | "error" => {
                    if oauth_error.is_none() {
                        oauth_error = Some(v.into_owned());
                    }
                }
                _ => {}
            }
        }

        // Requisições auxiliares (ex.: /favicon.ico) recebem 404 sem interromper o laço.
        if code.is_none() && oauth_error.is_none() {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            let _ = stream.shutdown().await;
            continue;
        }

        let html_response = if oauth_error.is_none() && code.is_some() {
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
            <!doctype html><html lang='pt-BR'><body style='font-family:Segoe UI,sans-serif;padding:40px;color:#1C2026'>\
            <h2>Conta Microsoft conectada ao Pauta</h2>\
            <p>Você já pode fechar esta aba e voltar para o aplicativo.</p></body></html>"
        } else {
            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\
            <!doctype html><html lang='pt-BR'><body style='font-family:Segoe UI,sans-serif;padding:40px;color:#9C2B2B'>\
            <h2>Login Microsoft não concluído</h2>\
            <p>Volte ao Pauta para ver o detalhe do erro e tentar novamente.</p></body></html>"
        };
        let _ = stream.write_all(html_response.as_bytes()).await;
        let _ = stream.shutdown().await;

        if let Some(err) = oauth_error {
            return Err(PautaError::Auth(format!("Microsoft recusou o login: {err}")));
        }

        if returned_state.as_deref() != Some(expected_state) {
            return Err(PautaError::Auth(
                "Falha de verificação CSRF no retorno do login Microsoft.".into(),
            ));
        }

        return code.ok_or_else(|| {
            PautaError::Auth("Código de autorização Microsoft ausente no retorno.".into())
        });
    }
}

/// Inicia fluxo OAuth2 com PKCE e callback loopback em http://127.0.0.1:<porta>.
/// Chama `open_browser(auth_url)` para abrir o navegador padrão do Windows.
pub async fn authorize_microsoft_pkce<F>(
    client_id: &str,
    login_hint: Option<&str>,
    open_browser: F,
) -> PautaResult<OAuthTokens>
where
    F: FnOnce(&str) -> PautaResult<()>,
{
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    // Usa 127.0.0.1 explícito (RFC 8252) para evitar divergência IPv4/IPv6 de `localhost`.
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let client = build_microsoft_client(client_id, Some(redirect_uri))?;
    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();

    let mut auth_req = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new(SCOPE_OFFLINE.to_string()))
        .add_scope(Scope::new(SCOPE_IMAP.to_string()))
        .add_scope(Scope::new(SCOPE_SMTP.to_string()))
        .set_pkce_challenge(pkce_challenge);

    if let Some(hint) = login_hint {
        if !hint.trim().is_empty() {
            auth_req = auth_req.add_extra_param("login_hint", hint.trim());
        }
    }

    let (auth_url, csrf_state) = auth_req.url();
    open_browser(auth_url.as_str())?;

    let auth_code =
        wait_for_oauth_callback(listener, csrf_state.secret().as_str(), Duration::from_secs(180))
            .await?;

    let token_res = client
        .exchange_code(AuthorizationCode::new(auth_code))
        .set_pkce_verifier(pkce_verifier)
        .request_async(async_http_client)
        .await
        .map_err(|e| {
            PautaError::Auth(format!(
                "Falha ao trocar código por token Microsoft (verifique o Client ID no Entra): {e}"
            ))
        })?;

    let expires_in = token_res
        .expires_in()
        .map(|d| d.as_secs() as i64)
        .unwrap_or(3600);

    Ok(OAuthTokens {
        access_token: token_res.access_token().secret().to_string(),
        refresh_token: token_res.refresh_token().map(|t| t.secret().to_string()),
        expires_at_unix: Utc::now().timestamp() + expires_in,
    })
}

/// Renova o access_token Microsoft a partir do refresh_token armazenado.
/// Devolve o novo par (access_token + eventual novo refresh_token rotacionado).
pub async fn refresh_microsoft_access_token(
    client_id: &str,
    refresh_token: &str,
) -> PautaResult<OAuthTokens> {
    let client = build_microsoft_client(client_id, None)?;
    let token_res = client
        .exchange_refresh_token(&RefreshToken::new(refresh_token.to_string()))
        .add_scope(Scope::new(SCOPE_OFFLINE.to_string()))
        .add_scope(Scope::new(SCOPE_IMAP.to_string()))
        .add_scope(Scope::new(SCOPE_SMTP.to_string()))
        .request_async(async_http_client)
        .await
        .map_err(|e| {
            PautaError::Auth(format!("Token Microsoft expirado ou revogado: {e}"))
        })?;

    let expires_in = token_res
        .expires_in()
        .map(|d| d.as_secs() as i64)
        .unwrap_or(3600);

    Ok(OAuthTokens {
        access_token: token_res.access_token().secret().to_string(),
        refresh_token: token_res.refresh_token().map(|t| t.secret().to_string()),
        expires_at_unix: Utc::now().timestamp() + expires_in,
    })
}

/// Obtém um access_token válido para a conta Microsoft:
/// 1) usa cache em memória se ainda válido;
/// 2) serializa renovação por conta com `tokio::sync::Mutex`;
/// 3) renova a partir do `refresh_token` (DPAPI no Windows) e persiste se a Microsoft rotacionar.
pub async fn get_or_refresh_microsoft_access_token(
    account_id: &str,
    client_id: &str,
    token_cache: &crate::secrets::TokenCache,
) -> PautaResult<String> {
    if let Some(cached) = token_cache.get_valid(account_id) {
        return Ok(cached);
    }

    let lock = token_cache.account_lock(account_id);
    let _guard = lock.lock().await;

    // Double-check dentro do lock para evitar duas renovações simultâneas da mesma conta.
    if let Some(cached) = token_cache.get_valid(account_id) {
        return Ok(cached);
    }

    let stored_refresh = crate::secrets::get_refresh_token(account_id)?;
    let fresh = refresh_microsoft_access_token(client_id, &stored_refresh).await?;

    if let Some(ref rotated_rt) = fresh.refresh_token {
        if !rotated_rt.trim().is_empty() && rotated_rt != &stored_refresh {
            crate::secrets::save_refresh_token(account_id, rotated_rt)?;
        }
    }

    token_cache.put(account_id, fresh.access_token.clone(), fresh.expires_at_unix);
    Ok(fresh.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn loopback_ignores_empty_preconnect_and_favicon_before_code() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            wait_for_oauth_callback(listener, "st-ok", Duration::from_secs(10)).await
        });

        // 1. Conexão vazia (preconnect do navegador)
        {
            let _empty = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        }

        // 2. Pedido /favicon.ico -> deve receber 404 e não abortar o servidor
        {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .await
                .unwrap();
            let mut resp = vec![0u8; 256];
            let n = s.read(&mut resp).await.unwrap();
            assert!(String::from_utf8_lossy(&resp[..n]).starts_with("HTTP/1.1 404"));
        }

        // 3. Callback real com code + state
        {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(b"GET /?code=auth-xyz&state=st-ok HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .await
                .unwrap();
            let mut resp = vec![0u8; 512];
            let n = s.read(&mut resp).await.unwrap();
            assert!(String::from_utf8_lossy(&resp[..n]).starts_with("HTTP/1.1 200"));
        }

        let code = server.await.unwrap().unwrap();
        assert_eq!(code, "auth-xyz");
    }
}
