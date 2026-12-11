pub mod importers;
pub mod training;

use std::collections::{HashMap, HashSet};

use chrono::{NaiveDate, Utc};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use url::{Host, Url};
use uuid::Uuid;

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::meetings::signals::{extract_terms, normalize_pt};

pub const REVIEW_MAX_AGE_DAYS: i64 = 120;

/// Lista FECHADA de hosts oficiais permitidos (nunca aceitar `*.gov.br` genérico).
const ALLOWED_EXACT_HOSTS: &[&str] = &[
    "planalto.gov.br",
    "www.planalto.gov.br",
    "receita.fazenda.gov.br",
    "normas.receita.fazenda.gov.br",
    "in.gov.br",
    "www.in.gov.br",
    "senado.leg.br",
    "legis.senado.leg.br",
    "www25.senado.leg.br",
    "camara.leg.br",
    "www2.camara.leg.br",
    "stf.jus.br",
    "portal.stf.jus.br",
    "stj.jus.br",
];

/// Prefixos estritos aceitos sob `gov.br` ou `www.gov.br`.
const ALLOWED_GOVBR_PREFIXES: &[&str] = &[
    "/receitafederal/",
    "/sped/",
    "/fazenda/",
    "/pgfn/",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NormState {
    Conferida,
    Pendente,
    Revogada,
}

impl NormState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Conferida => "conferida",
            Self::Pendente => "pendente",
            Self::Revogada => "revogada",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "conferida" => Self::Conferida,
            "revogada" => Self::Revogada,
            _ => Self::Pendente,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormChunkInput {
    pub locator: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveNormInput {
    pub id: Option<String>,
    pub title: String,
    pub subject: String,
    pub source: String,
    pub state: NormState,
    pub published: String,
    pub effective: String,
    pub reviewed: String,
    pub chunks: Vec<NormChunkInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormSummary {
    pub id: String,
    pub title: String,
    pub subject: String,
    pub source: String,
    pub state: NormState,
    pub published: String,
    pub effective: String,
    pub reviewed: String,
    pub revision: i64,
    pub embedding_model: Option<String>,
    pub updated_at: String,
    pub chunks_count: i64,
    pub has_vectors: bool,
    pub is_valid_official: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormChunk {
    pub id: String,
    pub norm_id: String,
    pub seq: i64,
    pub locator: String,
    pub text: String,
    pub vector: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormDetail {
    pub summary: NormSummary,
    pub chunks: Vec<NormChunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormSearchHit {
    pub norm_id: String,
    pub chunk_id: String,
    pub title: String,
    pub subject: String,
    pub source: String,
    pub state: NormState,
    pub published: String,
    pub effective: String,
    pub reviewed: String,
    pub locator: String,
    pub text: String,
    pub score: f64,
    pub is_valid_official: bool,
}

/// Valida se a URL pertence à lista FECHADA de fontes oficiais HTTPS.
/// Rejeita `http://`, userinfo (`user@host`), IPs, spoofing de domínio e qualquer `*.gov.br` arbitrário.
pub fn is_official_source_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\\') {
        return false;
    }
    let parsed = match Url::parse(trimmed) {
        Ok(u) => u,
        Err(_) => return false,
    };

    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }

    let host = match parsed.host() {
        Some(Host::Domain(domain)) => domain.to_ascii_lowercase(),
        _ => return false,
    };

    if ALLOWED_EXACT_HOSTS.contains(&host.as_str()) {
        return true;
    }

    if host == "gov.br" || host == "www.gov.br" {
        let path_lower = parsed.path().to_ascii_lowercase();
        if path_lower.contains("%2e%2e") {
            return false;
        }
        return ALLOWED_GOVBR_PREFIXES
            .iter()
            .any(|prefix| path_lower.starts_with(prefix));
    }

    false
}

/// Verifica se uma norma pode sustentar resposta ao vivo:
/// - estado `Conferida`;
/// - URL na lista fechada oficial;
/// - `reviewed` em `YYYY-MM-DD` dentro dos últimos 120 dias (`0..=120`);
/// - `effective` vazio ou data `YYYY-MM-DD` menor ou igual a `today`.
pub fn is_valid_official_norm(
    state: NormState,
    source: &str,
    reviewed: &str,
    effective: &str,
    today: NaiveDate,
) -> bool {
    if state != NormState::Conferida {
        return false;
    }
    if !is_official_source_url(source) {
        return false;
    }

    let reviewed_date = match NaiveDate::parse_from_str(reviewed.trim(), "%Y-%m-%d") {
        Ok(d) => d,
        Err(_) => return false,
    };
    let age_days = (today - reviewed_date).num_days();
    if !(0..=REVIEW_MAX_AGE_DAYS).contains(&age_days) {
        return false;
    }

    let eff_trimmed = effective.trim();
    if !eff_trimmed.is_empty() {
        let eff_date = match NaiveDate::parse_from_str(eff_trimmed, "%Y-%m-%d") {
            Ok(d) => d,
            Err(_) => return false,
        };
        if eff_date > today {
            return false;
        }
    }

    true
}

/// Verifica aderência real do trecho citado à pergunta e/ou resposta.
/// Não basta o marcador `[n]`: exige trecho não vazio com sobreposição substantiva
/// (`>= 1` termo significativo da pergunta OU `>= 2` termos significativos da resposta).
pub fn verify_cited_chunk(answer_text: &str, question: &str, chunk_text: &str) -> bool {
    if chunk_text.trim().is_empty() {
        return false;
    }
    let chunk_terms: HashSet<String> = extract_terms(chunk_text).into_iter().collect();
    if chunk_terms.is_empty() {
        return false;
    }

    let question_terms: HashSet<String> = extract_terms(question).into_iter().collect();
    let answer_terms: HashSet<String> = extract_terms(answer_text).into_iter().collect();

    let question_overlap = question_terms.intersection(&chunk_terms).count();
    if question_overlap >= 1 {
        return true;
    }

    let answer_overlap = answer_terms.intersection(&chunk_terms).count();
    answer_overlap >= 2
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom <= f64::EPSILON {
        0.0
    } else {
        (dot / denom).clamp(0.0, 1.0)
    }
}

fn lexical_score(
    query_norm: &str,
    query_terms: &[String],
    title: &str,
    subject: &str,
    locator: &str,
    text: &str,
) -> f64 {
    if query_terms.is_empty() {
        return 0.0;
    }
    let body_terms: HashSet<String> = extract_terms(text).into_iter().collect();
    let meta_terms: HashSet<String> = extract_terms(&format!("{title} {subject} {locator}"))
        .into_iter()
        .collect();

    let mut matched_body = 0usize;
    let mut matched_meta = 0usize;
    for term in query_terms {
        let in_body = body_terms.contains(term);
        let in_meta = meta_terms.contains(term);
        if in_body {
            matched_body += 1;
        }
        if in_meta {
            matched_meta += 1;
        }
    }

    let combined_hits = query_terms
        .iter()
        .filter(|t| body_terms.contains(*t) || meta_terms.contains(*t))
        .count();
    if combined_hits == 0 {
        return 0.0;
    }

    let total = query_terms.len() as f64;
    let coverage = combined_hits as f64 / total;
    let body_ratio = matched_body as f64 / total;
    let meta_bonus = (matched_meta as f64 / total) * 0.15;

    let phrase_bonus = if query_norm.len() >= 6 && normalize_pt(text).contains(query_norm) {
        0.15
    } else {
        0.0
    };

    (0.60 * coverage + 0.25 * body_ratio + meta_bonus + phrase_bonus).min(1.0)
}

impl Database {
    /// Popula base inicial PRÓPRIA do Pauta com 3 normas reais da Reforma Tributária,
    /// somente se a tabela `norms` estiver vazia. Os trechos são resumos (não o texto
    /// literal), por isso entram como `Pendente`: só viram fonte oficial depois que o
    /// diretor conferir o texto na fonte e marcar como conferida.
    pub fn seed_own_sample_norms(&self) -> PautaResult<usize> {
        let existing: i64 = {
            let conn = self.lock()?;
            conn.query_row("SELECT COUNT(*) FROM norms", [], |r| r.get(0))?
        };
        if existing > 0 {
            return Ok(0);
        }

                let samples = vec![
            SaveNormInput {
                id: Some("norm-lc-214-2025".into()),
                title: "LC 214/2025 — Institui o IBS, a CBS e o Imposto Seletivo".into(),
                subject: "Reforma Tributária — LC 214/2025".into(),
                source: "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm".into(),
                state: NormState::Pendente,
                published: "2025-01-16".into(),
                effective: "2025-01-16".into(),
                reviewed: String::new(),
                chunks: vec![
                    NormChunkInput {
                        locator: "arts. 47 e 57".into(),
                        text: "A CBS e o IBS adotam a não cumulatividade plena: o contribuinte sujeito ao regime regular pode apropriar créditos sobre operações em que seja adquirente de bens ou serviços, condicionada a apropriação à extinção dos débitos relativos à etapa anterior. Fica vedado o aproveitamento de créditos referentes a bens e serviços de uso e consumo pessoal, conforme rol legal do art. 57.".into(),
                    },
                    NormChunkInput {
                        locator: "art. 381".into(),
                        text: "Na transição para a CBS, o contribuinte pode apurar crédito relativo ao estoque de abertura de bens novos existentes na data de extinção do PIS e da Cofins, observados os requisitos de inventário, escrituração fiscal e regime de tributação anterior do bem em estoque.".into(),
                    },
                    NormChunkInput {
                        locator: "art. 378".into(),
                        text: "Os créditos de PIS e Cofins regularmente apurados e não utilizados até a extinção dessas contribuições permanecem aproveitáveis, podendo ser compensados com débitos da CBS ou objeto de ressarcimento e compensação com demais tributos federais quando originalmente ressarcíveis, respeitado o prazo legal em curso.".into(),
                    },
                    NormChunkInput {
                        locator: "arts. 39 e 40".into(),
                        text: "O contribuinte que apurar saldo credor de CBS ou IBS ao fim do período de apuração pode solicitar ressarcimento integral ou parcial. A administração tributária observa prazos legais diferenciados para apreciação do pedido, mais céleres para créditos vinculados a ativo imobilizado, exportações ou contribuintes enquadrados em programas de conformidade.".into(),
                    },
                ],
            },
            SaveNormInput {
                id: Some("norm-ec-132-2023".into()),
                title: "EC 132/2023 — Emenda Constitucional da Reforma Tributária".into(),
                subject: "Reforma Tributária — EC 132/2023".into(),
                source: "https://www.planalto.gov.br/ccivil_03/constituicao/emendas/emc/emc132.htm".into(),
                state: NormState::Pendente,
                published: "2023-12-20".into(),
                effective: "2023-12-20".into(),
                reviewed: String::new(),
                chunks: vec![
                    NormChunkInput {
                        locator: "CF/88 arts. 156-A e 195, V".into(),
                        text: "A EC 132/2023 estabelece o modelo de IVA Dual composto pelo Imposto sobre Bens e Serviços (IBS), de competência compartilhada entre Estados, Distrito Federal e Municípios, e pela Contribuição sobre Bens e Serviços (CBS), de competência da União, ambos com incidência ampla, cobrança por fora, legislação uniforme e princípio do destino.".into(),
                    },
                    NormChunkInput {
                        locator: "CF/88 art. 153, VIII".into(),
                        text: "Fica instituído o Imposto Seletivo de competência federal sobre produção, extração, comercialização ou importação de bens e serviços prejudiciais à saúde ou ao meio ambiente. O Imposto Seletivo não incide sobre exportações nem sobre operações com energia elétrica e telecomunicações.".into(),
                    },
                    NormChunkInput {
                        locator: "ADCT arts. 124 a 133".into(),
                        text: "O cronograma constitucional de transição da Reforma Tributária ocorre entre 2026 e 2033: em 2026 vigoram alíquotas de teste de 0,9% para CBS e 0,1% para IBS compensáveis; em 2027 a CBS entra em vigor integralmente com extinção do PIS e da Cofins; entre 2029 e 2032 há redução escalonada de ICMS e ISS com elevação proporcional do IBS; em 2033 o sistema novo passa a vigorar integralmente.".into(),
                    },
                ],
            },
            SaveNormInput {
                id: Some("norm-rfb-orientacoes-rtc".into()),
                title: "Receita Federal — Orientações Tributárias sobre Conformidade e Transição RTC".into(),
                subject: "Reforma Tributária — Conformidade e Escrituração RFB".into(),
                source: "https://www.gov.br/receitafederal/pt-br/assuntos/orientacao-tributaria".into(),
                state: NormState::Pendente,
                published: "2025-06-01".into(),
                effective: "2025-06-01".into(),
                reviewed: String::new(),
                chunks: vec![
                    NormChunkInput {
                        locator: "Escrituração EFD-Contribuições e PER/DCOMP".into(),
                        text: "A manutenção da escrituração regular na EFD-Contribuições, a correta classificação fiscal por NCM e CST e a conciliação documental de notas fiscais são essenciais para resguardar saldos credores de PIS e Cofins e evitar glosas em pedidos de compensação e ressarcimento via PER/DCOMP durante a transição para a CBS.".into(),
                    },
                    NormChunkInput {
                        locator: "Apuração Assistida e Split Payment".into(),
                        text: "A apuração assistida da CBS e do IBS integra documentos fiscais eletrônicos e liquidação financeira segmentada (split payment), exigindo revisão de cadastros, contratos de fornecimento e projeção de capital de giro pelas empresas contribuintes.".into(),
                    },
                ],
            },
        ];

        let mut inserted = 0usize;
        for sample in &samples {
            self.save_norm(sample)?;
            inserted += 1;
        }
        Ok(inserted)
    }

    pub fn list_norms(&self) -> PautaResult<Vec<NormSummary>> {
        self.list_norms_at(Utc::now().date_naive())
    }

    pub fn list_norms_at(&self, today: NaiveDate) -> PautaResult<Vec<NormSummary>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT
                n.id, n.title, n.subject, n.source, n.state,
                n.published, n.effective, n.reviewed, n.revision,
                n.embedding_model, n.updated_at,
                (SELECT COUNT(*) FROM norm_chunks c WHERE c.norm_id = n.id) AS chunks_c,
                (SELECT COUNT(*) FROM norm_chunks c WHERE c.norm_id = n.id AND c.vector_json IS NOT NULL) AS vec_c
             FROM norms n
             ORDER BY n.subject ASC, n.title ASC",
        )?;

        let rows = stmt.query_map([], |r| {
            let state_s: String = r.get(4)?;
            let state = NormState::from_str(&state_s);
            let source: String = r.get(3)?;
            let effective: String = r.get(6)?;
            let reviewed: String = r.get(7)?;
            let chunks_count: i64 = r.get(11)?;
            let vec_count: i64 = r.get(12)?;
            let valid = is_valid_official_norm(state, &source, &reviewed, &effective, today);
            Ok(NormSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                subject: r.get(2)?,
                source,
                state,
                published: r.get(5)?,
                effective,
                reviewed,
                revision: r.get(8)?,
                embedding_model: r.get(9)?,
                updated_at: r.get(10)?,
                chunks_count,
                has_vectors: chunks_count > 0 && vec_count == chunks_count,
                is_valid_official: valid,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_norm_detail(&self, norm_id: &str) -> PautaResult<NormDetail> {
        self.get_norm_detail_at(norm_id, Utc::now().date_naive())
    }

    pub fn get_norm_detail_at(&self, norm_id: &str, today: NaiveDate) -> PautaResult<NormDetail> {
        let conn = self.lock()?;
        let summary = conn
            .query_row(
                "SELECT
                    n.id, n.title, n.subject, n.source, n.state,
                    n.published, n.effective, n.reviewed, n.revision,
                    n.embedding_model, n.updated_at,
                    (SELECT COUNT(*) FROM norm_chunks c WHERE c.norm_id = n.id),
                    (SELECT COUNT(*) FROM norm_chunks c WHERE c.norm_id = n.id AND c.vector_json IS NOT NULL)
                 FROM norms n
                 WHERE n.id = ?1",
                params![norm_id],
                |r| {
                    let state_s: String = r.get(4)?;
                    let state = NormState::from_str(&state_s);
                    let source: String = r.get(3)?;
                    let effective: String = r.get(6)?;
                    let reviewed: String = r.get(7)?;
                    let chunks_count: i64 = r.get(11)?;
                    let vec_count: i64 = r.get(12)?;
                    let valid = is_valid_official_norm(state, &source, &reviewed, &effective, today);
                    Ok(NormSummary {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        subject: r.get(2)?,
                        source,
                        state,
                        published: r.get(5)?,
                        effective,
                        reviewed,
                        revision: r.get(8)?,
                        embedding_model: r.get(9)?,
                        updated_at: r.get(10)?,
                        chunks_count,
                        has_vectors: chunks_count > 0 && vec_count == chunks_count,
                        is_valid_official: valid,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| PautaError::NotFound("Norma não encontrada.".into()))?;

        let mut stmt = conn.prepare(
            "SELECT id, norm_id, seq, locator, text, vector_json
             FROM norm_chunks
             WHERE norm_id = ?1
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![norm_id], |r| {
            let vec_json: Option<String> = r.get(5)?;
            let vector = vec_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Vec<f32>>(raw).ok());
            Ok(NormChunk {
                id: r.get(0)?,
                norm_id: r.get(1)?,
                seq: r.get(2)?,
                locator: r.get(3)?,
                text: r.get(4)?,
                vector,
            })
        })?;

        let mut chunks = Vec::new();
        for row in rows {
            chunks.push(row?);
        }

        Ok(NormDetail { summary, chunks })
    }

    pub fn save_norm(&self, input: &SaveNormInput) -> PautaResult<NormDetail> {
        let title = input.title.trim();
        let subject = input.subject.trim();
        let source = input.source.trim();

        if title.is_empty() {
            return Err(PautaError::Config("Título da norma não pode estar vazio.".into()));
        }
        if subject.is_empty() {
            return Err(PautaError::Config("Assunto da norma não pode estar vazio.".into()));
        }
        if source.is_empty() {
            return Err(PautaError::Config("Procedência/URL da norma não pode estar vazia.".into()));
        }

        let clean_chunks: Vec<(String, String)> = input
            .chunks
            .iter()
            .filter_map(|c| {
                let text = c.text.trim();
                if text.is_empty() {
                    None
                } else {
                    let loc = c.locator.trim();
                    Some((
                        if loc.is_empty() { "Trecho".to_string() } else { loc.to_string() },
                        text.to_string(),
                    ))
                }
            })
            .collect();

        if clean_chunks.is_empty() {
            return Err(PautaError::Config(
                "A norma precisa conter ao menos um trecho de texto.".into(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        let norm_id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        {
            let mut conn = self.lock()?;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

            let existing_rev: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM norms WHERE id = ?1",
                    params![norm_id],
                    |r| r.get(0),
                )
                .optional()?;

            if let Some(rev) = existing_rev {
                tx.execute(
                    "UPDATE norms
                     SET title = ?1,
                         subject = ?2,
                         source = ?3,
                         state = ?4,
                         published = ?5,
                         effective = ?6,
                         reviewed = ?7,
                         revision = ?8,
                         embedding_model = NULL,
                         updated_at = ?9
                     WHERE id = ?10",
                    params![
                        title,
                        subject,
                        source,
                        input.state.as_str(),
                        input.published.trim(),
                        input.effective.trim(),
                        input.reviewed.trim(),
                        rev + 1,
                        now,
                        norm_id,
                    ],
                )?;
                tx.execute("DELETE FROM norm_chunks WHERE norm_id = ?1", params![norm_id])?;
            } else {
                tx.execute(
                    "INSERT INTO norms (
                        id, title, subject, source, state,
                        published, effective, reviewed, revision,
                        embedding_model, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, NULL, ?9)",
                    params![
                        norm_id,
                        title,
                        subject,
                        source,
                        input.state.as_str(),
                        input.published.trim(),
                        input.effective.trim(),
                        input.reviewed.trim(),
                        now,
                    ],
                )?;
            }

            for (idx, (locator, text)) in clean_chunks.iter().enumerate() {
                let chunk_id = format!("{}-c{}", norm_id, idx + 1);
                tx.execute(
                    "INSERT INTO norm_chunks (id, norm_id, seq, locator, text, vector_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
                    params![chunk_id, norm_id, (idx + 1) as i64, locator, text],
                )?;
            }

            tx.commit()?;
        }

        self.get_norm_detail(&norm_id)
    }

    pub fn update_norm_vectors(
        &self,
        norm_id: &str,
        embed_model: &str,
        chunk_vectors: &[(String, Vec<f32>)],
    ) -> PautaResult<()> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let updated = tx.execute(
            "UPDATE norms SET embedding_model = ?1, updated_at = ?2 WHERE id = ?3",
            params![embed_model.trim(), now, norm_id],
        )?;
        if updated == 0 {
            return Err(PautaError::NotFound("Norma não encontrada para atualizar vetores.".into()));
        }

        let by_id: HashMap<&str, &Vec<f32>> = chunk_vectors
            .iter()
            .map(|(id, v)| (id.as_str(), v))
            .collect();

        for (chunk_id, vec) in by_id {
            let json = serde_json::to_string(vec)
                .map_err(|e| PautaError::Internal(format!("Falha ao serializar vetor: {e}")))?;
            tx.execute(
                "UPDATE norm_chunks SET vector_json = ?1 WHERE id = ?2 AND norm_id = ?3",
                params![json, chunk_id, norm_id],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn delete_norm(&self, norm_id: &str) -> PautaResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM norm_chunks WHERE norm_id = ?1", params![norm_id])?;
        let deleted = tx.execute("DELETE FROM norms WHERE id = ?1", params![norm_id])?;
        tx.commit()?;
        if deleted == 0 {
            return Err(PautaError::NotFound("Norma não encontrada.".into()));
        }
        Ok(())
    }

    /// Busca híbrida (léxica + similaridade de cosseno quando vetores estiverem disponíveis).
    pub fn search_norms(
        &self,
        query: &str,
        query_vec: Option<&[f32]>,
        embed_model: Option<&str>,
        limit: usize,
        only_valid_official: bool,
    ) -> PautaResult<Vec<NormSearchHit>> {
        self.search_norms_at(
            query,
            query_vec,
            embed_model,
            limit,
            only_valid_official,
            Utc::now().date_naive(),
        )
    }

    pub fn search_norms_at(
        &self,
        query: &str,
        query_vec: Option<&[f32]>,
        embed_model: Option<&str>,
        limit: usize,
        only_valid_official: bool,
        today: NaiveDate,
    ) -> PautaResult<Vec<NormSearchHit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let query_norm = normalize_pt(query);
        let query_terms = extract_terms(query);
        if query_terms.is_empty() && query_vec.is_none() {
            return Ok(Vec::new());
        }

        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT
                n.id, c.id, n.title, n.subject, n.source, n.state,
                n.published, n.effective, n.reviewed, n.embedding_model,
                c.locator, c.text, c.vector_json
             FROM norm_chunks c
             JOIN norms n ON n.id = c.norm_id
             ORDER BY n.id ASC, c.seq ASC",
        )?;

        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, Option<String>>(12)?,
            ))
        })?;

        let mut hits = Vec::new();
        for row in rows {
            let (
                norm_id,
                chunk_id,
                title,
                subject,
                source,
                state_s,
                published,
                effective,
                reviewed,
                norm_embed_model,
                locator,
                text,
                vec_json,
            ) = row?;

            let state = NormState::from_str(&state_s);
            let valid = is_valid_official_norm(state, &source, &reviewed, &effective, today);
            if only_valid_official && !valid {
                continue;
            }

            let lex = lexical_score(&query_norm, &query_terms, &title, &subject, &locator, &text);
            let vec_score = match (query_vec, vec_json.as_deref()) {
                (Some(qv), Some(raw_vec)) => {
                    let model_ok = match embed_model {
                        Some(req_model) => norm_embed_model.as_deref() == Some(req_model),
                        None => true,
                    };
                    if model_ok {
                        serde_json::from_str::<Vec<f32>>(raw_vec)
                            .ok()
                            .map(|cv| cosine_similarity(qv, &cv))
                    } else {
                        None
                    }
                }
                _ => None,
            };

            let score = match vec_score {
                Some(vs) if !query_terms.is_empty() => 0.55 * vs + 0.45 * lex,
                Some(vs) => vs,
                None => lex,
            };

            if score <= 0.0 {
                continue;
            }

            hits.push(NormSearchHit {
                norm_id,
                chunk_id,
                title,
                subject,
                source,
                state,
                published,
                effective,
                reviewed,
                locator,
                text,
                score,
                is_valid_official: valid,
            });
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.norm_id.cmp(&b.norm_id))
                .then_with(|| a.chunk_id.cmp(&b.chunk_id))
        });
        hits.truncate(limit);
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_source_allowlist_rejects_wildcard_govbr_and_spoofing() {
        // Permitidos
        assert!(is_official_source_url(
            "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm"
        ));
        assert!(is_official_source_url(
            "https://planalto.gov.br/ccivil_03/constituicao/emendas/emc/emc132.htm"
        ));
        assert!(is_official_source_url(
            "https://normas.receita.fazenda.gov.br/sijut2consulta/link.action?idAto=1"
        ));
        assert!(is_official_source_url(
            "https://www.gov.br/receitafederal/pt-br/assuntos/orientacao-tributaria"
        ));
        assert!(is_official_source_url("https://gov.br/sped/pt-br/manual"));
        assert!(is_official_source_url("https://www.gov.br/fazenda/pt-br/reforma"));
        assert!(is_official_source_url("https://www.gov.br/pgfn/pt-br/pareceres"));
        assert!(is_official_source_url("https://stf.jus.br/portal/jurisprudencia"));

        // Rejeitados: *.gov.br genérico, caminhos não listados em gov.br, HTTP, userinfo e spoofing
        assert!(!is_official_source_url("https://prefeitura-x.gov.br/lei"));
        assert!(!is_official_source_url("https://blog.gov.br/artigo"));
        assert!(!is_official_source_url("https://www.gov.br/turismo/pt-br/noticias"));
        assert!(!is_official_source_url(
            "https://www.gov.br/receitafederal/../turismo/pt-br/noticias"
        ));
        assert!(!is_official_source_url(
            "http://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm"
        ));
        assert!(!is_official_source_url(
            "https://planalto.gov.br.evil.com/ccivil_03/leis/lcp/lcp214.htm"
        ));
        assert!(!is_official_source_url(
            "https://planalto.gov.br@evil.com/leis"
        ));
        assert!(!is_official_source_url("https://127.0.0.1/receitafederal/"));
    }

    #[test]
    fn enforces_120_day_review_window_and_effective_date() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let src = "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm";

        // Conferida hoje e vigente
        assert!(is_valid_official_norm(
            NormState::Conferida,
            src,
            "2026-12-11",
            "2025-01-16",
            today
        ));
        // Exatamente 120 dias atrás -> ainda válida
        assert!(is_valid_official_norm(
            NormState::Conferida,
            src,
            "2026-08-13",
            "",
            today
        ));
        // 121 dias atrás -> expirada
        assert!(!is_valid_official_norm(
            NormState::Conferida,
            src,
            "2026-08-12",
            "2025-01-16",
            today
        ));
        // Data de conferência no futuro -> inválida
        assert!(!is_valid_official_norm(
            NormState::Conferida,
            src,
            "2026-12-12",
            "2025-01-16",
            today
        ));
        // Vigência futura -> ainda não vigente
        assert!(!is_valid_official_norm(
            NormState::Conferida,
            src,
            "2026-12-11",
            "2027-01-01",
            today
        ));
        // Estado pendente ou revogada -> inválida
        assert!(!is_valid_official_norm(
            NormState::Pendente,
            src,
            "2026-12-11",
            "2025-01-16",
            today
        ));
        assert!(!is_valid_official_norm(
            NormState::Revogada,
            src,
            "2026-12-11",
            "2025-01-16",
            today
        ));
    }

    #[test]
    fn verify_cited_chunk_rejects_unrelated_citation_marker() {
        let unrelated_chunk =
            "O Imposto Seletivo incide sobre bens prejudiciais à saúde e ao meio ambiente.";
        let question = "Qual o prazo de prescrição do ressarcimento de PIS e Cofins?";
        let fake_answer = "O prazo é de cinco anos conforme [1].";

        assert!(
            !verify_cited_chunk(fake_answer, question, unrelated_chunk),
            "Marcador [1] não pode validar trecho sem aderência ao assunto"
        );

        let related_chunk = "Os créditos de PIS e Cofins não utilizados permanecem aproveitáveis para compensação com CBS ou ressarcimento, respeitado o prazo legal.";
        assert!(verify_cited_chunk(fake_answer, question, related_chunk));
    }

    #[test]
    fn seeds_three_own_official_norms_and_supports_crud_and_hybrid_search() {
        let db = Database::open_in_memory().unwrap();
        let seeded = db.seed_own_sample_norms().unwrap();
        assert_eq!(seeded, 3);
        // Idempotente quando já há normas
        assert_eq!(db.seed_own_sample_norms().unwrap(), 0);

        let norms = db.list_norms().unwrap();
        assert_eq!(norms.len(), 3);
        // Resumos entram pendentes: não valem como fonte oficial até a conferência humana.
        assert!(norms.iter().all(|n| !n.is_valid_official));

        let hits = db
            .search_norms("estoque de abertura na transição da CBS", None, None, 5, false)
            .unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].norm_id, "norm-lc-214-2025");
        assert!(hits[0].locator.contains("381"));

        // Vetores + busca híbrida
        let detail = db.get_norm_detail("norm-lc-214-2025").unwrap();
        let chunk_vecs: Vec<(String, Vec<f32>)> = detail
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), if i == 1 { vec![1.0, 0.0] } else { vec![0.0, 1.0] }))
            .collect();
        db.update_norm_vectors("norm-lc-214-2025", "text-embedding-3-small", &chunk_vecs)
            .unwrap();
        let updated = db.get_norm_detail("norm-lc-214-2025").unwrap();
        assert!(updated.summary.has_vectors);

        let vec_hits = db
            .search_norms(
                "estoque",
                Some(&[1.0, 0.0]),
                Some("text-embedding-3-small"),
                3,
                false,
            )
            .unwrap();
        assert_eq!(vec_hits[0].locator, "art. 381");

        // Exclusão
        db.delete_norm("norm-ec-132-2023").unwrap();
        assert_eq!(db.list_norms().unwrap().len(), 2);
    }
}
