pub mod context;
pub mod links;
pub mod minutes;
pub mod notes;
pub mod signals;

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::mail::MessageSummary;
use crate::secrets::{protect_string, unprotect_string};

pub const DEFAULT_RETENTION_DAYS: i64 = 90;

/// Aviso de gravação lido aos participantes quando a transcrição é feita neste computador.
pub const LGPD_NOTICE_LOCAL: &str = "Esta reunião será gravada e transcrita neste computador. O áudio fica gravado cifrado neste computador e não é enviado a nenhum serviço externo. O áudio e a transcrição ficam guardados por 90 dias e podem ser excluídos a qualquer momento.";

/// Aviso quando o motor escolhido é a OpenAI: o áudio também sai do computador.
pub const LGPD_NOTICE_OPENAI: &str = "Esta reunião será gravada e transcrita. O áudio fica gravado cifrado neste computador e também é enviado aos servidores da OpenAI (EUA) para a transcrição. O áudio e a transcrição ficam guardados por 90 dias e podem ser excluídos a qualquer momento.";

/// Texto padrão (motor local). Use `lgpd_notice_text` para o motor em uso.
pub const LGPD_NOTICE_TEXT: &str = LGPD_NOTICE_LOCAL;

/// Acrescentado ao aviso local quando as respostas às perguntas usam um serviço de fora: o
/// áudio não sai, mas o texto da pergunta sai.
pub const LGPD_NOTICE_ANSWERS: &str = " O texto das perguntas pode ser enviado a um serviço de inteligência artificial para buscar a resposta.";

