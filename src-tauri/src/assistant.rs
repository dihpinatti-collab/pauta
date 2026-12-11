//! Etapa 5: da fala do cliente à resposta sugerida com citação.
//!
//! Fluxo de cada fala final do canal "Outros":
//! 1. classificação local (sem custo): fala do diretor é sempre ignorada;
//! 2. deduplicação contra as perguntas recentes da mesma reunião;
//! 3. busca na base só entre normas válidas (conferidas, domínio oficial, revisão em
//!    até 120 dias, já vigentes);
//! 4. sem base válida, a pergunta fica pendente e NADA é enviado à OpenAI;
//! 5. com base, a IA responde só a partir dos trechos numerados; cada `[n]` citado é
//!    conferido contra o trecho. Sem citação conferida, a resposta é descartada.
//!
//! A resposta é sempre sugestão ("Não revisado"): o diretor decide o que dizer.

use std::future::Future;

use regex::Regex;

use crate::db::Database;
use crate::error::PautaResult;
use crate::meetings::signals::{classify_turn_local, is_repeated_question, QuestionSignal};
use crate::meetings::{MeetingQuestion, QuestionSource, QuestionState, TurnOrigin};
use crate::norms::{verify_cited_chunk, NormSearchHit};
use crate::openai::budget::UsageDelta;

pub const MAX_SOURCES: usize = 4;
pub const RECENT_WINDOW: usize = 12;

pub const ANSWER_INSTRUCTIONS: &str = "Você apoia um consultor tributário durante uma reunião com cliente. \
Responda em português do Brasil, em no máximo 4 frases curtas, só com base nos trechos numerados fornecidos. \
Cite cada afirmação com o número do trecho entre colchetes, por exemplo [1]. \
Se os trechos não bastarem para responder, diga exatamente: SEM BASE. \
Não invente artigos, prazos, alíquotas nem números que não estejam nos trechos.";

/// Resultado do processamento de uma fala.
#[derive(Debug, Clone, PartialEq)]
pub enum TurnOutcome {
    /// Não é pergunta (ou é fala do diretor).
    NotAQuestion,
    /// Pergunta repetida na mesma reunião.
    Duplicate,
    /// Pergunta registrada; `answered` indica se veio resposta com citação conferida.
    Question { question_id: String, answered: bool, cost_usd: f64 },
}

/// Monta o texto enviado à IA: pergunta + trechos numerados.
pub fn build_answer_input(question: &str, hits: &[NormSearchHit]) -> String {
    let mut s = format!("Pergunta do cliente: {question}\n\nTrechos da base legal:\n");
    for (i, h) in hits.iter().enumerate() {
        s.push_str(&format!("[{}] {} — {}\n{}\n\n", i + 1, h.title, h.locator, h.text));
    }
    s
}

