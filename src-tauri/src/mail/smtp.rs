use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use uuid::Uuid;

use crate::error::{PautaError, PautaResult};
use crate::mail::{Account, Provider, TlsMode};

pub enum SmtpAuth {
    Password(String),
    XOAuth2 { access_token: String },
}

#[derive(Debug, Clone)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub mime_type: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct OutgoingEmail {
    pub from_name: String,
    pub from_email: String,
    pub to_addrs: Vec<String>,
    pub subject: String,
    pub body_text: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub attachments: Vec<OutgoingAttachment>,
}

#[derive(Debug, Clone)]
pub struct BuiltEmail {
    pub message_id: String,
    pub raw_rfc822: Vec<u8>,
    pub message: Message,
}

fn friendly_smtp_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("535")
        || lower.contains("authentication")
        || lower.contains("invalid credentials")
        || lower.contains("username and password not accepted")
    {
        return "Autenticação SMTP recusada pelo servidor (verifique a senha/token da conta).".into();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "Tempo esgotado ao conectar no servidor SMTP.".into();
    }
    if lower.contains("connection refused")
        || lower.contains("no such host")
        || lower.contains("failed to lookup")
    {
        return "Não foi possível conectar ao servidor SMTP (verifique conexão e endereço).".into();
    }
    if lower.contains("550") || lower.contains("553") || lower.contains("recipient") {
        return "O servidor rejeitou o endereço do destinatário.".into();
    }
    format!("Falha ao enviar pelo SMTP: {err}")
}

/// Constrói a mensagem RFC 5322 completa (Message-ID único, In-Reply-To, References e anexos).
pub fn build_rfc822_message(outgoing: &OutgoingEmail) -> PautaResult<BuiltEmail> {
    if outgoing.body_text.trim().is_empty() {
        return Err(PautaError::Config(
            "O corpo do e-mail está vazio. Escreva sua mensagem antes de clicar em Enviar.".into(),
        ));
    }
    if outgoing.to_addrs.is_empty() {
        return Err(PautaError::Config("Informe ao menos um destinatário em Para.".into()));
    }

    let domain = outgoing
        .from_email
        .split('@')
        .nth(1)
        .filter(|d| !d.is_empty())
        .unwrap_or("pauta.local");
    let message_id = format!("<pauta-{}@{domain}>", Uuid::new_v4());

    let from_mbox: Mailbox = if outgoing.from_name.trim().is_empty()
        || outgoing.from_name.eq_ignore_ascii_case(&outgoing.from_email)
    {
        outgoing
            .from_email
            .parse()
            .map_err(|_| PautaError::Config("Endereço do remetente inválido.".into()))?
    } else {
        Mailbox::new(
            Some(outgoing.from_name.clone()),
            outgoing
                .from_email
                .parse()
                .map_err(|_| PautaError::Config("Endereço do remetente inválido.".into()))?,
        )
    };

    let mut builder = Message::builder()
        .from(from_mbox)
        .message_id(Some(message_id.clone()))
        .subject(outgoing.subject.clone());

    for raw_to in &outgoing.to_addrs {
        let to_mbox: Mailbox = raw_to
            .trim()
            .parse()
            .map_err(|_| PautaError::Config(format!("Destinatário inválido: {raw_to}")))?;
        builder = builder.to(to_mbox);
    }

    if let Some(ref irt) = outgoing.in_reply_to {
        if !irt.trim().is_empty() {
            builder = builder.in_reply_to(irt.trim().to_string());
        }
    }
    if let Some(ref refs) = outgoing.references {
        if !refs.trim().is_empty() {
            builder = builder.references(refs.trim().to_string());
        }
    }

    let message = if outgoing.attachments.is_empty() {
        builder
            .header(ContentType::TEXT_PLAIN)
            .body(outgoing.body_text.clone())
            .map_err(|e| PautaError::Internal(format!("Falha ao montar e-mail: {e}")))?
    } else {
        let mut mp = MultiPart::mixed().singlepart(
            SinglePart::builder()
                .header(ContentType::TEXT_PLAIN)
                .body(outgoing.body_text.clone()),
        );
        for att in &outgoing.attachments {
            let ct = ContentType::parse(&att.mime_type)
                .unwrap_or_else(|_| ContentType::parse("application/octet-stream").unwrap());
            mp = mp.singlepart(Attachment::new(att.filename.clone()).body(att.content.clone(), ct));
        }
        builder
            .multipart(mp)
            .map_err(|e| PautaError::Internal(format!("Falha ao montar e-mail com anexos: {e}")))?
    };

    let raw_rfc822 = message.formatted();
    Ok(BuiltEmail {
        message_id,
        raw_rfc822,
        message,
    })
}

