//! Gravações que ficaram sem transcrição (sem créditos, sem modelo local, app fechado): a
//! lista de reuniões as oferece de uma vez quando um motor volta a ficar disponível.

use std::path::Path;

use serde::Serialize;

use crate::audio::recording::has_recording;
use crate::db::Database;
use crate::error::PautaResult;
use crate::openai::realtime::is_permanent_failure;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingRecording {
    pub meeting_id: String,
    pub client_name: String,
    pub title: String,
    pub started_at: String,
}

/// Como terminou a última transcrição da gravação inteira de uma reunião.
struct LastTry {
    done: bool,
    open: bool,
    /// Não havia voz na gravação: tentar de novo não muda nada.
    no_voice: bool,
}

/// Reuniões encerradas, com gravação neste computador, sem nenhuma fala ou com o ao vivo
/// interrompido por chave ou créditos, e ainda não transcritas a partir da gravação.
pub fn pending_recordings(db: &Database, recordings: &Path, live_id: Option<&str>) -> PautaResult<Vec<PendingRecording>> {
    let mut out = Vec::new();
    for m in db.list_meetings(None, false)? {
        if m.ended_at.is_none() || live_id == Some(m.id.as_str()) {
            continue;
        }
        let cut = m.end_reason.as_deref().is_some_and(is_permanent_failure);
        if (m.turns_count > 0 && !cut) || !has_recording(recordings, &m.id) {
            continue;
        }
        if db.last_transcription(&m.id)?.is_some_and(|t| t.done || t.open || t.no_voice) {
            continue;
        }
        out.push(PendingRecording { meeting_id: m.id, client_name: m.client_name, title: m.title, started_at: m.started_at });
    }
    Ok(out)
}

impl Database {
    fn last_transcription(&self, meeting_id: &str) -> PautaResult<Option<LastTry>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .lock()?
            .query_row(
                "SELECT state, COALESCE(error, '') FROM jobs
                 WHERE kind = 'transcribe_recording' AND meeting_id = ?1 ORDER BY seq DESC LIMIT 1",
                rusqlite::params![meeting_id],
                |r| {
                    let (state, error): (String, String) = (r.get(0)?, r.get(1)?);
                    Ok(LastTry {
                        done: state == "done",
                        open: state == "queued" || state == "running",
                        no_voice: error.starts_with(crate::live::NO_VOICE_IN_RECORDING),
                    })
                },
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::recording::{meeting_dir, track_name, TrackWriter};
    use crate::meetings::{CreateMeetingInput, MeetingMode, MeetingPlatform, TurnOrigin, LGPD_NOTICE_TEXT};

    fn meeting(db: &Database, base: &Path, client: &str, reason: Option<&str>, recorded: bool) -> String {
        let id = db
            .create_meeting(&CreateMeetingInput {
                title: "Reunião".into(),
                client_name: client.into(),
                platform: MeetingPlatform::Teams,
                mode: MeetingMode::Remota,
                scope: "".into(),
                client_key: None,
                participants: vec![],
                consent_confirmed: true,
                consent_notice_text: LGPD_NOTICE_TEXT.into(),
            })
            .unwrap()
            .id;
        if recorded {
            let dir = meeting_dir(base, &id).join(track_name(TurnOrigin::Outros));
            let mut w = TrackWriter::create(dir).unwrap();
            w.push(0, &[1u8; 4800]).unwrap();
        }
        db.finish_meeting_with_reason(&id, "2026-12-15T17:42:34Z", reason).unwrap();
        id
    }

    fn pend(db: &Database, base: &Path) -> Vec<String> {
        pending_recordings(db, base, None).unwrap().into_iter().map(|p| p.client_name).collect()
    }

    #[test]
    fn lists_only_recordings_that_still_need_a_transcription() {
        let db = Database::open_in_memory().unwrap();
        let base = tempfile::tempdir().unwrap();
        let b = base.path();
        let silent = meeting(&db, b, "sem falas", None, true);
        meeting(&db, b, "sem gravação", None, false);
        let cut = meeting(&db, b, "cortada", Some("sem créditos (credit_balance_exhausted)"), true);
        db.append_meeting_turn(&cut, TurnOrigin::Outros, "2026-12-15T16:05:00Z", "bom dia").unwrap();
        let fine = meeting(&db, b, "normal", None, true);
        db.append_meeting_turn(&fine, TurnOrigin::Outros, "2026-12-15T16:05:00Z", "bom dia").unwrap();
        let mut got = pend(&db, b);
        got.sort();
        assert_eq!(got, vec!["cortada", "sem falas"]);
        assert_eq!(pending_recordings(&db, b, Some(&silent)).unwrap().len(), 1, "a que está gravando não entra");
    }

    #[test]
    fn last_attempt_decides_if_it_is_still_pending() {
        let db = std::sync::Arc::new(Database::open_in_memory().unwrap());
        let base = tempfile::tempdir().unwrap();
        let id = meeting(&db, base.path(), "c", None, true);
        let q = crate::jobs::JobQueue::new(db.clone(), |_| {}).unwrap();
        q.enqueue(crate::jobs::JobKind::TranscribeRecording, Some(&id), Some("whisper_cpu")).unwrap();
        let set = |state: &str, err: Option<&str>| {
            db.lock().unwrap().execute("UPDATE jobs SET state = ?1, error = ?2", rusqlite::params![state, err]).unwrap();
        };
        assert!(pend(&db, base.path()).is_empty(), "já está na fila");
        set("failed", Some("Configuração ausente ou inválida: o modelo ainda não foi baixado"));
        assert_eq!(pend(&db, base.path()).len(), 1, "falhou por falta do modelo: continua pendente");
        set("failed", Some(crate::live::NO_VOICE_IN_RECORDING));
        assert!(pend(&db, base.path()).is_empty(), "sem voz: nada a recuperar");
        set("done", None);
        assert!(pend(&db, base.path()).is_empty());
    }
}