/// Números `[n]` citados na resposta, sem repetição, na ordem em que aparecem.
pub fn cited_indexes(answer: &str) -> Vec<usize> {
    let re = Regex::new(r"\[(\d{1,2})\]").expect("regex fixa");
    let mut out = Vec::new();
    for c in re.captures_iter(answer) {
        if let Ok(n) = c[1].parse::<usize>() {
            if n >= 1 && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

fn source_from_hit(h: &NormSearchHit) -> QuestionSource {
    QuestionSource {
        norm_id: h.norm_id.clone(),
        title: h.title.clone(),
        locator: h.locator.clone(),
        excerpt: h.text.chars().take(600).collect(),
        source_url: h.source.clone(),
        reviewed: h.reviewed.clone(),
    }
}

/// Confere as citações; devolve as fontes conferidas (vazio = resposta descartada).
pub fn verified_sources(answer: &str, question: &str, hits: &[NormSearchHit]) -> Vec<QuestionSource> {
    if answer.trim().is_empty() || answer.to_uppercase().contains("SEM BASE") {
        return Vec::new();
    }
    let idx = cited_indexes(answer);
    // Qualquer citação fora da lista invalida a resposta inteira (número inventado).
    if idx.is_empty() || idx.iter().any(|n| *n > hits.len()) {
        return Vec::new();
    }
    idx.iter()
        .map(|n| &hits[n - 1])
        .filter(|h| h.is_valid_official && verify_cited_chunk(answer, question, &h.text))
        .map(source_from_hit)
        .collect()
}

/// Perguntas recentes da reunião, para não responder (nem pagar) duas vezes.
#[derive(Default)]
pub struct RecentQuestions {
    items: Vec<String>,
}

impl RecentQuestions {
    pub fn is_duplicate(&self, text: &str) -> bool {
        self.items.iter().any(|q| is_repeated_question(q, text))
    }
    pub fn push(&mut self, text: &str) {
        self.items.push(text.to_string());
        if self.items.len() > RECENT_WINDOW {
            self.items.remove(0);
        }
    }
}

/// Processa uma fala final. `answer` é a chamada paga (já protegida pelo teto e com o
/// custo registrado por quem a fornece); só é chamada quando há base válida.
pub async fn handle_final_turn<F, Fut>(
    db: &Database,
    recent: &mut RecentQuestions,
    meeting_id: &str,
    origin: TurnOrigin,
    text: &str,
    at_iso: &str,
    answer: F,
) -> PautaResult<TurnOutcome>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = PautaResult<(String, f64)>>,
{
    let signal = classify_turn_local(origin, text);
    if signal == QuestionSignal::Ignore {
        return Ok(TurnOutcome::NotAQuestion);
    }
    if recent.is_duplicate(text) {
        return Ok(TurnOutcome::Duplicate);
    }
    recent.push(text);

    // Possível pergunta (sem sinal forte): registra para o diretor, sem gastar.
    if signal == QuestionSignal::Ambiguous {
        let q = save(db, meeting_id, text, at_iso, None, &[])?;
        return Ok(TurnOutcome::Question { question_id: q.id, answered: false, cost_usd: 0.0 });
    }

    let hits = db.search_norms(text, None, None, MAX_SOURCES, true)?;
    if hits.is_empty() {
        let q = save(db, meeting_id, text, at_iso, None, &[])?;
        return Ok(TurnOutcome::Question { question_id: q.id, answered: false, cost_usd: 0.0 });
    }

    let (reply, cost) = match answer(build_answer_input(text, &hits)).await {
        Ok(r) => r,
        // Falha da API ou teto atingido: a pergunta fica registrada, sem resposta.
        Err(_) => {
            let q = save(db, meeting_id, text, at_iso, None, &[])?;
            return Ok(TurnOutcome::Question { question_id: q.id, answered: false, cost_usd: 0.0 });
        }
    };
    let sources = verified_sources(&reply, text, &hits);
    let answered = !sources.is_empty();
    let q = save(db, meeting_id, text, at_iso, answered.then_some(reply.as_str()), &sources)?;
    if cost > 0.0 {
        db.add_meeting_cost(meeting_id, cost)?;
    }
    Ok(TurnOutcome::Question { question_id: q.id, answered, cost_usd: cost })
}

fn save(
    db: &Database,
    meeting_id: &str,
    text: &str,
    at_iso: &str,
    answer: Option<&str>,
    sources: &[QuestionSource],
) -> PautaResult<MeetingQuestion> {
    db.append_meeting_question(meeting_id, text, at_iso, QuestionState::Pendente, answer, sources)
}

/// Adaptador de produção: chama a Responses API protegida pelo teto mensal.
pub async fn openai_answer(
    db: &Database,
    client: &crate::openai::OpenAiClient,
    input: String,
) -> PautaResult<(String, f64)> {
    crate::openai::guarded(db, || async {
        let a = client.respond(ANSWER_INSTRUCTIONS, &input, 400).await?;
        Ok::<_, crate::error::PautaError>((a.text, a.usage))
    })
    .await
}

/// Custo de áudio do canal, registrado ao fim de cada conexão Realtime.
pub fn record_audio_cost(db: &Database, meeting_id: &str, seconds: f64) -> PautaResult<f64> {
    let cost = db.record_api_usage(&UsageDelta { audio_seconds: seconds, ..Default::default() })?;
    db.add_meeting_cost(meeting_id, cost)?;
    Ok(cost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::CreateMeetingInput;
    use crate::norms::{NormChunkInput, NormState, SaveNormInput};

    fn db_with_valid_norm() -> (Database, String) {
        let db = Database::open_in_memory().unwrap();
        let today = chrono::Utc::now().date_naive().format("%Y-%m-%d").to_string();
        db.save_norm(&SaveNormInput {
            id: Some("n1".into()),
            title: "LC 214/2025".into(),
            subject: "Reforma".into(),
            source: "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm".into(),
            state: NormState::Conferida,
            published: "2025-01-16".into(),
            effective: "2025-01-16".into(),
            reviewed: today,
            chunks: vec![NormChunkInput {
                locator: "art. 381".into(),
                text: "O contribuinte pode apurar crédito relativo ao estoque de abertura de bens existentes na extinção do PIS e da Cofins, observado o inventário.".into(),
            }],
        })
        .unwrap();
        let m = db.create_meeting(&test_meeting()).unwrap();
        (db, m.id)
    }

    fn test_meeting() -> CreateMeetingInput {
        use crate::meetings::{MeetingMode, MeetingPlatform, ParticipantInput, LGPD_NOTICE_TEXT};
        CreateMeetingInput {
            title: "Cliente teste".into(),
            client_name: "Empresa".into(),
            platform: MeetingPlatform::Teams,
            mode: MeetingMode::Remota,
            scope: "Créditos na transição".into(),
            client_key: None,
            participants: vec![ParticipantInput { name: "Cliente".into(), email: Some("cliente@empresa.com.br".into()) }],
            consent_confirmed: true,
            consent_notice_text: LGPD_NOTICE_TEXT.into(),
        }
    }

    #[test]
    fn citations_are_parsed_and_invented_numbers_rejected() {
        assert_eq!(cited_indexes("Sim [1], e também [2][1]."), vec![1, 2]);
        let hit = NormSearchHit {
            norm_id: "n".into(), chunk_id: "c".into(), title: "t".into(), subject: "s".into(),
            source: "https://www.planalto.gov.br/x".into(), state: NormState::Conferida,
            published: "".into(), effective: "".into(), reviewed: "".into(), locator: "art. 1".into(),
            text: "crédito do estoque de abertura".into(), score: 1.0, is_valid_official: true,
        };
        assert!(verified_sources("Pode, há crédito do estoque [3].", "crédito do estoque?", &[hit.clone()]).is_empty());
        assert!(verified_sources("SEM BASE", "crédito do estoque?", &[hit.clone()]).is_empty());
        assert!(verified_sources("Pode haver crédito do estoque.", "crédito do estoque?", &[hit.clone()]).is_empty());
        assert_eq!(verified_sources("Pode, há crédito do estoque de abertura [1].", "crédito do estoque?", &[hit]).len(), 1);
    }

    #[tokio::test]
    async fn director_speech_and_duplicates_never_call_the_api() {
        let (db, mid) = db_with_valid_norm();
        let mut recent = RecentQuestions::default();
        let never = |_: String| async { panic!("não devia chamar a API") };
        let r = handle_final_turn(&db, &mut recent, &mid, TurnOrigin::Diretor, "Tem crédito do estoque de abertura?", "t", never).await.unwrap();
        assert_eq!(r, TurnOutcome::NotAQuestion);

        let ok = |_: String| async { Ok(("Sim, crédito do estoque de abertura com inventário [1].".to_string(), 0.01)) };
        let r = handle_final_turn(&db, &mut recent, &mid, TurnOrigin::Outros, "Tem crédito do estoque de abertura?", "t", ok).await.unwrap();
        assert!(matches!(r, TurnOutcome::Question { answered: true, .. }));

        let never = |_: String| async { panic!("não devia chamar a API") };
        let r = handle_final_turn(&db, &mut recent, &mid, TurnOrigin::Outros, "tem credito do estoque de abertura", "t", never).await.unwrap();
        assert_eq!(r, TurnOutcome::Duplicate);
    }

    #[tokio::test]
    async fn without_valid_base_question_stays_pending_and_free() {
        let db = Database::open_in_memory().unwrap();
        db.seed_own_sample_norms().unwrap(); // resumos pendentes: não valem como base
        let m = db.create_meeting(&test_meeting()).unwrap();
        let mut recent = RecentQuestions::default();
        let never = |_: String| async { panic!("sem base válida não pode chamar a API") };
        let r = handle_final_turn(&db, &mut recent, &m.id, TurnOrigin::Outros, "Tem crédito do estoque de abertura?", "t", never).await.unwrap();
        assert!(matches!(r, TurnOutcome::Question { answered: false, cost_usd, .. } if cost_usd == 0.0));
        let d = db.get_meeting_detail(&m.id).unwrap();
        assert_eq!(d.questions.len(), 1);
        assert!(d.questions[0].answer.is_none());
    }

    #[tokio::test]
    async fn uncited_answer_is_discarded() {
        let (db, mid) = db_with_valid_norm();
        let mut recent = RecentQuestions::default();
        let bad = |_: String| async { Ok(("Sim, pode, sem dúvida.".to_string(), 0.01)) };
        let r = handle_final_turn(&db, &mut recent, &mid, TurnOrigin::Outros, "Tem crédito do estoque de abertura?", "t", bad).await.unwrap();
        assert!(matches!(r, TurnOutcome::Question { answered: false, .. }));
        let d = db.get_meeting_detail(&mid).unwrap();
        assert!(d.questions[0].answer.is_none());
    }
}
