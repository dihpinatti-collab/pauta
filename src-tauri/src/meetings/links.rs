//! Ligação entre reuniões e e-mails do mesmo cliente (etapa 9) e geração de
//! rascunho de e-mail a partir de uma pergunta do cliente ("Pergunta para e-mail").
//!
//! Regras:
//! - Domínios corporativos ligam todos os participantes/e-mails da mesma empresa.
//! - Domínios públicos (gmail, outlook, hotmail, yahoo, icloud, uol, bol, terra etc.)
//!   exigem correspondência exata do endereço completo e nunca ligam o domínio inteiro.
//! - "Pergunta para e-mail" só monta o rascunho para o compositor existente; NUNCA envia.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::mail::MessageSummary;
use crate::meetings::{MeetingSummary, QuestionState};

/// Domínios de provedores públicos que não identificam uma empresa isolada.
pub const PUBLIC_EMAIL_PROVIDERS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "outlook.com.br",
    "hotmail.com",
    "hotmail.com.br",
    "live.com",
    "msn.com",
    "yahoo.com",
    "yahoo.com.br",
    "icloud.com",
    "me.com",
    "uol.com.br",
    "bol.com.br",
    "terra.com.br",
    "ig.com.br",
    "globo.com",
    "proton.me",
    "protonmail.com",
];

/// Retorna `true` se o domínio pertencer a um provedor de e-mail público.
pub fn is_public_email_domain(domain: &str) -> bool {
    let clean = domain.trim().trim_start_matches('@').to_ascii_lowercase();
    PUBLIC_EMAIL_PROVIDERS.contains(&clean.as_str())
}

/// Normaliza um endereço de e-mail ou domínio corporativo para a chave de cliente (`client_key`):
/// - Para e-mail com domínio corporativo: retorna apenas o domínio (ex.: `alfa.com.br`);
/// - Para e-mail em provedor público: retorna o e-mail completo (ex.: `joao@gmail.com`);
/// - Para domínio nu corporativo: retorna o domínio em minúsculas;
/// - Para domínio nu público (ex.: `"gmail.com"`): retorna `None` (não identifica cliente).
pub fn normalize_client_key(email_or_domain: &str) -> Option<String> {
    let clean = email_or_domain.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return None;
    }
    if let Some((local, domain)) = clean.split_once('@') {
        let local = local.trim();
        let domain = domain.trim();
        if local.is_empty() || domain.is_empty() || !domain.contains('.') {
            return None;
        }
        if is_public_email_domain(domain) {
            return Some(format!("{local}@{domain}"));
        }
        return Some(domain.to_string());
    }

    // Domínio informado diretamente sem '@'.
    let domain = clean.trim_start_matches('@');
    if !domain.contains('.') || domain.contains(char::is_whitespace) || is_public_email_domain(domain) {
        return None;
    }
    Some(domain.to_string())
}

/// Candidato de cliente extraído dos e-mails locais para escolha manual quando
/// uma reunião não tem participantes com endereço de e-mail.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientCandidate {
    pub client_name: String,
    pub client_key: String,
    pub sample_email: String,
    pub emails_count: i64,
}

/// Rascunho pré-preenchido para abrir no diálogo de escrita (`composerModal`).
/// Nunca dispara envio — o diretor revisa e clica em Enviar.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuestionEmailDraft {
    pub meeting_id: String,
    pub question_id: String,
    pub to: String,
    pub subject: String,
    pub body_text: String,
}

/// Lista as reuniões ligadas a um e-mail (para a seção "Reuniões com este cliente"
/// no painel de leitura de e-mails). Reutiliza `Database::list_meetings_for_email`.
pub fn list_meetings_linked_to_email(
    db: &Database,
    email: &str,
) -> PautaResult<Vec<MeetingSummary>> {
    db.list_meetings_for_email(email)
}

/// Lista os e-mails locais ligados à reunião (por `client_key` e participantes).
pub fn list_related_emails_for_meeting(
    db: &Database,
    meeting_id: &str,
) -> PautaResult<Vec<MessageSummary>> {
    Ok(db.get_meeting_detail(meeting_id)?.related_emails)
}

