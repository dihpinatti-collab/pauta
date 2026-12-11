use chrono::{DateTime, TimeZone, Utc};
use mail_parser::{Address, HeaderValue, MessageParser, MimeHeaders};

use crate::mail::sanitize::sanitize_email_html;

#[derive(Debug, Clone)]
pub struct ParsedAttachment {
    pub filename: String,
    pub mime_type: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ParsedMessage {
    pub message_id_header: Option<String>,
    pub in_reply_to: Option<String>,
    pub references_header: Option<String>,
    pub from_name: String,
    pub from_email: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub subject: String,
    pub preview: String,
    pub date_iso: String,
    pub date_ts: i64,
    pub body_text: Option<String>,
    pub body_html_blocked: Option<String>,
    pub body_html_images: Option<String>,
    pub has_remote_images: bool,
    pub attachments: Vec<ParsedAttachment>,
}

fn format_address_list(addr: Option<&Address<'_>>) -> String {
    let Some(addr) = addr else {
        return String::new();
    };
    addr.iter()
        .filter_map(|a| {
            let email = a.address()?;
            match a.name() {
                Some(name) if !name.trim().is_empty() => Some(format!("{} <{}>", name.trim(), email)),
                _ => Some(email.to_string()),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn extract_first_sender(addr: Option<&Address<'_>>) -> (String, String) {
    if let Some(addr) = addr {
        if let Some(first) = addr.first() {
            let email = first.address().unwrap_or("").trim().to_string();
            let name = first
                .name()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| email.clone());
            return (name, email);
        }
    }
    ("(Remetente desconhecido)".to_string(), String::new())
}

fn header_value_to_ids(val: &HeaderValue<'_>) -> Option<String> {
    let wrap = |s: &str| {
        if s.starts_with('<') && s.ends_with('>') {
            s.to_string()
        } else {
            format!("<{s}>")
        }
    };
    match val {
        HeaderValue::Text(s) => {
            let joined = s
                .split_whitespace()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(wrap)
                .collect::<Vec<_>>()
                .join(" ");
            if joined.is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        HeaderValue::TextList(list) => {
            let joined = list
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(wrap)
                .collect::<Vec<_>>()
                .join(" ");
            if joined.is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        _ => None,
    }
}

/// Remove tags HTML apenas para derivar texto puro na extração de prévia quando só há HTML.
fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(2048));
    let mut in_tag = false;
    let mut prev_space = false;

    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                if !prev_space {
                    out.push('\n');
                    prev_space = true;
                }
            }
            '>' => {
                in_tag = false;
            }
            c if !in_tag => {
                out.push(c);
                prev_space = c.is_whitespace();
            }
            _ => {}
        }
    }

    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// Verifica se uma linha curta é apenas saudação inicial (ex.: "Olá Dr. Carlos,", "Bom dia!").
fn is_greeting_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    // Linhas muito longas provavelmente já trazem conteúdo real junto.
    if trimmed.chars().count() > 65 {
        return false;
    }

    let lower = trimmed
        .to_lowercase()
        .replace('á', "a")
        .replace('à', "a")
        .replace('â', "a")
        .replace('ã', "a")
        .replace('é', "e")
        .replace('ê', "e")
        .replace('í', "i")
        .replace('ó', "o")
        .replace('ô', "o")
        .replace('õ', "o")
        .replace('ú', "u");

    const GREETING_PREFIXES: &[&str] = &[
        "ola",
        "oi",
        "bom dia",
        "boa tarde",
        "boa noite",
        "prezado",
        "prezada",
        "prezados",
        "prezadas",
        "caro",
        "cara",
        "caros",
        "caras",
        "estimado",
        "estimada",
        "estimados",
        "saudacoes",
        "cumprimentos",
        "senhor",
        "senhora",
        "sr.",
        "sra.",
        "dr.",
        "dra.",
        "ilmo",
        "exmo",
        "a/c",
        "hi",
        "hello",
        "dear",
        "good morning",
        "good afternoon",
        "good evening",
        "greetings",
    ];

    let matches_prefix = GREETING_PREFIXES.iter().any(|prefix| {
        if let Some(rest) = lower.strip_prefix(prefix) {
            rest.is_empty()
                || rest.starts_with(' ')
                || rest.starts_with(',')
                || rest.starts_with('!')
                || rest.starts_with(':')
                || rest.starts_with('.')
        } else {
            false
        }
    });

    if !matches_prefix {
        return false;
    }

    // Se a linha contém um ponto final seguido de texto, já tem frase de conteúdo.
    let ends_like_salutation = trimmed.ends_with(',')
        || trimmed.ends_with('!')
        || trimmed.ends_with(':')
        || trimmed.split_whitespace().count() <= 5;

    ends_like_salutation
}

/// Extrai a prévia real das primeiras palavras do corpo, descartando saudações iniciais
/// e linhas citadas (`>`), sem jamais gerar ou resumir texto.
pub fn extract_preview(body_text: &str) -> String {
    let mut collected_lines: Vec<&str> = Vec::new();
    let mut skipped_greetings = false;

    for raw_line in body_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Ignora citações e separadores de assinatura ao iniciar.
        if line.starts_with('>') || line == "--" || line == "---" {
            continue;
        }

        if !skipped_greetings && is_greeting_line(line) {
            continue;
        }

        skipped_greetings = true;
        collected_lines.push(line);

        let approx_len: usize = collected_lines.iter().map(|l| l.len() + 1).sum();
        if approx_len >= 180 {
            break;
        }
    }

