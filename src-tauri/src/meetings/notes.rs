//! Anotações do diretor na página da reunião.
//!
//! Um documento por reunião: a lista de blocos em JSON, cifrada como as falas. A página
//! inteira é salva de cada vez; a janelinha só acrescenta um bloco (`append_note`), para não
//! passar por cima do que está sendo digitado na página.

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::{MeetingQuestion, QuestionState};
use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::secrets::{protect_string, unprotect_string};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Text,
    Title,
    Item,
    Todo,
    /// Pergunta do cliente anotada à mão: também entra nas perguntas da reunião.
    Question,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteBlock {
    pub kind: NoteKind,
    pub text: String,
    /// Quando foi escrita, se a reunião estava gravando.
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub done: bool,
    /// A pergunta criada a partir deste bloco.
    #[serde(default)]
    pub question_id: Option<String>,
}

impl NoteBlock {
    /// O bloco como linha de texto (para o Claude, pelo MCP).
    pub fn line(&self) -> String {
        let t = self.text.trim();
        match self.kind {
            NoteKind::Text => t.to_string(),
            NoteKind::Title => format!("# {t}"),
            NoteKind::Item => format!("- {t}"),
            NoteKind::Todo => format!("- [{}] {t}", if self.done { "x" } else { " " }),
            NoteKind::Question => format!("Pergunta do cliente: {t}"),
        }
    }
}

pub(super) fn read(conn: &Connection, meeting_id: &str) -> PautaResult<Vec<NoteBlock>> {
    let raw: Option<Vec<u8>> = conn
        .query_row("SELECT body_enc FROM meeting_notes WHERE meeting_id = ?1", params![meeting_id], |r| r.get(0))
        .optional()?;
    match raw {
        None => Ok(Vec::new()),
        Some(b) => serde_json::from_str(&unprotect_string(&b)?)
            .map_err(|e| PautaError::Internal(format!("anotações ilegíveis: {e}"))),
    }
}

fn write(conn: &Connection, meeting_id: &str, blocks: &[NoteBlock]) -> PautaResult<()> {
    let json = serde_json::to_string(blocks).map_err(|e| PautaError::Internal(e.to_string()))?;
    conn.execute(
        "INSERT INTO meeting_notes (meeting_id, body_enc, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(meeting_id) DO UPDATE SET body_enc = excluded.body_enc, updated_at = excluded.updated_at",
        params![meeting_id, protect_string(&json)?, Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

impl Database {
    pub fn get_notes(&self, meeting_id: &str) -> PautaResult<Vec<NoteBlock>> {
        read(&*self.lock()?, meeting_id)
    }

    pub fn save_notes(&self, meeting_id: &str, blocks: &[NoteBlock]) -> PautaResult<()> {
        write(&*self.lock()?, meeting_id, blocks)
    }

    pub fn append_note(&self, meeting_id: &str, block: &NoteBlock) -> PautaResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut blocks = read(&tx, meeting_id)?;
        // A página termina numa linha vazia, pronta para escrever: a nota entra antes dela.
        while blocks.last().is_some_and(|b| b.text.trim().is_empty()) {
            blocks.pop();
        }
        blocks.push(block.clone());
        write(&tx, meeting_id, &blocks)?;
        tx.commit()?;
        Ok(())
    }

    /// Pergunta do cliente anotada à mão. Com `question_id`, só corrige o texto.
    pub fn save_noted_question(
        &self,
        meeting_id: &str,
        question_id: Option<&str>,
        text: &str,
        at_iso: &str,
    ) -> PautaResult<MeetingQuestion> {
        let text = text.trim();
        if text.is_empty() {
            return Err(PautaError::Config("A pergunta está vazia.".into()));
        }
        if let Some(id) = question_id {
            let n = self.lock()?.execute(
                "UPDATE meeting_questions SET excerpt_enc = ?1 WHERE id = ?2 AND meeting_id = ?3",
                params![protect_string(text)?, id, meeting_id],
            )?;
            if n > 0 {
                let d = self.get_meeting_detail(meeting_id)?;
                if let Some(q) = d.questions.into_iter().find(|q| q.id == id) {
                    return Ok(q);
                }
            }
        }
        self.append_meeting_question(meeting_id, text, at_iso, QuestionState::Pendente, None, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::{CreateMeetingInput, MeetingMode, MeetingPlatform};

    fn note(kind: NoteKind, text: &str) -> NoteBlock {
        NoteBlock { kind, text: text.into(), at: None, done: false, question_id: None }
    }

    fn page(db: &Database) -> String {
        db.create_meeting(&CreateMeetingInput {
            title: "".into(),
            client_name: "".into(),
            platform: MeetingPlatform::Teams,
            mode: MeetingMode::Remota,
            scope: "".into(),
            client_key: None,
            participants: vec![],
            consent_confirmed: false,
            consent_notice_text: "".into(),
        })
        .unwrap()
        .id
    }

    #[test]
    fn notes_are_kept_encrypted_and_leave_with_the_meeting() {
        let db = Database::open_in_memory().unwrap();
        let id = page(&db);
        assert!(db.get_notes(&id).unwrap().is_empty());
        let mut blocks = vec![note(NoteKind::Title, "Pontos"), note(NoteKind::Todo, "Enviar simulação"), note(NoteKind::Text, "")];
        blocks[1].done = true;
        blocks[1].at = Some("2026-12-16T14:02:00Z".into());
        db.save_notes(&id, &blocks).unwrap();
        assert_eq!(db.get_notes(&id).unwrap(), blocks);
        assert_eq!(db.get_meeting_detail(&id).unwrap().notes, blocks);
        assert_eq!(blocks[1].line(), "- [x] Enviar simulação");
        db.append_note(&id, &note(NoteKind::Text, "da janelinha")).unwrap();
        let now = db.get_notes(&id).unwrap();
        assert_eq!(now.len(), 3, "a linha vazia do fim dá lugar à nota: {now:?}");
        assert_eq!(now[2].text, "da janelinha");
        db.delete_meeting(&id).unwrap();
        let left: i64 = db.lock().unwrap().query_row("SELECT COUNT(*) FROM meeting_notes", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_noted_question_joins_the_pending_ones_and_can_be_corrected() {
        let db = Database::open_in_memory().unwrap();
        let id = page(&db);
        let q = db.save_noted_question(&id, None, " Qual o prazzo? ", "2026-12-16T14:02:00Z").unwrap();
        let same = db.save_noted_question(&id, Some(&q.id), "Qual o prazo?", "2026-12-16T14:03:00Z").unwrap();
        assert_eq!((same.id.as_str(), same.excerpt.as_str(), same.at_iso.as_str()), (q.id.as_str(), "Qual o prazo?", "2026-12-16T14:02:00Z"));
        let d = db.get_meeting_detail(&id).unwrap();
        assert_eq!((d.questions.len(), d.summary.pending_questions), (1, 1));
        assert!(db.save_noted_question(&id, None, "  ", "2026-12-16T14:02:00Z").is_err());
    }
}