/// Liga manualmente uma reunião a um cliente (usado quando não há e-mail nos participantes
/// ou quando o diretor quer corrigir o vínculo). Reutiliza `Database::update_meeting_client_link`.
///
/// Recusa domínio público nu (ex.: `gmail.com`) para não misturar clientes diferentes.
pub fn link_meeting_to_client(
    db: &Database,
    meeting_id: &str,
    client_name: &str,
    email_or_domain: Option<&str>,
) -> PautaResult<Option<String>> {
    let trimmed_name = client_name.trim();
    if trimmed_name.is_empty() {
        return Err(PautaError::Config("Informe o nome do cliente.".into()));
    }

    let normalized_key = match email_or_domain.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            if !raw.contains('@') && is_public_email_domain(raw) {
                return Err(PautaError::Config(
                    "Domínio público (ex.: gmail.com, outlook.com) não identifica um cliente. Informe o e-mail completo do participante."
                        .into(),
                ));
            }
            let key = normalize_client_key(raw).ok_or_else(|| {
                PautaError::Config(
                    "Informe um e-mail válido ou um domínio corporativo (ex.: empresa.com.br)."
                        .into(),
                )
            })?;
            Some(key)
        }
        None => None,
    };

    db.update_meeting_client_link(meeting_id, trimmed_name, normalized_key.as_deref())?;
    Ok(normalized_key)
}

/// Lista clientes existentes na caixa de entrada local para o seletor manual de vínculo
/// (agrupados por domínio corporativo ou e-mail exato em provedores públicos).
pub fn list_client_candidates(db: &Database) -> PautaResult<Vec<ClientCandidate>> {
    let conn = db.lock()?;
    let mut stmt = conn.prepare(
        "SELECT from_name, from_email
         FROM messages
         WHERE folder != 'trash' AND TRIM(COALESCE(from_email, '')) != ''
         ORDER BY date_ts DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;

    let mut grouped: BTreeMap<String, ClientCandidate> = BTreeMap::new();
    for row in rows {
        let (from_name, from_email) = row?;
        let clean_email = from_email.trim().to_ascii_lowercase();
        let Some(key) = normalize_client_key(&clean_email) else {
            continue;
        };
        let entry = grouped.entry(key.clone()).or_insert_with(|| {
            let display = if !from_name.trim().is_empty() {
                from_name.trim().to_string()
            } else {
                key.clone()
            };
            ClientCandidate {
                client_name: display,
                client_key: key,
                sample_email: clean_email,
                emails_count: 0,
            }
        });
        entry.emails_count += 1;
    }

    let mut out: Vec<ClientCandidate> = grouped.into_values().collect();
    out.sort_by(|a, b| {
        b.emails_count
            .cmp(&a.emails_count)
            .then_with(|| a.client_name.to_lowercase().cmp(&b.client_name.to_lowercase()))
    });
    Ok(out)
}

/// Monta o rascunho de resposta para o compositor existente a partir de uma pergunta
/// da reunião ("Pergunta para e-mail"). Não altera o estado da pergunta nem envia nada.
pub fn build_question_email_draft(
    db: &Database,
    meeting_id: &str,
    question_id: &str,
    recipient_override: Option<&str>,
) -> PautaResult<QuestionEmailDraft> {
    let detail = db.get_meeting_detail(meeting_id)?;
    let question = detail
        .questions
        .iter()
        .find(|q| q.id == question_id)
        .ok_or_else(|| PautaError::NotFound("Pergunta da reunião não encontrada.".into()))?;

    let to = recipient_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            detail
                .participants
                .iter()
                .find_map(|p| p.email.as_deref().map(str::trim).filter(|e| !e.is_empty()))
                .map(ToString::to_string)
        })
        .or_else(|| {
            detail
                .summary
                .client_key
                .as_deref()
                .filter(|k| k.contains('@'))
                .map(ToString::to_string)
        })
        .unwrap_or_default();

    let clean_title = sanitize_header_line(&detail.summary.title);
    let short_q = compact_text(&sanitize_header_line(&question.excerpt), 72);
    let subject = if clean_title.is_empty() {
        format!("Retorno de reunião — {short_q}")
    } else {
        format!("Reunião: {clean_title} — {short_q}")
    };

    let date_br = format_date_br(&detail.summary.started_at);
    let mut body = String::new();
    body.push_str("Olá,\n\n");
    body.push_str(&format!(
        "Conforme conversamos na reunião \"{}\" ({date_br}), segue o retorno sobre a dúvida levantada:\n\n",
        detail.summary.title.trim()
    ));
    body.push_str(&format!("Pergunta:\n\"{}\"\n\n", question.excerpt.trim()));

    match question
        .answer
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        Some(answer) => {
            body.push_str("Orientação:\n");
            body.push_str(answer);
            body.push_str("\n\n");
        }
        None => {
            body.push_str("Orientação:\n[Completar orientação antes de enviar]\n\n");
        }
    }

    if !question.sources.is_empty() {
        body.push_str("Fundamentação:\n");
        for src in &question.sources {
            body.push_str(&format!(
                "- {} — {} ({}, conferida em {})\n",
                src.title.trim(),
                src.locator.trim(),
                src.source_url.trim(),
                src.reviewed.trim()
            ));
        }
        body.push('\n');
    }

    body.push_str("Fico à disposição para quaisquer esclarecimentos.");

    Ok(QuestionEmailDraft {
        meeting_id: meeting_id.to_string(),
        question_id: question_id.to_string(),
        to,
        subject,
        body_text: body,
    })
}

