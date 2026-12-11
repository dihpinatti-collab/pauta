/// Montagem de cabeçalhos RFC 5322 para respostas (usada na v1, testada desde a v0).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyHeaders {
    pub subject: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
}

fn normalize_msg_id(id: &str) -> Option<String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('<') && trimmed.ends_with('>') {
        Some(trimmed.to_string())
    } else {
        Some(format!("<{trimmed}>"))
    }
}

/// Garante prefixo único "Re: " sem duplicar "Re: Re:" ou "RES: ".
pub fn build_reply_subject(original_subject: &str) -> String {
    let trimmed = original_subject.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("re:") {
        let rest = trimmed[3..].trim();
        return format!("Re: {rest}");
    }
    if lower.starts_with("res:") {
        let rest = trimmed[4..].trim();
        return format!("Re: {rest}");
    }
    if trimmed.is_empty() {
        "Re:".to_string()
    } else {
        format!("Re: {trimmed}")
    }
}

/// Monta Subject, In-Reply-To e References preservando a cadeia de conversa.
pub fn build_reply_headers(
    original_subject: &str,
    original_message_id: Option<&str>,
    original_references: Option<&str>,
) -> ReplyHeaders {
    let subject = build_reply_subject(original_subject);
    let in_reply_to = original_message_id.and_then(normalize_msg_id);

    let mut refs: Vec<String> = Vec::new();
    if let Some(existing) = original_references {
        for token in existing.split_whitespace() {
            if let Some(norm) = normalize_msg_id(token) {
                if !refs.contains(&norm) {
                    refs.push(norm);
                }
            }
        }
    }
    if let Some(ref mid) = in_reply_to {
        if !refs.contains(mid) {
            refs.push(mid.clone());
        }
    }

    let references = if refs.is_empty() {
        None
    } else {
        Some(refs.join(" "))
    };

    ReplyHeaders {
        subject,
        in_reply_to,
        references,
    }
}

/// Cita a mensagem original abaixo do texto da resposta.
pub fn format_reply_body(reply_text: &str, original_date: &str, original_from: &str, original_body: &str) -> String {
    let quoted = original_body
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "{}\n\nEm {}, {} escreveu:\n{}",
        reply_text.trim_end(),
        original_date,
        original_from,
        quoted
    )
}

/// Garante prefixo único "Fwd: " sem duplicar "Fwd: Fwd:" ou "ENC: ".
pub fn build_forward_subject(original_subject: &str) -> String {
    let trimmed = original_subject.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("fwd:") || lower.starts_with("enc:") {
        let rest = trimmed[4..].trim();
        return format!("Fwd: {rest}");
    }
    if trimmed.is_empty() {
        "Fwd:".to_string()
    } else {
        format!("Fwd: {trimmed}")
    }
}

/// Formata corpo de encaminhamento preservando a mensagem original abaixo da nota.
pub fn format_forward_body(
    note_text: &str,
    original_from: &str,
    original_date: &str,
    original_subject: &str,
    original_to: &str,
    original_body: &str,
) -> String {
    format!(
        "{}\n\n---------- Mensagem encaminhada ----------\nDe: {}\nData: {}\nAssunto: {}\nPara: {}\n\n{}",
        note_text.trim_end(),
        original_from,
        original_date,
        original_subject,
        original_to,
        original_body
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_reply_headers_with_references_chain() {
        let h = build_reply_headers(
            "PER/DCOMP 1042 - Pendência",
            Some("<msg-2@cliente.com.br>"),
            Some("<msg-1@escritorio.com.br>"),
        );
        assert_eq!(h.subject, "Re: PER/DCOMP 1042 - Pendência");
        assert_eq!(h.in_reply_to.as_deref(), Some("<msg-2@cliente.com.br>"));
        assert_eq!(
            h.references.as_deref(),
            Some("<msg-1@escritorio.com.br> <msg-2@cliente.com.br>")
        );
    }

    #[test]
    fn avoids_duplicate_re_prefix_and_duplicate_reference_ids() {
        let h = build_reply_headers(
            "Re: Malha fiscal",
            Some("msg-2@exemplo.com"),
            Some("<msg-1@exemplo.com> <msg-2@exemplo.com>"),
        );
        assert_eq!(h.subject, "Re: Malha fiscal");
        assert_eq!(h.in_reply_to.as_deref(), Some("<msg-2@exemplo.com>"));
        assert_eq!(
            h.references.as_deref(),
            Some("<msg-1@exemplo.com> <msg-2@exemplo.com>")
        );
    }

    #[test]
    fn normalizes_portuguese_res_prefix() {
        assert_eq!(build_reply_subject("RES: Contrato social"), "Re: Contrato social");
    }

    #[test]
    fn quotes_original_message_below_reply_text() {
        let body = format_reply_body(
            "Recebido, vamos protocolar hoje.",
            "11/12/2026 10:15",
            "Maria <maria@cliente.com.br>",
            "Segue em anexo o comprovante.\nAguardo retorno.",
        );
        assert!(body.starts_with("Recebido, vamos protocolar hoje."));
        assert!(body.contains("Em 11/12/2026 10:15, Maria <maria@cliente.com.br> escreveu:"));
        assert!(body.contains("> Segue em anexo o comprovante.\n> Aguardo retorno."));
    }
}