/// O aviso muda com o motor: só fala em envio à OpenAI quando ela é usada.
pub fn lgpd_notice_text(engine: crate::transcription::EngineKind) -> &'static str {
    match engine {
        crate::transcription::EngineKind::Local => LGPD_NOTICE_LOCAL,
        crate::transcription::EngineKind::Openai => LGPD_NOTICE_OPENAI,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingPlatform {
    Meet,
    Teams,
    Zoom,
    Whatsapp,
    Presencial,
    /// Chamada em app não detectado (ex.: Meet no navegador).
    Outra,
}

impl MeetingPlatform {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Meet => "meet",
            Self::Teams => "teams",
            Self::Zoom => "zoom",
            Self::Whatsapp => "whatsapp",
            Self::Presencial => "presencial",
            Self::Outra => "outra",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "meet" => Self::Meet,
            "teams" => Self::Teams,
            "zoom" => Self::Zoom,
            "whatsapp" => Self::Whatsapp,
            "outra" => Self::Outra,
            _ => Self::Presencial,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingMode {
    Remota,
    Presencial,
}

impl MeetingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Remota => "remota",
            Self::Presencial => "presencial",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("presencial") {
            Self::Presencial
        } else {
            Self::Remota
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnOrigin {
    Diretor,
    Outros,
}

impl TurnOrigin {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Diretor => "diretor",
            Self::Outros => "outros",
        }
    }

    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("diretor") {
            Self::Diretor
        } else {
            Self::Outros
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionState {
    Pendente,
    Respondida,
    VirouEmail,
}

impl QuestionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pendente => "pendente",
            Self::Respondida => "respondida",
            Self::VirouEmail => "virou_email",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "respondida" => Self::Respondida,
            "virou_email" => Self::VirouEmail,
            _ => Self::Pendente,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParticipantInput {
    pub name: String,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingParticipant {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingConsent {
    pub id: String,
    pub recorded_at: String,
    pub participants: String,
    pub mode: MeetingMode,
    pub notice_text: String,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionSource {
    pub norm_id: String,
    pub title: String,
    pub locator: String,
    pub excerpt: String,
    pub source_url: String,
    pub reviewed: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingTurn {
    pub id: String,
    pub seq: i64,
    pub origin: TurnOrigin,
    pub at_iso: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingQuestion {
    pub id: String,
    pub seq: i64,
    pub excerpt: String,
    pub at_iso: String,
    pub state: QuestionState,
    pub answer: Option<String>,
    pub sources: Vec<QuestionSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingMinutes {
    pub id: String,
    pub draft: String,
    pub approved: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingSummary {
    pub id: String,
    pub title: String,
    pub client_name: String,
    pub platform: MeetingPlatform,
    pub mode: MeetingMode,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub scope: String,
    pub cost_usd: f64,
    pub client_key: Option<String>,
    pub expires_at: String,
    pub pending_questions: i64,
    pub total_questions: i64,
    pub turns_count: i64,
    /// Motivo de interrupção (transcrição caiu, app fechado na gravação). `None` = fim normal.
    #[serde(default)]
    pub end_reason: Option<String>,
    /// A ata foi aprovada (a lista mostra "Ata aprovada").
    #[serde(default)]
    pub minutes_approved: bool,
    /// Já foi gravada (há o aviso confirmado). `false` = página criada antes da reunião.
    #[serde(default)]
    pub recorded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingDetail {
    pub summary: MeetingSummary,
    pub participants: Vec<MeetingParticipant>,
    pub consent: Option<MeetingConsent>,
    pub turns: Vec<MeetingTurn>,
    pub questions: Vec<MeetingQuestion>,
    pub minutes: Option<MeetingMinutes>,
    pub related_emails: Vec<MessageSummary>,
    pub notes: Vec<notes::NoteBlock>,
    /// Intervalos sem gravação, em ms desde 1970: pausas e o tempo até continuar.
    pub gaps: Vec<(i64, i64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateMeetingInput {
    pub title: String,
    pub client_name: String,
    pub platform: MeetingPlatform,
    pub mode: MeetingMode,
    pub scope: String,
    pub client_key: Option<String>,
    pub participants: Vec<ParticipantInput>,
    pub consent_confirmed: bool,
    pub consent_notice_text: String,
}

pub(crate) const PUBLIC_EMAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "hotmail.com",
    "outlook.com",
    "live.com",
    "msn.com",
    "yahoo.com",
    "yahoo.com.br",
    "icloud.com",
    "uol.com.br",
    "bol.com.br",
    "terra.com.br",
    "proton.me",
    "protonmail.com",
];

fn insert_consent(
    conn: &rusqlite::Connection,
    meeting_id: &str,
    at: &str,
    participants: &str,
    mode: MeetingMode,
    notice: &str,
) -> PautaResult<()> {
    conn.execute(
        "INSERT INTO meeting_consents (id, meeting_id, recorded_at, participants, mode, notice_text, confirmed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
        params![Uuid::new_v4().to_string(), meeting_id, at, participants, mode.as_str(), notice],
    )?;
    Ok(())
}

/// Deriva a chave de cliente (`client_key`) a partir do campo explícito ou dos e-mails dos participantes:
/// - se domínio corporativo (fora de provedores públicos), usa o domínio;
/// - caso contrário, usa o endereço de e-mail completo.
pub fn derive_client_key(
    explicit: Option<&str>,
    participants: &[ParticipantInput],
) -> Option<String> {
    if let Some(raw) = explicit {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    for p in participants {
        if let Some(email) = p.email.as_deref() {
            let clean = email.trim().to_ascii_lowercase();
            if let Some((_, domain)) = clean.split_once('@') {
                if !domain.is_empty() {
                    if !PUBLIC_EMAIL_DOMAINS.contains(&domain) {
                        return Some(domain.to_string());
                    }
                    return Some(clean);
                }
            }
        }
    }
    None
}

impl Database {
    /// Cria a página da reunião. Com o aviso LGPD confirmado, já nasce pronta para gravar;
    /// sem ele, só guarda o que se escreve antes (`begin_recording` registra o aviso).
    pub fn create_meeting_at(
        &self,
        input: &CreateMeetingInput,
        now: DateTime<Utc>,
    ) -> PautaResult<MeetingSummary> {
        let notice = input.consent_notice_text.trim();
        if input.consent_confirmed && notice.is_empty() {
            return Err(PautaError::Config(
                "Texto do aviso de consentimento LGPD não pode estar vazio.".into(),
            ));
        }
        // Gravação rápida: sem título vira "Nova gravação"; o cliente pode vir depois, por sugestão.
        let title = match input.title.trim() {
            "" => context::DEFAULT_RECORDING_TITLE,
            t => t,
        };
        let client_name = input.client_name.trim();

        let id = Uuid::new_v4().to_string();
        let started_at = now.to_rfc3339();
        let expires_at = (now + Duration::days(DEFAULT_RETENTION_DAYS)).to_rfc3339();
        let client_key = derive_client_key(input.client_key.as_deref(), &input.participants);

        let participants_label = if input.participants.is_empty() {
            client_name.to_string()
        } else {
            input
                .participants
                .iter()
                .map(|p| match p.email.as_deref().filter(|e| !e.trim().is_empty()) {
                    Some(em) => format!("{} <{}>", p.name.trim(), em.trim()),
                    None => p.name.trim().to_string(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };

        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        tx.execute(
            "INSERT INTO meetings (
                id, title, client_name, platform, mode, started_at, ended_at,
                scope, cost_usd, client_key, expires_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, 0.0, ?8, ?9, ?6)",
            params![
                id,
                title,
                client_name,
                input.platform.as_str(),
                input.mode.as_str(),
                started_at,
                input.scope.trim(),
                client_key,
                expires_at,
            ],
        )?;

        for p in &input.participants {
            let pid = Uuid::new_v4().to_string();
            let clean_email = p
                .email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase());
            tx.execute(
                "INSERT INTO meeting_participants (id, meeting_id, name, email)
                 VALUES (?1, ?2, ?3, ?4)",
                params![pid, id, p.name.trim(), clean_email],
            )?;
        }

        if input.consent_confirmed {
            insert_consent(&tx, &id, &started_at, &participants_label, input.mode, notice)?;
        }

        tx.commit()?;

        Ok(MeetingSummary {
            id,
            title: title.to_string(),
            client_name: client_name.to_string(),
            platform: input.platform,
            mode: input.mode,
            started_at,
            ended_at: None,
            end_reason: None,
            minutes_approved: false,
            recorded: input.consent_confirmed,
            scope: input.scope.trim().to_string(),
            cost_usd: 0.0,
            client_key,
            expires_at,
            pending_questions: 0,
            total_questions: 0,
            turns_count: 0,
        })
    }

    /// A gravação começa agora: registra o aviso aos participantes, se ainda não há, e passa
    /// a contar daqui (início e retenção).
    pub fn begin_recording(&self, meeting_id: &str, mode: MeetingMode, notice: &str, now: DateTime<Utc>) -> PautaResult<()> {
        let notice = notice.trim();
        if notice.is_empty() {
            return Err(PautaError::Config("Texto do aviso de consentimento LGPD não pode estar vazio.".into()));
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done: bool =
            tx.query_row("SELECT COUNT(*) > 0 FROM meeting_consents WHERE meeting_id = ?1", params![meeting_id], |r| r.get(0))?;
        let label: Option<String> = tx
            .query_row("SELECT client_name FROM meetings WHERE id = ?1", params![meeting_id], |r| r.get(0))
            .optional()?;
        let label = label.ok_or_else(|| PautaError::NotFound("Reunião não encontrada.".into()))?;
        let at = now.to_rfc3339();
        tx.execute(
            "UPDATE meetings SET started_at = ?1, expires_at = ?2, mode = ?3 WHERE id = ?4",
            params![at, (now + Duration::days(DEFAULT_RETENTION_DAYS)).to_rfc3339(), mode.as_str(), meeting_id],
        )?;
        if !done {
            insert_consent(&tx, meeting_id, &at, &label, mode, notice)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// "Continuar gravando": a reunião encerrada volta a estar aberta.
    pub fn reopen_meeting(&self, meeting_id: &str) -> PautaResult<()> {
        self.lock()?
            .execute("UPDATE meetings SET ended_at = NULL, end_reason = NULL WHERE id = ?1", params![meeting_id])?;
        Ok(())
    }

    pub fn set_meeting_gaps(&self, meeting_id: &str, gaps: &[(i64, i64)]) -> PautaResult<()> {
        let json = serde_json::to_string(gaps).map_err(|e| PautaError::Internal(e.to_string()))?;
        self.lock()?.execute("UPDATE meetings SET gaps_json = ?1 WHERE id = ?2", params![json, meeting_id])?;
        Ok(())
    }

    pub fn create_meeting(&self, input: &CreateMeetingInput) -> PautaResult<MeetingSummary> {
        self.create_meeting_at(input, Utc::now())
    }

    /// Grava uma fala confirmada cifrando o texto coluna por coluna com DPAPI.
    pub fn append_meeting_turn(
        &self,
        meeting_id: &str,
        origin: TurnOrigin,
        at_iso: &str,
        text: &str,
    ) -> PautaResult<MeetingTurn> {
        let encrypted = protect_string(text)?;
        let id = Uuid::new_v4().to_string();
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let next_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM meeting_turns WHERE meeting_id = ?1",
            params![meeting_id],
            |r| r.get(0),
        )?;

        tx.execute(
            "INSERT INTO meeting_turns (id, meeting_id, seq, origin, at_iso, text_enc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, meeting_id, next_seq, origin.as_str(), at_iso, encrypted],
        )?;
        tx.commit()?;

        Ok(MeetingTurn {
            id,
            seq: next_seq,
            origin,
            at_iso: at_iso.to_string(),
            text: text.to_string(),
        })
    }

    /// Grava pergunta do cliente + resposta sugerida cifradas com DPAPI.
    pub fn append_meeting_question(
        &self,
        meeting_id: &str,
        excerpt: &str,
        at_iso: &str,
        state: QuestionState,
        answer: Option<&str>,
        sources: &[QuestionSource],
    ) -> PautaResult<MeetingQuestion> {
        let excerpt_enc = protect_string(excerpt)?;
        let answer_enc = match answer {
            Some(a) => Some(protect_string(a)?),
            None => None,
        };
        let sources_json = serde_json::to_string(sources)
            .map_err(|e| PautaError::Internal(format!("Falha ao serializar fontes: {e}")))?;
        let id = Uuid::new_v4().to_string();

        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM meeting_questions WHERE meeting_id = ?1",
            params![meeting_id],
            |r| r.get(0),
        )?;

        tx.execute(
            "INSERT INTO meeting_questions (
                id, meeting_id, seq, excerpt_enc, at_iso, state, answer_enc, sources_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                meeting_id,
                next_seq,
                excerpt_enc,
                at_iso,
                state.as_str(),
                answer_enc,
                sources_json,
            ],
        )?;
        tx.commit()?;

        Ok(MeetingQuestion {
            id,
            seq: next_seq,
            excerpt: excerpt.to_string(),
            at_iso: at_iso.to_string(),
            state,
            answer: answer.map(str::to_string),
            sources: sources.to_vec(),
        })
    }

    pub fn update_question_state(&self, question_id: &str, state: QuestionState) -> PautaResult<()> {
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE meeting_questions SET state = ?1 WHERE id = ?2",
            params![state.as_str(), question_id],
        )?;
        if updated == 0 {
            return Err(PautaError::NotFound("Pergunta não encontrada.".into()));
        }
        Ok(())
    }

    pub fn save_meeting_minutes(
        &self,
        meeting_id: &str,
        draft: &str,
        approved: bool,
    ) -> PautaResult<MeetingMinutes> {
        let draft_enc = protect_string(draft)?;
        let now = Utc::now().to_rfc3339();
        let id = Uuid::new_v4().to_string();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO meeting_minutes (id, meeting_id, draft_enc, approved, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(meeting_id) DO UPDATE SET
                draft_enc = excluded.draft_enc,
                approved = excluded.approved,
                updated_at = excluded.updated_at",
            params![id, meeting_id, draft_enc, if approved { 1 } else { 0 }, now],
        )?;
        let stored_id: String = conn.query_row(
            "SELECT id FROM meeting_minutes WHERE meeting_id = ?1",
            params![meeting_id],
            |r| r.get(0),
        )?;
        Ok(MeetingMinutes {
            id: stored_id,
            draft: draft.to_string(),
            approved,
            updated_at: now,
        })
    }

    /// Apaga as falas (para "Transcrever depois" substituir pela transcrição da gravação).
    pub fn delete_meeting_turns(&self, meeting_id: &str) -> PautaResult<usize> {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM meeting_turns WHERE meeting_id = ?1", params![meeting_id])?)
    }

    /// Apaga as falas de um canal (o canal Eu transcrito de novo a partir da gravação).
    pub fn delete_channel_turns(&self, meeting_id: &str, origin: TurnOrigin) -> PautaResult<()> {
        self.lock()?.execute(
            "DELETE FROM meeting_turns WHERE meeting_id = ?1 AND origin = ?2",
            params![meeting_id, origin.as_str()],
        )?;
        Ok(())
    }

    /// Guarda uma fala da retranscrição em andamento, fora da lista visível.
    pub fn append_staged_turn(&self, meeting_id: &str, origin: TurnOrigin, at_iso: &str, text: &str) -> PautaResult<()> {
        let encrypted = protect_string(text)?;
        self.lock()?.execute(
            "INSERT INTO meeting_turns_staging (id, meeting_id, origin, at_iso, text_enc) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![Uuid::new_v4().to_string(), meeting_id, origin.as_str(), at_iso, encrypted],
        )?;
        Ok(())
    }

    /// Descarta as falas em espera de uma retranscrição que não chegou ao fim.
    pub fn clear_staged_turns(&self, meeting_id: &str) -> PautaResult<()> {
        self.lock()?.execute("DELETE FROM meeting_turns_staging WHERE meeting_id = ?1", params![meeting_id])?;
        Ok(())
    }

    /// Troca, numa transação só, as falas da reunião pelas que estão em espera, numeradas
    /// pelo horário. A ata aprovada volta a rascunho.
    pub fn commit_staged_turns(&self, meeting_id: &str) -> PautaResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM meeting_turns WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute(
            "INSERT INTO meeting_turns (id, meeting_id, seq, origin, at_iso, text_enc)
             SELECT id, meeting_id, ROW_NUMBER() OVER (ORDER BY at_iso ASC, rowid ASC), origin, at_iso, text_enc
             FROM meeting_turns_staging WHERE meeting_id = ?1",
            params![meeting_id],
        )?;
        tx.execute("DELETE FROM meeting_turns_staging WHERE meeting_id = ?1", params![meeting_id])?;
        // A ata aprovada valia para o texto antigo: volta a rascunho, com o texto intacto.
        tx.execute("UPDATE meeting_minutes SET approved = 0 WHERE meeting_id = ?1", params![meeting_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Reordena as falas pelo horário (para encaixar falas transcritas depois, a partir
    /// da gravação, entre as que vieram ao vivo).
    pub fn renumber_turns_by_time(&self, meeting_id: &str) -> PautaResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ids: Vec<String> = {
            let mut st = tx.prepare("SELECT id FROM meeting_turns WHERE meeting_id = ?1 ORDER BY at_iso ASC, seq ASC")?;
            let rows = st.query_map(params![meeting_id], |r| r.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        for (i, id) in ids.iter().enumerate() {
            tx.execute("UPDATE meeting_turns SET seq = ?1 WHERE id = ?2", params![i as i64 + 1, id])?;
        }
        tx.commit()?;
        Ok(())
    }


    pub fn meeting_exists(&self, meeting_id: &str) -> PautaResult<bool> {
        let conn = self.lock()?;
        Ok(conn.query_row("SELECT COUNT(*) > 0 FROM meetings WHERE id = ?1", params![meeting_id], |r| r.get(0))?)
    }

    pub fn finish_meeting(&self, meeting_id: &str, ended_at: &str) -> PautaResult<()> {
        self.finish_meeting_with_reason(meeting_id, ended_at, None)
    }

    /// Registra o fim; com `reason`, a reunião aparece como "Interrompida — motivo".
    pub fn finish_meeting_with_reason(&self, meeting_id: &str, ended_at: &str, reason: Option<&str>) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE meetings SET ended_at = ?1, end_reason = ?2 WHERE id = ?3",
            params![ended_at, reason.map(|r| r.chars().take(500).collect::<String>()), meeting_id],
        )?;
        Ok(())
    }

    /// Reuniões sem fim registrado de uma sessão anterior (app fechado ou travado durante a
    /// gravação) deixam de parecer "ao vivo": o fim vira a hora da última fala, ou o início.
    pub fn close_orphan_meetings(&self) -> PautaResult<usize> {
        let conn = self.lock()?;
        let n = conn.execute(
            "UPDATE meetings
                SET ended_at = COALESCE(
                        (SELECT MAX(t.at_iso) FROM meeting_turns t WHERE t.meeting_id = meetings.id),
                        started_at),
                    end_reason = COALESCE(end_reason, 'O Pauta foi fechado durante a gravação.')
              WHERE ended_at IS NULL
                AND EXISTS (SELECT 1 FROM meeting_consents c WHERE c.meeting_id = meetings.id)",
            [],
        )?;
        Ok(n)
    }

    pub fn add_meeting_cost(&self, meeting_id: &str, delta_usd: f64) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE meetings SET cost_usd = cost_usd + ?1 WHERE id = ?2",
            params![delta_usd.max(0.0), meeting_id],
        )?;
        Ok(())
    }

    pub fn update_meeting_client_link(
        &self,
        meeting_id: &str,
        client_name: &str,
        client_key: Option<&str>,
    ) -> PautaResult<()> {
        let clean_key = client_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE meetings SET client_name = ?1, client_key = ?2 WHERE id = ?3",
            params![client_name.trim(), clean_key, meeting_id],
        )?;
        if updated == 0 {
            return Err(PautaError::NotFound("Reunião não encontrada.".into()));
        }
        Ok(())
    }

    pub fn list_meetings(
        &self,
        search: Option<&str>,
        only_pending: bool,
    ) -> PautaResult<Vec<MeetingSummary>> {
        let conn = self.lock()?;
        let pattern = search
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", s.to_lowercase()));

        let mut stmt = conn.prepare(
            "SELECT
                m.id, m.title, m.client_name, m.platform, m.mode,
                m.started_at, m.ended_at, m.scope, m.cost_usd, m.client_key, m.expires_at,
                (SELECT COUNT(*) FROM meeting_questions q WHERE q.meeting_id = m.id AND q.state = 'pendente') AS pend_q,
                (SELECT COUNT(*) FROM meeting_questions q WHERE q.meeting_id = m.id) AS total_q,
                (SELECT COUNT(*) FROM meeting_turns t WHERE t.meeting_id = m.id) AS turns_c,
                m.end_reason,
                (SELECT COALESCE(MAX(mm.approved), 0) FROM meeting_minutes mm WHERE mm.meeting_id = m.id),
                EXISTS (SELECT 1 FROM meeting_consents c WHERE c.meeting_id = m.id)
             FROM meetings m
             WHERE (?1 IS NULL
                OR LOWER(m.title) LIKE ?1
                OR LOWER(m.client_name) LIKE ?1
                OR LOWER(m.scope) LIKE ?1)
             ORDER BY m.started_at DESC, m.id DESC",
        )?;

        let rows = stmt.query_map(params![pattern], |r| {
            let plat: String = r.get(3)?;
            let mode: String = r.get(4)?;
            Ok(MeetingSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                client_name: r.get(2)?,
                platform: MeetingPlatform::from_str(&plat),
                mode: MeetingMode::from_str(&mode),
                started_at: r.get(5)?,
                ended_at: r.get(6)?,
                scope: r.get(7)?,
                cost_usd: r.get(8)?,
                client_key: r.get(9)?,
                expires_at: r.get(10)?,
                pending_questions: r.get(11)?,
                total_questions: r.get(12)?,
                turns_count: r.get(13)?,
                end_reason: r.get(14)?,
                minutes_approved: r.get::<_, i64>(15)? != 0,
                recorded: r.get::<_, i64>(16)? != 0,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            let item = row?;
            if only_pending && item.pending_questions == 0 {
                continue;
            }
            out.push(item);
        }
        Ok(out)
    }

    /// Lista reuniões ligadas a um endereço de e-mail (para o painel de leitura de e-mail).
    pub fn list_meetings_for_email(&self, email: &str) -> PautaResult<Vec<MeetingSummary>> {
        let clean = email.trim().to_ascii_lowercase();
        let domain = clean
            .split_once('@')
            .map(|(_, d)| d.to_string())
            .filter(|d| !PUBLIC_EMAIL_DOMAINS.contains(&d.as_str()));

        let all = self.list_meetings(None, false)?;
        let conn = self.lock()?;
        let mut matched = Vec::new();

        for m in all {
            let key_matches = m.client_key.as_deref().map(|k| {
                k == clean || domain.as_deref().map(|d| k == d).unwrap_or(false)
            }).unwrap_or(false);

            if key_matches {
                matched.push(m);
                continue;
            }

            let part_hit: i64 = conn.query_row(
                "SELECT COUNT(*) FROM meeting_participants
                 WHERE meeting_id = ?1
                   AND (LOWER(COALESCE(email, '')) = ?2
                        OR (?3 IS NOT NULL AND LOWER(COALESCE(email, '')) LIKE ?3))",
                params![
                    m.id,
                    clean,
                    domain.as_deref().map(|d| format!("%@{d}")),
                ],
                |r| r.get(0),
            )?;
            if part_hit > 0 {
                matched.push(m);
            }
        }
        Ok(matched)
    }

    pub fn get_meeting_detail(&self, meeting_id: &str) -> PautaResult<MeetingDetail> {
        let conn = self.lock()?;

        let (summary, gaps_json) = conn
            .query_row(
                "SELECT
                    m.id, m.title, m.client_name, m.platform, m.mode,
                    m.started_at, m.ended_at, m.scope, m.cost_usd, m.client_key, m.expires_at,
                    (SELECT COUNT(*) FROM meeting_questions q WHERE q.meeting_id = m.id AND q.state = 'pendente'),
                    (SELECT COUNT(*) FROM meeting_questions q WHERE q.meeting_id = m.id),
                    (SELECT COUNT(*) FROM meeting_turns t WHERE t.meeting_id = m.id),
                    m.end_reason,
                    (SELECT COALESCE(MAX(mm.approved), 0) FROM meeting_minutes mm WHERE mm.meeting_id = m.id),
                    EXISTS (SELECT 1 FROM meeting_consents c WHERE c.meeting_id = m.id),
                    m.gaps_json
                 FROM meetings m
                 WHERE m.id = ?1",
                params![meeting_id],
                |r| {
                    let plat: String = r.get(3)?;
                    let mode: String = r.get(4)?;
                    let summary = MeetingSummary {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        client_name: r.get(2)?,
                        platform: MeetingPlatform::from_str(&plat),
                        mode: MeetingMode::from_str(&mode),
                        started_at: r.get(5)?,
                        ended_at: r.get(6)?,
                        scope: r.get(7)?,
                        cost_usd: r.get(8)?,
                        client_key: r.get(9)?,
                        expires_at: r.get(10)?,
                        pending_questions: r.get(11)?,
                        total_questions: r.get(12)?,
                        turns_count: r.get(13)?,
                        end_reason: r.get(14)?,
                        minutes_approved: r.get::<_, i64>(15)? != 0,
                        recorded: r.get::<_, i64>(16)? != 0,
                    };
                    Ok((summary, r.get::<_, String>(17)?))
                },
            )
            .optional()?
            .ok_or_else(|| PautaError::NotFound("Reunião não encontrada.".into()))?;

        let mut p_stmt = conn.prepare(
            "SELECT id, name, email FROM meeting_participants WHERE meeting_id = ?1 ORDER BY name ASC",
        )?;
        let participants: Vec<MeetingParticipant> = p_stmt
            .query_map(params![meeting_id], |r| {
                Ok(MeetingParticipant {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    email: r.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        let consent = conn
            .query_row(
                "SELECT id, recorded_at, participants, mode, notice_text, confirmed
                 FROM meeting_consents
                 WHERE meeting_id = ?1
                 ORDER BY recorded_at DESC
                 LIMIT 1",
                params![meeting_id],
                |r| {
                    let mode_s: String = r.get(3)?;
                    Ok(MeetingConsent {
                        id: r.get(0)?,
                        recorded_at: r.get(1)?,
                        participants: r.get(2)?,
                        mode: MeetingMode::from_str(&mode_s),
                        notice_text: r.get(4)?,
                        confirmed: r.get::<_, i64>(5)? != 0,
                    })
                },
            )
            .optional()?;

        let mut t_stmt = conn.prepare(
            "SELECT id, seq, origin, at_iso, text_enc
             FROM meeting_turns
             WHERE meeting_id = ?1
             ORDER BY seq ASC",
        )?;
        let raw_turns: Vec<(String, i64, String, String, Vec<u8>)> = t_stmt
            .query_map(params![meeting_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;

        let mut turns = Vec::with_capacity(raw_turns.len());
        for (id, seq, origin_s, at_iso, enc) in raw_turns {
            turns.push(MeetingTurn {
                id,
                seq,
                origin: TurnOrigin::from_str(&origin_s),
                at_iso,
                text: unprotect_string(&enc)?,
            });
        }

        let mut q_stmt = conn.prepare(
            "SELECT id, seq, excerpt_enc, at_iso, state, answer_enc, sources_json
             FROM meeting_questions
             WHERE meeting_id = ?1
             ORDER BY seq ASC",
        )?;
        let raw_qs: Vec<(String, i64, Vec<u8>, String, String, Option<Vec<u8>>, String)> = q_stmt
            .query_map(params![meeting_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<Result<_, _>>()?;

        let mut questions = Vec::with_capacity(raw_qs.len());
        for (id, seq, exc_enc, at_iso, state_s, ans_enc, src_json) in raw_qs {
            let answer = match ans_enc {
                Some(b) => Some(unprotect_string(&b)?),
                None => None,
            };
            let sources: Vec<QuestionSource> =
                serde_json::from_str(&src_json).unwrap_or_default();
            questions.push(MeetingQuestion {
                id,
                seq,
                excerpt: unprotect_string(&exc_enc)?,
                at_iso,
                state: QuestionState::from_str(&state_s),
                answer,
                sources,
            });
        }

        let raw_minutes: Option<(String, Vec<u8>, i64, String)> = conn
            .query_row(
                "SELECT id, draft_enc, approved, updated_at
                 FROM meeting_minutes
                 WHERE meeting_id = ?1",
                params![meeting_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let minutes = match raw_minutes {
            Some((id, draft_enc, approved, updated_at)) => Some(MeetingMinutes {
                id,
                draft: unprotect_string(&draft_enc)?,
                approved: approved != 0,
                updated_at,
            }),
            None => None,
        };

        let notes = notes::read(&conn, meeting_id)?;

        // Busca e-mails relacionados ao cliente (por client_key ou e-mails dos participantes).
        let mut match_patterns: Vec<String> = Vec::new();
        if let Some(ref ck) = summary.client_key {
            if ck.contains('@') {
                match_patterns.push(ck.clone());
            } else {
                match_patterns.push(format!("%@{ck}"));
            }
        }
        for p in &participants {
            if let Some(ref em) = p.email {
                match_patterns.push(em.to_ascii_lowercase());
            }
        }

        let mut related_emails = Vec::new();
        if !match_patterns.is_empty() {
            let mut m_stmt = conn.prepare(
                "SELECT
                    m.id, m.account_id, a.email, a.provider, m.folder,
                    m.from_name, m.from_email, m.subject, m.preview, m.date_iso, m.date_ts,
                    m.is_read_local, m.read_at_local, m.replied_at_local,
                    (SELECT COUNT(*) FROM attachments att WHERE att.message_id = m.id),
                    m.to_addrs
                 FROM messages m
                 JOIN accounts a ON a.id = m.account_id
                 WHERE m.folder != 'trash'
                 ORDER BY m.date_ts DESC, m.id DESC
                 LIMIT 200",
            )?;
            let rows = m_stmt.query_map([], |row| {
                let provider_str: String = row.get(3)?;
                let folder_str: String = row.get(4)?;
                let to_addrs: String = row.get(15)?;
                Ok((
                    MessageSummary {
                        id: row.get(0)?,
                        account_id: row.get(1)?,
                        account_email: row.get(2)?,
                        provider: crate::mail::Provider::from_str(&provider_str),
                        folder: crate::mail::FolderKind::from_str(&folder_str),
                        from_name: row.get(5)?,
                        from_email: row.get(6)?,
                        subject: row.get(7)?,
                        preview: row.get(8)?,
                        date_iso: row.get(9)?,
                        date_ts: row.get(10)?,
                        is_read_local: row.get::<_, i64>(11)? != 0,
                        read_at_local: row.get(12)?,
                        replied_at_local: row.get(13)?,
                        attachments_count: row.get(14)?,
                    },
                    to_addrs,
                ))
            })?;

            for row in rows {
                let (msg, to_addrs) = row?;
                let from_l = msg.from_email.to_ascii_lowercase();
                let to_l = to_addrs.to_ascii_lowercase();
                let hit = match_patterns.iter().any(|pat| {
                    if let Some(suffix) = pat.strip_prefix('%') {
                        from_l.ends_with(suffix) || to_l.contains(suffix)
                    } else {
                        from_l == *pat || to_l.contains(pat.as_str())
                    }
                });
                if hit {
                    related_emails.push(msg);
                    if related_emails.len() >= 25 {
                        break;
                    }
                }
            }
        }

        Ok(MeetingDetail {
            summary,
            participants,
            consent,
            turns,
            questions,
            minutes,
            related_emails,
            notes,
            gaps: serde_json::from_str(&gaps_json).unwrap_or_default(),
        })
    }

    /// Exclusão por 1 clique (em transação): remove reunião, falas, perguntas, consentimento, participantes e ata.
    pub fn delete_meeting(&self, meeting_id: &str) -> PautaResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM meeting_participants WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute("DELETE FROM meeting_consents WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute("DELETE FROM meeting_turns WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute("DELETE FROM meeting_questions WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute("DELETE FROM meeting_minutes WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute("DELETE FROM meeting_notes WHERE meeting_id = ?1", params![meeting_id])?;
        tx.execute("DELETE FROM meetings WHERE id = ?1", params![meeting_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Retenção automática de 90 dias: apaga todas as reuniões com `expires_at <= now` e suas dependências.
    pub fn purge_expired_meetings_at(&self, now: DateTime<Utc>) -> PautaResult<usize> {
        let now_iso = now.to_rfc3339();
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let expired_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM meetings WHERE expires_at <= ?1",
            )?;
            let ids = stmt
                .query_map(params![now_iso], |r| r.get::<_, String>(0))?
                .filter_map(Result::ok)
                .collect();
            ids
        };

        for mid in &expired_ids {
            tx.execute("DELETE FROM meeting_participants WHERE meeting_id = ?1", params![mid])?;
            tx.execute("DELETE FROM meeting_consents WHERE meeting_id = ?1", params![mid])?;
            tx.execute("DELETE FROM meeting_turns WHERE meeting_id = ?1", params![mid])?;
            tx.execute("DELETE FROM meeting_questions WHERE meeting_id = ?1", params![mid])?;
            tx.execute("DELETE FROM meeting_minutes WHERE meeting_id = ?1", params![mid])?;
            tx.execute("DELETE FROM meeting_notes WHERE meeting_id = ?1", params![mid])?;
            tx.execute("DELETE FROM meetings WHERE id = ?1", params![mid])?;
        }

        tx.commit()?;
        Ok(expired_ids.len())
    }

    pub fn purge_expired_meetings(&self) -> PautaResult<usize> {
        self.purge_expired_meetings_at(Utc::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample_input(consent_confirmed: bool) -> CreateMeetingInput {
        CreateMeetingInput {
            title: "Transição CBS 2027".into(),
            client_name: "Cliente Exemplo Ltda".into(),
            platform: MeetingPlatform::Teams,
            mode: MeetingMode::Remota,
            scope: "Cláusula 7.2 e créditos de uso e consumo".into(),
            client_key: None,
            participants: vec![ParticipantInput {
                name: "Marina Lopes".into(),
                email: Some("marina@clienteexemplo.com.br".into()),
            }],
            consent_confirmed,
            consent_notice_text: LGPD_NOTICE_TEXT.into(),
        }
    }

    #[test]
    fn a_page_written_before_the_meeting_has_no_consent_until_it_is_recorded() {
        let db = Database::open_in_memory().unwrap();
        let page = db.create_meeting(&sample_input(false)).unwrap();
        assert!(!page.recorded);
        assert!(db.get_meeting_detail(&page.id).unwrap().consent.is_none());
        assert_eq!(db.close_orphan_meetings().unwrap(), 0, "página sem gravação não é reunião interrompida");
        assert!(db.begin_recording(&page.id, MeetingMode::Presencial, " ", Utc::now()).is_err());

        let start = Utc::now() + Duration::days(3);
        db.begin_recording(&page.id, MeetingMode::Presencial, LGPD_NOTICE_TEXT, start).unwrap();
        db.begin_recording(&page.id, MeetingMode::Presencial, "outro", start).unwrap();
        let d = db.get_meeting_detail(&page.id).unwrap();
        assert!(d.summary.recorded && d.consent.unwrap().notice_text == LGPD_NOTICE_TEXT);
        assert_eq!((d.summary.started_at.as_str(), d.summary.mode), (start.to_rfc3339().as_str(), MeetingMode::Presencial));
        assert_eq!(d.summary.expires_at, (start + Duration::days(DEFAULT_RETENTION_DAYS)).to_rfc3339());
        assert_eq!(db.close_orphan_meetings().unwrap(), 1);

        // Continuar gravando: volta a ficar aberta, com os intervalos guardados.
        db.reopen_meeting(&page.id).unwrap();
        db.set_meeting_gaps(&page.id, &[(1_000, 4_000)]).unwrap();
        let d = db.get_meeting_detail(&page.id).unwrap();
        assert!(d.summary.ended_at.is_none() && d.summary.end_reason.is_none());
        assert_eq!(d.gaps, vec![(1_000, 4_000)]);
    }

    #[test]
    fn recorded_meeting_keeps_the_lgpd_consent() {
        let db = Database::open_in_memory().unwrap();

        let created = db.create_meeting(&sample_input(true)).unwrap();
        let detail = db.get_meeting_detail(&created.id).unwrap();
        let consent = detail.consent.expect("consentimento deve ser persistido");
        assert!(consent.confirmed);
        assert_eq!(consent.notice_text, LGPD_NOTICE_TEXT);
        assert_eq!(detail.summary.client_key.as_deref(), Some("clienteexemplo.com.br"));
    }

    #[test]
    fn encrypts_turns_questions_answers_and_minutes_column_by_column() {
        let db = Database::open_in_memory().unwrap();
        let m = db.create_meeting(&sample_input(true)).unwrap();

        let turn_plain = "Fala confidencial sobre estoque de bebidas frias em 31/12/2026.";
        let q_plain = "Podemos apropriar 9,25% sobre todo o estoque?";
        let a_plain = "Somente nas hipóteses do art. 381 da LC 214/2025.";
        let min_plain = "Ata confidencial: revisar inventário até sexta.";

        db.append_meeting_turn(&m.id, TurnOrigin::Outros, "2026-12-11T14:05:00Z", turn_plain)
            .unwrap();
        db.append_meeting_question(
            &m.id,
            q_plain,
            "2026-12-11T14:06:00Z",
            QuestionState::Respondida,
            Some(a_plain),
            &[],
        )
        .unwrap();
        db.save_meeting_minutes(&m.id, min_plain, false).unwrap();

        // Confirma que os bytes brutos no SQLite NÃO contêm texto puro em nenhuma das 4 colunas.
        {
            let conn = db.lock().unwrap();
            let raw_turn: Vec<u8> = conn
                .query_row("SELECT text_enc FROM meeting_turns WHERE meeting_id = ?1", params![m.id], |r| r.get(0))
                .unwrap();
            assert!(!String::from_utf8_lossy(&raw_turn).contains("bebidas frias"));

            let (raw_q, raw_a): (Vec<u8>, Vec<u8>) = conn
                .query_row(
                    "SELECT excerpt_enc, answer_enc FROM meeting_questions WHERE meeting_id = ?1",
                    params![m.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert!(!String::from_utf8_lossy(&raw_q).contains("9,25%"));
            assert!(!String::from_utf8_lossy(&raw_a).contains("art. 381"));

            let raw_min: Vec<u8> = conn
                .query_row(
                    "SELECT draft_enc FROM meeting_minutes WHERE meeting_id = ?1",
                    params![m.id],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(!String::from_utf8_lossy(&raw_min).contains("inventário"));
        }

        // Leitura decifra tudo fielmente.
        let detail = db.get_meeting_detail(&m.id).unwrap();
        assert_eq!(detail.turns[0].text, turn_plain);
        assert_eq!(detail.questions[0].excerpt, q_plain);
        assert_eq!(detail.questions[0].answer.as_deref(), Some(a_plain));
        assert_eq!(detail.minutes.as_ref().unwrap().draft, min_plain);
    }

    #[test]
    fn purges_expired_meetings_after_90_days_with_fake_clock() {
        let db = Database::open_in_memory().unwrap();
        let day0 = Utc.with_ymd_and_hms(2026, 12, 11, 14, 0, 0).unwrap();
        let m_old = db.create_meeting_at(&sample_input(true), day0).unwrap();
        db.append_meeting_turn(&m_old.id, TurnOrigin::Outros, "2026-12-11T14:05:00Z", "Fala antiga")
            .unwrap();
        db.append_meeting_question(&m_old.id, "Pergunta antiga?", "2026-12-11T14:06:00Z", QuestionState::Pendente, None, &[])
            .unwrap();
        db.save_meeting_minutes(&m_old.id, "Ata antiga", false).unwrap();

        let day50 = day0 + Duration::days(50);
        let m_recent = db.create_meeting_at(&sample_input(true), day50).unwrap();

        // Aos 89 dias: nenhuma expirou.
        assert_eq!(db.purge_expired_meetings_at(day0 + Duration::days(89)).unwrap(), 0);
        assert_eq!(db.list_meetings(None, false).unwrap().len(), 2);

        // Aos 91 dias: a antiga e TODAS as dependências somem; a recente fica.
        assert_eq!(db.purge_expired_meetings_at(day0 + Duration::days(91)).unwrap(), 1);
        let remaining = db.list_meetings(None, false).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, m_recent.id);

        let conn = db.lock().unwrap();
        let orphan_turns: i64 = conn
            .query_row("SELECT COUNT(*) FROM meeting_turns WHERE meeting_id = ?1", params![m_old.id], |r| r.get(0))
            .unwrap();
        let orphan_qs: i64 = conn
            .query_row("SELECT COUNT(*) FROM meeting_questions WHERE meeting_id = ?1", params![m_old.id], |r| r.get(0))
            .unwrap();
        let orphan_consents: i64 = conn
            .query_row("SELECT COUNT(*) FROM meeting_consents WHERE meeting_id = ?1", params![m_old.id], |r| r.get(0))
            .unwrap();
        let orphan_min: i64 = conn
            .query_row("SELECT COUNT(*) FROM meeting_minutes WHERE meeting_id = ?1", params![m_old.id], |r| r.get(0))
            .unwrap();
        assert_eq!(orphan_turns + orphan_qs + orphan_consents + orphan_min, 0);
    }

    #[test]
    fn lgpd_notice_follows_the_engine_and_covers_audio_retention() {
        use crate::transcription::EngineKind;
        let local = lgpd_notice_text(EngineKind::Local);
        let cloud = lgpd_notice_text(EngineKind::Openai);
        assert!(!local.contains("OpenAI"), "motor local não envia áudio a ninguém");
        assert!(cloud.contains("OpenAI"));
        for t in [local, cloud] {
            assert!(t.contains("gravado cifrado neste computador"));
            assert!(t.contains("O áudio e a transcrição ficam guardados por 90 dias"));
        }
    }

    #[test]
    fn orphan_meeting_is_closed_as_interrupted_and_reason_is_kept() {
        let db = Database::open_in_memory().unwrap();
        let m = db
            .create_meeting(&CreateMeetingInput {
                title: "Órfã".into(),
                client_name: "Cliente".into(),
                platform: MeetingPlatform::Teams,
                mode: MeetingMode::Remota,
                scope: "".into(),
                client_key: None,
                participants: vec![],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap();
        assert_eq!(db.get_meeting_detail(&m.id).unwrap().summary.ended_at, None);
        assert_eq!(db.close_orphan_meetings().unwrap(), 1);
        let s = db.get_meeting_detail(&m.id).unwrap().summary;
        assert!(s.ended_at.is_some());
        assert!(s.end_reason.unwrap().contains("fechado durante a gravação"));
        assert_eq!(db.close_orphan_meetings().unwrap(), 0);

        db.finish_meeting_with_reason(&m.id, "2026-12-14T10:00:03Z", Some("sem créditos (insufficient_quota)")).unwrap();
        let listed = db.list_meetings(None, false).unwrap();
        assert_eq!(listed[0].end_reason.as_deref(), Some("sem créditos (insufficient_quota)"));
    }


    #[test]
    fn summary_says_when_the_minutes_were_approved() {
        let db = Database::open_in_memory().unwrap();
        let m = db.create_meeting(&sample_input(true)).unwrap();
        assert!(!db.list_meetings(None, false).unwrap()[0].minutes_approved);
        db.save_meeting_minutes(&m.id, "Ata", false).unwrap();
        assert!(!db.get_meeting_detail(&m.id).unwrap().summary.minutes_approved);
        db.save_meeting_minutes(&m.id, "Ata", true).unwrap();
        assert!(db.list_meetings(None, false).unwrap()[0].minutes_approved);
        assert!(db.get_meeting_detail(&m.id).unwrap().summary.minutes_approved);
    }

    /// Transcrição nova trocada com sucesso: a ata aprovada sobre o texto antigo volta a
    /// rascunho, com o texto dela intacto.
    #[test]
    fn new_transcript_sends_approved_minutes_back_to_draft() {
        let db = Database::open_in_memory().unwrap();
        let m = db.create_meeting(&sample_input(true)).unwrap();
        db.save_meeting_minutes(&m.id, "Ata revisada", true).unwrap();
        db.append_staged_turn(&m.id, TurnOrigin::Outros, "2026-12-14T15:00:00Z", "fala nova").unwrap();
        db.commit_staged_turns(&m.id).unwrap();
        let d = db.get_meeting_detail(&m.id).unwrap();
        assert!(!d.summary.minutes_approved, "a ata deixou de estar aprovada");
        assert_eq!(d.minutes.unwrap().draft, "Ata revisada");
    }
}