/// Gera o rascunho de "Pergunta para e-mail" e marca a pergunta como `QuestionState::VirouEmail`.
/// Nunca envia e-mail — apenas prepara os dados para o compositor existente.
pub fn prepare_question_email_draft_and_mark(
    db: &Database,
    meeting_id: &str,
    question_id: &str,
    recipient_override: Option<&str>,
) -> PautaResult<QuestionEmailDraft> {
    let draft = build_question_email_draft(db, meeting_id, question_id, recipient_override)?;
    db.update_question_state(question_id, QuestionState::VirouEmail)?;
    Ok(draft)
}

fn sanitize_header_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn compact_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", truncated.trim_end())
}

fn format_date_br(iso: &str) -> String {
    let date_part = iso.split('T').next().unwrap_or(iso);
    let mut parts = date_part.split('-');
    if let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) {
        if y.len() == 4 && m.len() == 2 && d.len() == 2 {
            return format!("{d}/{m}/{y}");
        }
    }
    date_part.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::{Account, FolderKind, Provider, TlsMode};
    use crate::mail::parser::ParsedMessage;
    use crate::meetings::{
        CreateMeetingInput, MeetingMode, MeetingPlatform, ParticipantInput, QuestionSource,
        LGPD_NOTICE_TEXT,
    };

    fn insert_test_account(db: &Database) -> String {
        let acc = Account {
            id: "acc-test-1".into(),
            display_name: "Diretor".into(),
            email: "diretor@escritorio.com.br".into(),
            provider: Provider::Imap,
            imap_host: "imap.escritorio.com.br".into(),
            imap_port: 993,
            imap_tls: TlsMode::Tls,
            smtp_host: Some("smtp.escritorio.com.br".into()),
            smtp_port: Some(587),
            smtp_tls: Some(TlsMode::StartTls),
            created_at: "2026-12-01T10:00:00Z".into(),
        };
        db.insert_account(&acc).unwrap();
        acc.id
    }

    fn insert_test_email(
        db: &Database,
        account_id: &str,
        uid: u32,
        from_name: &str,
        from_email: &str,
        subject: &str,
    ) {
        let parsed = ParsedMessage {
            message_id_header: Some(format!("<msg-{uid}@test.local>")),
            in_reply_to: None,
            references_header: None,
            from_name: from_name.into(),
            from_email: from_email.into(),
            to_addrs: "diretor@escritorio.com.br".into(),
            cc_addrs: String::new(),
            subject: subject.into(),
            date_iso: "2026-12-10T10:00:00Z".into(),
            date_ts: 1_796_900_000 + (uid as i64),
            body_text: Some("Corpo de teste".into()),
            body_html_blocked: None,
            body_html_images: None,
            has_remote_images: false,
            preview: "Corpo de teste".into(),
            attachments: Vec::new(),
        };
        db.upsert_message(account_id, FolderKind::Inbox, uid, 1, &parsed)
            .unwrap();
    }

    #[test]
    fn public_domains_use_exact_email_and_corporate_uses_domain() {
        for pub_dom in [
            "gmail.com",
            "outlook.com",
            "hotmail.com",
            "yahoo.com",
            "yahoo.com.br",
            "icloud.com",
            "uol.com.br",
            "bol.com.br",
            "terra.com.br",
        ] {
            assert!(is_public_email_domain(pub_dom), "{pub_dom} deve ser público");
            assert_eq!(
                normalize_client_key(&format!("Cliente@{pub_dom}")).as_deref(),
                Some(format!("cliente@{pub_dom}").as_str())
            );
            assert_eq!(normalize_client_key(pub_dom), None);
        }

        assert!(!is_public_email_domain("alfa.com.br"));
        assert_eq!(
            normalize_client_key("Marina@Alfa.com.br").as_deref(),
            Some("alfa.com.br")
        );
        assert_eq!(
            normalize_client_key("Alfa.com.br").as_deref(),
            Some("alfa.com.br")
        );
    }

    #[test]
    fn links_corporate_domain_across_colleagues_and_isolates_public_emails() {
        let db = Database::open_in_memory().unwrap();
        let acc_id = insert_test_account(&db);

        insert_test_email(
            &db,
            &acc_id,
            1,
            "Marina Alfa",
            "marina@alfa.com.br",
            "Balanço 2026",
        );
        insert_test_email(
            &db,
            &acc_id,
            2,
            "Diretoria Alfa",
            "financeiro@alfa.com.br",
            "Dúvida CBS",
        );
        insert_test_email(
            &db,
            &acc_id,
            3,
            "João Gmail",
            "joao@gmail.com",
            "IRPF",
        );
        insert_test_email(
            &db,
            &acc_id,
            4,
            "Outro Gmail",
            "outro@gmail.com",
            "Assunto não relacionado",
        );

        let m_corp = db
            .create_meeting(&CreateMeetingInput {
                title: "Reunião Alfa".into(),
                client_name: "Alfa Indústria".into(),
                platform: MeetingPlatform::Teams,
                mode: MeetingMode::Remota,
                scope: "Transição".into(),
                client_key: None,
                participants: vec![ParticipantInput {
                    name: "Marina".into(),
                    email: Some("marina@alfa.com.br".into()),
                }],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap();

        let m_gmail = db
            .create_meeting(&CreateMeetingInput {
                title: "Reunião João".into(),
                client_name: "João Pessoa Física".into(),
                platform: MeetingPlatform::Meet,
                mode: MeetingMode::Remota,
                scope: "IRPF".into(),
                client_key: None,
                participants: vec![ParticipantInput {
                    name: "João".into(),
                    email: Some("joao@gmail.com".into()),
                }],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap();

        // Colega do mesmo domínio corporativo vê a reunião da Alfa.
        let for_fin = list_meetings_linked_to_email(&db, "financeiro@alfa.com.br").unwrap();
        assert_eq!(for_fin.len(), 1);
        assert_eq!(for_fin[0].id, m_corp.id);

        // Na leitura da reunião Alfa, ambos os e-mails @alfa.com.br aparecem.
        let emails_alfa = list_related_emails_for_meeting(&db, &m_corp.id).unwrap();
        assert_eq!(emails_alfa.len(), 2);

        // No Gmail, joao@gmail.com vê sua reunião, mas outro@gmail.com NÃO vê nada.
        let for_joao = list_meetings_linked_to_email(&db, "joao@gmail.com").unwrap();
        assert_eq!(for_joao.len(), 1);
        assert_eq!(for_joao[0].id, m_gmail.id);

        let for_other_gmail = list_meetings_linked_to_email(&db, "outro@gmail.com").unwrap();
        assert!(for_other_gmail.is_empty());

        let emails_joao = list_related_emails_for_meeting(&db, &m_gmail.id).unwrap();
        assert_eq!(emails_joao.len(), 1);
        assert_eq!(emails_joao[0].from_email, "joao@gmail.com");
    }

    #[test]
    fn manual_client_linking_and_candidates_work_for_meetings_without_participant_email() {
        let db = Database::open_in_memory().unwrap();
        let acc_id = insert_test_account(&db);
        insert_test_email(&db, &acc_id, 10, "Beta CFO", "cfo@beta.com.br", "Proposta");
        insert_test_email(&db, &acc_id, 11, "Beta Fiscal", "fiscal@beta.com.br", "SPED");
        insert_test_email(&db, &acc_id, 12, "Maria UOL", "maria@uol.com.br", "Consulta");

        let candidates = list_client_candidates(&db).unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].client_key, "beta.com.br");
        assert_eq!(candidates[0].emails_count, 2);
        assert_eq!(candidates[1].client_key, "maria@uol.com.br");

        // Reunião presencial sem e-mail nos participantes.
        let m = db
            .create_meeting(&CreateMeetingInput {
                title: "Visita Presencial".into(),
                client_name: "Sem vínculo ainda".into(),
                platform: MeetingPlatform::Presencial,
                mode: MeetingMode::Presencial,
                scope: "Diagnóstico".into(),
                client_key: None,
                participants: vec![ParticipantInput {
                    name: "Diretor Beta".into(),
                    email: None,
                }],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap();

        // Recusa domínio público nu.
        assert!(link_meeting_to_client(&db, &m.id, "Alguém", Some("gmail.com")).is_err());

        // Aceita vínculo manual com domínio corporativo.
        let key = link_meeting_to_client(&db, &m.id, "Beta S/A", Some("cfo@beta.com.br")).unwrap();
        assert_eq!(key.as_deref(), Some("beta.com.br"));

        let related = list_related_emails_for_meeting(&db, &m.id).unwrap();
        assert_eq!(related.len(), 2);
    }

    #[test]
    fn question_to_email_builds_draft_with_citations_and_marks_virou_email() {
        let db = Database::open_in_memory().unwrap();
        let m = db
            .create_meeting(&CreateMeetingInput {
                title: "Revisão PIS/Cofins".into(),
                client_name: "Gama Ltda".into(),
                platform: MeetingPlatform::Zoom,
                mode: MeetingMode::Remota,
                scope: "Insumos e transição".into(),
                client_key: None,
                participants: vec![ParticipantInput {
                    name: "Rafael".into(),
                    email: Some("rafael@gama.com.br".into()),
                }],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap();

        let q = db
            .append_meeting_question(
                &m.id,
                "Qual o prazo para aproveitamento do saldo credor de PIS/Cofins?",
                "2026-12-11T15:10:00Z",
                QuestionState::Respondida,
                Some("O saldo credor pode ser compensado ou ressarcido conforme art. 378 da LC 214/2025."),
                &[QuestionSource {
                    norm_id: "lc-214".into(),
                    title: "LC 214/2025".into(),
                    locator: "art. 378".into(),
                    excerpt: "Saldo credor de PIS e Cofins.".into(),
                    source_url: "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm".into(),
                    reviewed: "2026-12-01".into(),
                }],
            )
            .unwrap();

        let draft = prepare_question_email_draft_and_mark(&db, &m.id, &q.id, None).unwrap();
        assert_eq!(draft.to, "rafael@gama.com.br");
        assert!(draft.subject.contains("Revisão PIS/Cofins"));
        assert!(draft.body_text.contains("Qual o prazo para aproveitamento"));
        assert!(draft.body_text.contains("art. 378 da LC 214/2025"));
        assert!(draft.body_text.contains("https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm"));

        // Verifica que o estado foi atualizado para VirouEmail sem disparar nenhum envio.
        let detail = db.get_meeting_detail(&m.id).unwrap();
        assert_eq!(detail.questions[0].state, QuestionState::VirouEmail);
    }
}