    // Fallback: se o e-mail inteiro era só uma linha de saudação, exibe o texto real dela.
    let joined = if collected_lines.is_empty() {
        body_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('>'))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        collected_lines.join(" ")
    };

    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    let max_chars = 140;
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let mut cut: String = collapsed.chars().take(max_chars).collect();
        if let Some(last_space) = cut.rfind(' ') {
            if last_space > 80 {
                cut.truncate(last_space);
            }
        }
        format!("{cut}…")
    }
}

pub fn parse_raw_email(raw: &[u8]) -> ParsedMessage {
    let parser = MessageParser::default();
    let Some(msg) = parser.parse(raw) else {
        let now = Utc::now();
        return ParsedMessage {
            message_id_header: None,
            in_reply_to: None,
            references_header: None,
            from_name: "(Mensagem ilegível)".into(),
            from_email: String::new(),
            to_addrs: String::new(),
            cc_addrs: String::new(),
            subject: "(Sem assunto)".into(),
            preview: String::new(),
            date_iso: now.to_rfc3339(),
            date_ts: now.timestamp(),
            body_text: Some(String::from_utf8_lossy(raw).to_string()),
            body_html_blocked: None,
            body_html_images: None,
            has_remote_images: false,
            attachments: Vec::new(),
        };
    };

    let message_id_header = msg
        .message_id()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('<') && s.ends_with('>') {
                s.to_string()
            } else {
                format!("<{s}>")
            }
        });

    let in_reply_to = header_value_to_ids(msg.in_reply_to());
    let references_header = header_value_to_ids(msg.references());

    let (from_name, from_email) = extract_first_sender(msg.from());
    let to_addrs = format_address_list(msg.to());
    let cc_addrs = format_address_list(msg.cc());
    let subject = msg
        .subject()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(Sem assunto)".to_string());

    let (date_iso, date_ts) = if let Some(dt) = msg.date() {
        let ts = dt.to_timestamp();
        let parsed: DateTime<Utc> = Utc
            .timestamp_opt(ts, 0)
            .single()
            .unwrap_or_else(Utc::now);
        (parsed.to_rfc3339(), ts)
    } else {
        let now = Utc::now();
        (now.to_rfc3339(), now.timestamp())
    };

    // Preferência estrita por text/plain real (mail-parser::body_text converte HTML automaticamente
    // se não houver text/plain; por isso inspecionamos o Content-Type real de cada parte).
    let plain_body = msg
        .text_bodies()
        .find(|part| {
            match part.content_type() {
                Some(ct) => {
                    ct.c_type.eq_ignore_ascii_case("text")
                        && ct
                            .c_subtype
                            .as_deref()
                            .map(|s| s.eq_ignore_ascii_case("plain"))
                            .unwrap_or(true)
                }
                // Sem header Content-Type explícito = RFC 5322 assume text/plain.
                None => true,
            }
        })
        .and_then(|part| part.text_contents())
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty());

    let (body_text, body_html_blocked, body_html_images, has_remote_images, preview) =
        if let Some(plain) = plain_body {
            let preview = extract_preview(&plain);
            (Some(plain), None, None, false, preview)
        } else if let Some(raw_html) = msg.body_html(0) {
            let sanitized = sanitize_email_html(&raw_html);
            let stripped = strip_html_tags(&sanitized.html_blocked);
            let preview = extract_preview(&stripped);
            (
                None,
                Some(sanitized.html_blocked),
                Some(sanitized.html_with_images),
                sanitized.has_remote_images,
                preview,
            )
        } else {
            (Some(String::new()), None, None, false, String::new())
        };

    let mut attachments = Vec::new();
    for (idx, part) in msg.attachments().enumerate() {
        let filename = part
            .attachment_name()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("anexo-{}", idx + 1));

        let mime_type = part
            .content_type()
            .map(|ct| match &ct.c_subtype {
                Some(sub) => format!("{}/{}", ct.c_type, sub),
                None => ct.c_type.to_string(),
            })
            .unwrap_or_else(|| "application/octet-stream".to_string());

        let content = part.contents().to_vec();
        attachments.push(ParsedAttachment {
            filename,
            mime_type,
            content,
        });
    }

    ParsedMessage {
        message_id_header,
        in_reply_to,
        references_header,
        from_name,
        from_email,
        to_addrs,
        cc_addrs,
        subject,
        preview,
        date_iso,
        date_ts,
        body_text,
        body_html_blocked,
        body_html_images,
        has_remote_images,
        attachments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_portuguese_greetings_in_preview() {
        let body = "Bom dia, Dr. Carlos!\n\nSegue o parecer atualizado sobre o crédito de PIS/COFINS da filial de Campinas.";
        let preview = extract_preview(body);
        assert!(preview.starts_with("Segue o parecer atualizado"));
        assert!(!preview.contains("Bom dia"));
    }

    #[test]
    fn skips_multiple_greeting_lines() {
        let body = "Prezado Diretor,\n\nBoa tarde!\n\nA Receita Federal publicou hoje o despacho decisório do PER/DCOMP 8841.";
        let preview = extract_preview(body);
        assert!(preview.starts_with("A Receita Federal publicou hoje"));
    }

    #[test]
    fn skips_english_greetings_and_quotes() {
        let body = "> quoted line\nDear Partner,\n\nPlease find attached the quarterly tax reconciliation.";
        let preview = extract_preview(body);
        assert!(preview.starts_with("Please find attached"));
    }

    #[test]
    fn preserves_real_first_line_when_not_a_greeting() {
        let body = "Protocolamos a impugnação administrativa hoje às 14h no e-CAC.";
        let preview = extract_preview(body);
        assert_eq!(preview, body);
    }

    #[test]
    fn prefers_text_plain_over_html_when_both_exist() {
        let raw = concat!(
            "From: Fazenda <fisco@exemplo.gov.br>\r\n",
            "To: diretor@escritorio.com.br\r\n",
            "Subject: Intimacao 104\r\n",
            "Message-ID: <m104@exemplo.gov.br>\r\n",
            "Date: Fri, 11 Dec 2026 10:00:00 -0300\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/alternative; boundary=\"b1\"\r\n\r\n",
            "--b1\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "Olá,\r\n\r\nTexto puro oficial da intimação.\r\n",
            "--b1\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>HTML com <img src=\"https://x.com/p.png\"></p>\r\n",
            "--b1--\r\n"
        );

        let parsed = parse_raw_email(raw.as_bytes());
        assert!(parsed.body_text.is_some());
        assert!(parsed.body_html_blocked.is_none());
        assert!(!parsed.has_remote_images);
        assert_eq!(parsed.preview, "Texto puro oficial da intimação.");
    }

    #[test]
    fn uses_sanitized_html_when_only_html_exists() {
        let raw = concat!(
            "From: Banco <aviso@banco.com.br>\r\n",
            "To: diretor@escritorio.com.br\r\n",
            "Subject: Extrato\r\n",
            "Message-ID: <m105@banco.com.br>\r\n",
            "Date: Fri, 11 Dec 2026 11:00:00 -0300\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>Prezado,</p><p>Seu extrato de novembro está disponível.</p><script>bad()</script><img src=\"https://banco.com/logo.png\">\r\n"
        );

        let parsed = parse_raw_email(raw.as_bytes());
        assert!(parsed.body_text.is_none());
        assert!(parsed.has_remote_images);
        let blocked = parsed.body_html_blocked.unwrap();
        assert!(!blocked.contains("<script"));
        assert!(!blocked.contains("https://banco.com/logo.png"));
        assert!(parsed.preview.contains("Seu extrato de novembro"));
    }
}