/// Resolve host, porta e TLS de SMTP da conta de origem.
pub fn resolve_smtp_endpoint(account: &Account) -> PautaResult<(String, u16, TlsMode)> {
    match account.provider {
        Provider::Hotmail => Ok(("smtp-mail.outlook.com".into(), 587, TlsMode::StartTls)),
        Provider::Gmail => Ok(("smtp.gmail.com".into(), 587, TlsMode::StartTls)),
        Provider::Imap => {
            let host = account
                .smtp_host
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    PautaError::Config(
                        "Servidor SMTP não configurado para esta conta IMAP.".into(),
                    )
                })?
                .to_string();
            let port = account.smtp_port.unwrap_or(587);
            let tls = account.smtp_tls.unwrap_or(TlsMode::StartTls);
            Ok((host, port, tls))
        }
    }
}

/// Envia o e-mail pelo SMTP da conta de origem.
/// Retorna `BuiltEmail` (com `message_id` e `raw_rfc822`) apenas quando o SMTP confirmar o envio.
pub async fn send_via_smtp(
    account: &Account,
    auth: SmtpAuth,
    outgoing: &OutgoingEmail,
) -> PautaResult<BuiltEmail> {
    let built = build_rfc822_message(outgoing)?;
    let (host, port, tls) = resolve_smtp_endpoint(account)?;

    let mut transport_builder = match tls {
        TlsMode::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host)
            .map_err(|e| PautaError::Imap(friendly_smtp_error(&e.to_string())))?
            .port(port),
        TlsMode::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&host)
            .map_err(|e| PautaError::Imap(friendly_smtp_error(&e.to_string())))?
            .port(port),
        TlsMode::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host).port(port),
    };

    transport_builder = transport_builder.timeout(Some(Duration::from_secs(20)));

    transport_builder = match auth {
        SmtpAuth::Password(pass) => {
            transport_builder.credentials(Credentials::new(account.email.clone(), pass))
        }
        SmtpAuth::XOAuth2 { access_token } => transport_builder
            .credentials(Credentials::new(account.email.clone(), access_token))
            .authentication(vec![Mechanism::Xoauth2]),
    };

    let mailer = transport_builder.build();
    mailer
        .send(built.message.clone())
        .await
        .map_err(|e| PautaError::Imap(friendly_smtp_error(&e.to_string())))?;

    Ok(built)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_reply_with_headers_and_rejects_empty_body() {
        let empty = OutgoingEmail {
            from_name: "Diretor".into(),
            from_email: "diretor@pauta.local".into(),
            to_addrs: vec!["cliente@exemplo.com.br".into()],
            subject: "Re: Teste".into(),
            body_text: "   \n ".into(),
            in_reply_to: Some("<orig@exemplo.com.br>".into()),
            references: Some("<orig@exemplo.com.br>".into()),
            attachments: vec![],
        };
        assert!(build_rfc822_message(&empty).is_err());

        let valid = OutgoingEmail {
            body_text: "Recebido, obrigado.".into(),
            ..empty
        };
        let built = build_rfc822_message(&valid).unwrap();
        let raw = String::from_utf8_lossy(&built.raw_rfc822);
        assert!(raw.contains("In-Reply-To: <orig@exemplo.com.br>"));
        assert!(raw.contains("References: <orig@exemplo.com.br>"));
        assert!(raw.contains("Subject: Re: Teste"));
        assert!(raw.contains("Recebido, obrigado."));
    }

    #[test]
    fn builds_forward_with_attachment() {
        let outgoing = OutgoingEmail {
            from_name: "Diretor".into(),
            from_email: "diretor@pauta.local".into(),
            to_addrs: vec!["socio@escritorio.com.br".into()],
            subject: "Fwd: Minuta".into(),
            body_text: "Segue para sua revisão.".into(),
            in_reply_to: None,
            references: None,
            attachments: vec![OutgoingAttachment {
                filename: "minuta.pdf".into(),
                mime_type: "application/pdf".into(),
                content: b"%PDF-1.4-FAKE".to_vec(),
            }],
        };
        let built = build_rfc822_message(&outgoing).unwrap();
        let raw = String::from_utf8_lossy(&built.raw_rfc822);
        assert!(raw.contains("minuta.pdf"));
        assert!(raw.contains("multipart/mixed"));
    }

    #[test]
    fn rejects_invalid_or_missing_recipient_before_send() {
        let no_to = OutgoingEmail {
            from_name: "Diretor".into(),
            from_email: "diretor@pauta.local".into(),
            to_addrs: vec![],
            subject: "Assunto".into(),
            body_text: "Corpo válido".into(),
            in_reply_to: None,
            references: None,
            attachments: vec![],
        };
        assert!(build_rfc822_message(&no_to).is_err());

        let bad_to = OutgoingEmail {
            to_addrs: vec!["destinatario-invalido".into()],
            ..no_to
        };
        assert!(build_rfc822_message(&bad_to).is_err());
    }

    #[test]
    fn sync_module_never_imports_or_invokes_smtp_send() {
        let sync_src = include_str!("sync.rs");
        assert!(!sync_src.contains("send_via_smtp"));
        assert!(!sync_src.contains("mail::smtp"));
    }
}
