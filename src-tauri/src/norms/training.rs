//! Treinamento tributário: exercícios derivados da base de normas, avaliação local por
//! conceitos e priorização das dificuldades. Lógica reescrita a partir do fluxo do
//! Diego Copilot (exercício, conceitos esperados, lacunas), sem copiar código.

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::meetings::signals::normalize_pt;

/// Exercício de treinamento.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrainingItem {
    pub id: String,
    pub norm_id: Option<String>,
    pub topic: String,
    pub question: String,
    pub reference_text: String,
    pub concepts: Vec<String>,
    pub is_builtin: bool,
    /// Lacunas da última tentativa (`None` quando nunca respondido).
    pub last_gaps: Option<i64>,
}

/// Resultado da avaliação local de uma resposta.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrainingEvaluation {
    pub item_id: String,
    pub matched: Vec<String>,
    pub missing: Vec<String>,
    pub total: usize,
    pub reference_text: String,
}

/// Exercício novo, criado pelo diretor a partir de um trecho da base.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewTrainingItem {
    pub norm_id: Option<String>,
    pub topic: String,
    pub question: String,
    pub reference_text: String,
    pub concepts: Vec<String>,
}

/// Compara a resposta com os conceitos esperados, ignorando acentos e caixa.
pub fn evaluate_answer_locally(answer: &str, concepts: &[String]) -> (Vec<String>, Vec<String>) {
    let norm_answer = normalize_pt(answer);
    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for concept in concepts {
        let c = normalize_pt(concept);
        if !c.is_empty() && norm_answer.contains(&c) {
            matched.push(concept.clone());
        } else {
            missing.push(concept.clone());
        }
    }
    (matched, missing)
}

/// Exercícios embutidos, cada um ligado a um trecho da base própria de exemplo.
/// A referência é o próprio trecho da norma: nada é inventado fora da base.
fn builtin_specs() -> Vec<NewTrainingItem> {
    vec![
        NewTrainingItem {
            norm_id: Some("norm-lc-214-2025".into()),
            topic: "Não cumulatividade".into(),
            question: "Em que condição o adquirente apropria crédito de CBS e IBS, e o que fica vedado?".into(),
            reference_text: "LC 214/2025, arts. 47 e 57".into(),
            concepts: vec!["credito".into(), "extincao dos debitos".into(), "uso e consumo pessoal".into()],
        },
        NewTrainingItem {
            norm_id: Some("norm-lc-214-2025".into()),
            topic: "Estoque de abertura".into(),
            question: "O contribuinte pode apurar crédito de CBS sobre o estoque existente na extinção do PIS e da Cofins?".into(),
            reference_text: "LC 214/2025, art. 381".into(),
            concepts: vec!["estoque".into(), "inventario".into(), "escrituracao".into()],
        },
        NewTrainingItem {
            norm_id: Some("norm-lc-214-2025".into()),
            topic: "Saldos de PIS/Cofins".into(),
            question: "O que acontece com os créditos de PIS e Cofins não utilizados até a extinção dessas contribuições?".into(),
            reference_text: "LC 214/2025, art. 378".into(),
            concepts: vec!["compensa".into(), "cbs".into(), "ressarcimento".into()],
        },
        NewTrainingItem {
            norm_id: Some("norm-ec-132-2023".into()),
            topic: "Cronograma da transição".into(),
            question: "Quais são as alíquotas de teste de 2026 e em que ano a CBS entra integralmente?".into(),
            reference_text: "ADCT, arts. 124 a 133 (EC 132/2023)".into(),
            concepts: vec!["0,9%".into(), "0,1%".into(), "2027".into()],
        },
    ]
}

fn concepts_to_json(concepts: &[String]) -> PautaResult<String> {
    serde_json::to_string(concepts).map_err(|e| PautaError::Internal(e.to_string()))
}

