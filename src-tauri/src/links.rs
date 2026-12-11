use url::Url;

use crate::error::{PautaError, PautaResult};

/// Valida link externo clicado no corpo de e-mail HTML.
/// Permite apenas `http`, `https` e `mailto`.
pub fn validate_external_url(raw: &str) -> PautaResult<String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|_| PautaError::Config("Endereço de link inválido.".into()))?;

    match parsed.scheme() {
        "http" | "https" | "mailto" => Ok(parsed.to_string()),
        scheme => Err(PautaError::Config(format!(
            "Por segurança, links do tipo \"{scheme}:\" não são abertos pelo Pauta."
        ))),
    }
}

/// Segunda barreira na janela principal (`on_navigation`): permite apenas a origem local do app.
pub fn is_allowed_app_origin(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => true,
        "http" | "https" => {
            let host = url.host_str().unwrap_or("");
            if host == "tauri.localhost" {
                return true;
            }
            if cfg!(debug_assertions)
                && (host == "localhost" || host == "127.0.0.1")
                && url.port() == Some(1420)
            {
                return true;
            }
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_http_https_and_mailto_links() {
        assert!(validate_external_url("https://www.gov.br/receitafederal").is_ok());
        assert!(validate_external_url("http://exemplo.com.br/guia").is_ok());
        assert!(validate_external_url("mailto:diretor@escritorio.com.br").is_ok());

        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_external_url("ms-msdt:/id").is_err());
        assert!(validate_external_url("data:text/html,<script>1</script>").is_err());
    }

    #[test]
    fn blocks_external_origins_in_window_navigation_guard() {
        assert!(is_allowed_app_origin(&Url::parse("https://tauri.localhost/index.html").unwrap()));
        assert!(is_allowed_app_origin(&Url::parse("http://tauri.localhost/").unwrap()));
        assert!(is_allowed_app_origin(&Url::parse("tauri://localhost/").unwrap()));

        assert!(!is_allowed_app_origin(&Url::parse("https://evil.exemplo.com/").unwrap()));
        assert!(!is_allowed_app_origin(&Url::parse("http://google.com/").unwrap()));
        assert!(!is_allowed_app_origin(&Url::parse("file:///C:/temp/x.html").unwrap()));
    }
}
