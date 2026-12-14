//! Mascaramento de segredos para o log em arquivo. Independe da feature `desktop`.

use std::sync::OnceLock;

use regex::Regex;

struct Rules {
    sk: Regex,
    bearer: Regex,
    token: Regex,
    url_pass: Regex,
}

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| Rules {
        sk: Regex::new(r"sk-[A-Za-z0-9_\-]{8,}").unwrap(),
        bearer: Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=\-]+").unwrap(),
        token: Regex::new(r#"(?i)((?:access|refresh)_token"?\s*[:=]\s*"?)[^"&\s,}]+"#).unwrap(),
        url_pass: Regex::new(r"(://[^/\s:@]+:)[^@\s/]+@").unwrap(),
    })
}

/// Mascara chaves OpenAI, tokens Bearer, access/refresh_token e senhas em URLs.
pub fn redact_secrets(s: &str) -> String {
    let r = rules();
    let out = r.bearer.replace_all(s, "Bearer ***");
    let out = r.sk.replace_all(&out, "sk-***");
    let out = r.token.replace_all(&out, "${1}***");
    let out = r.url_pass.replace_all(&out, "${1}***@");
    out.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascara_chave_openai() {
        let o = redact_secrets("key=sk-abcdefghij1234567890 fim");
        assert_eq!(o, "key=sk-*** fim");
    }

    #[test]
    fn mascara_chave_openai_proj() {
        let o = redact_secrets("sk-proj-AbC_dEf-1234567890xyz");
        assert_eq!(o, "sk-***");
        assert!(!o.contains("AbC"));
    }

    #[test]
    fn mascara_bearer() {
        let o = redact_secrets("Authorization: Bearer eyJhbGci.abc-DEF_1.xyz");
        assert_eq!(o, "Authorization: Bearer ***");
    }

    #[test]
    fn mascara_tokens_json() {
        let o = redact_secrets(r#"{"access_token":"abc123","refresh_token": "def456","x":1}"#);
        assert_eq!(o, r#"{"access_token":"***","refresh_token": "***","x":1}"#);
    }

    #[test]
    fn mascara_tokens_query() {
        let o = redact_secrets("https://x/cb?access_token=abc123&refresh_token=def&a=b");
        assert_eq!(o, "https://x/cb?access_token=***&refresh_token=***&a=b");
    }

    #[test]
    fn mascara_senha_em_url() {
        let o = redact_secrets("imaps://user:s3nh4@mail.exemplo.com/INBOX");
        assert_eq!(o, "imaps://user:***@mail.exemplo.com/INBOX");
    }

    #[test]
    fn preserva_texto_comum() {
        let s = "Sincronização concluída: 12 mensagens, task-1 ok, http://host:8080/x";
        assert_eq!(redact_secrets(s), s);
    }
}