fn concepts_from_json(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

impl Database {
    /// Insere os exercícios embutidos uma única vez (só se ainda não houver nenhum embutido).
    pub fn seed_builtin_training(&self) -> PautaResult<usize> {
        let conn = self.lock()?;
        let existing: i64 = conn.query_row(
            "SELECT COUNT(*) FROM training_items WHERE is_builtin = 1",
            [],
            |r| r.get(0),
        )?;
        if existing > 0 {
            return Ok(0);
        }
        let now = Utc::now().to_rfc3339();
        let mut inserted = 0;
        for spec in builtin_specs() {
            // Só liga à norma se ela existir (evita violar a chave estrangeira).
            let norm_exists = match &spec.norm_id {
                Some(id) => conn
                    .query_row("SELECT 1 FROM norms WHERE id = ?1", params![id], |_| Ok(()))
                    .optional()?
                    .is_some(),
                None => false,
            };
            conn.execute(
                "INSERT INTO training_items
                    (id, norm_id, topic, question, reference_text, concepts_json, is_builtin, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
                params![
                    Uuid::new_v4().to_string(),
                    if norm_exists { spec.norm_id.clone() } else { None },
                    spec.topic,
                    spec.question,
                    spec.reference_text,
                    concepts_to_json(&spec.concepts)?,
                    now
                ],
            )?;
            inserted += 1;
        }
        Ok(inserted)
    }

    pub fn add_training_item(&self, item: &NewTrainingItem) -> PautaResult<String> {
        if item.question.trim().is_empty() || item.reference_text.trim().is_empty() {
            return Err(PautaError::Config(
                "Exercício precisa de pergunta e de referência na base.".into(),
            ));
        }
        let id = Uuid::new_v4().to_string();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO training_items
                (id, norm_id, topic, question, reference_text, concepts_json, is_builtin, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
            params![
                id,
                item.norm_id,
                item.topic,
                item.question,
                item.reference_text,
                concepts_to_json(&item.concepts)?,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(id)
    }

    /// Lista os exercícios com mais lacunas primeiro (prioriza as dificuldades);
    /// os nunca respondidos vêm logo depois dos que tiveram lacunas.
    pub fn list_training_items(&self) -> PautaResult<Vec<TrainingItem>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT t.id, t.norm_id, t.topic, t.question, t.reference_text, t.concepts_json, t.is_builtin,
                    (SELECT a.gaps_count FROM training_attempts a
                      WHERE a.item_id = t.id ORDER BY a.at_iso DESC LIMIT 1) AS last_gaps
             FROM training_items t",
        )?;
        let mut items: Vec<TrainingItem> = stmt
            .query_map([], |r| {
                Ok(TrainingItem {
                    id: r.get(0)?,
                    norm_id: r.get(1)?,
                    topic: r.get(2)?,
                    question: r.get(3)?,
                    reference_text: r.get(4)?,
                    concepts: concepts_from_json(&r.get::<_, String>(5)?),
                    is_builtin: r.get::<_, i64>(6)? != 0,
                    last_gaps: r.get(7)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        items.sort_by(|a, b| {
            let rank = |x: &TrainingItem| match x.last_gaps {
                Some(g) if g > 0 => (0, -g),
                None => (1, 0),
                Some(_) => (2, 0),
            };
            rank(a).cmp(&rank(b)).then_with(|| a.topic.cmp(&b.topic))
        });
        Ok(items)
    }

    /// Avalia localmente (sem custo, sem rede) e registra a tentativa.
    pub fn submit_training_answer(&self, item_id: &str, answer: &str) -> PautaResult<TrainingEvaluation> {
        let conn = self.lock()?;
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT concepts_json, reference_text FROM training_items WHERE id = ?1",
                params![item_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (concepts_json, reference_text) =
            row.ok_or_else(|| PautaError::NotFound("Exercício não encontrado.".into()))?;
        let concepts = concepts_from_json(&concepts_json);
        let (matched, missing) = evaluate_answer_locally(answer, &concepts);
        conn.execute(
            "INSERT INTO training_attempts (id, item_id, answer_text, matched, total, gaps_count, ai_feedback, at_iso)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7)",
            params![
                Uuid::new_v4().to_string(),
                item_id,
                answer,
                matched.len() as i64,
                concepts.len() as i64,
                missing.len() as i64,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(TrainingEvaluation {
            item_id: item_id.to_string(),
            total: concepts.len(),
            matched,
            missing,
            reference_text,
        })
    }

    /// Guarda o parecer da avaliação por IA (opcional, só após confirmação do diretor).
    pub fn save_training_ai_feedback(&self, item_id: &str, feedback: &str) -> PautaResult<()> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE training_attempts SET ai_feedback = ?1
             WHERE id = (SELECT id FROM training_attempts WHERE item_id = ?2 ORDER BY at_iso DESC LIMIT 1)",
            params![feedback, item_id],
        )?;
        if changed == 0 {
            return Err(PautaError::NotFound("Responda o exercício antes de pedir a avaliação por IA.".into()));
        }
        Ok(())
    }

    pub fn delete_training_item(&self, item_id: &str) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM training_items WHERE id = ?1 AND is_builtin = 0", params![item_id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_evaluation_ignores_accents_and_case() {
        let concepts = vec!["crédito".to_string(), "Extinção dos débitos".to_string(), "uso e consumo pessoal".to_string()];
        let (m, miss) = evaluate_answer_locally(
            "O CREDITO depende da extincao dos debitos da etapa anterior.",
            &concepts,
        );
        assert_eq!(m.len(), 2);
        assert_eq!(miss, vec!["uso e consumo pessoal".to_string()]);
    }

    #[test]
    fn builtin_items_reference_the_base_and_have_concepts() {
        for spec in builtin_specs() {
            assert!(spec.norm_id.is_some());
            assert!(!spec.concepts.is_empty());
            assert!(!spec.reference_text.is_empty());
        }
    }
}
