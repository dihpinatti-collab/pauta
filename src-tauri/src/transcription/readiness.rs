//! Checagem antes de gravar: o que vai acontecer com a transcrição desta reunião, dito
//! antes do clique em Gravar, e não depois que ela terminou.

use serde::Serialize;

use super::LocalEngine;

/// O que se sabe antes de gravar.
#[derive(Debug, Clone)]
pub struct Facts {
    pub has_key: bool,
    /// Teto mensal atingido (a mensagem já pronta).
    pub budget_block: Option<String>,
    /// A OpenAI respondeu, na última vez, que a conta está sem créditos.
    pub no_credits: bool,
    /// Motor local com o modelo baixado.
    pub ready: Option<LocalEngine>,
    /// Motor local a oferecer para baixar (esta compilação tem algum?) e o tamanho em MB.
    pub to_download: Option<(LocalEngine, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Transcrição ao vivo pela OpenAI.
    Live,
    /// Só grava; o motor local transcreve ao encerrar.
    After,
    /// Só grava e fica sem transcrição.
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DownloadOffer {
    pub engine: LocalEngine,
    pub name: &'static str,
    pub approx_mb: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Readiness {
    pub outcome: Outcome,
    pub message: Option<String>,
    pub download: Option<DownloadOffer>,
    /// O motivo é falta de créditos: a tela oferece conferir de novo.
    pub no_credits: bool,
}

pub fn readiness(f: &Facts) -> Readiness {
    let reason = if !f.has_key {
        "Falta a chave da OpenAI (Reuniões › OpenAI e custos)."
    } else if let Some(b) = &f.budget_block {
        b.as_str()
    } else if f.no_credits {
        "A conta da OpenAI está sem créditos."
    } else {
        return Readiness { outcome: Outcome::Live, message: None, download: None, no_credits: false };
    };
    let no_credits = f.has_key && f.budget_block.is_none();
    match f.ready {
        Some(e) => Readiness {
            outcome: Outcome::After,
            message: Some(format!(
                "{reason} A reunião só grava, sem perguntas ao vivo, e o {} transcreve ao encerrar.",
                e.name()
            )),
            download: None,
            no_credits,
        },
        None => Readiness {
            outcome: Outcome::None,
            message: Some(format!(
                "Esta reunião vai ficar sem transcrição. {reason}{} A gravação fica guardada para transcrever depois.",
                if f.to_download.is_some() { " O motor local ainda não foi baixado." } else { "" }
            )),
            download: f.to_download.map(|(engine, approx_mb)| DownloadOffer { engine, name: engine.name(), approx_mb }),
            no_credits,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            has_key: true,
            budget_block: None,
            no_credits: false,
            ready: None,
            to_download: Some((LocalEngine::Parakeet, 671)),
        }
    }

    #[test]
    fn working_openai_has_nothing_to_say() {
        let r = readiness(&facts());
        assert_eq!((r.outcome, r.message, r.download), (Outcome::Live, None, None));
    }

    #[test]
    fn no_credits_and_no_local_model_warns_and_offers_the_download() {
        let r = readiness(&Facts { no_credits: true, ..facts() });
        assert_eq!(r.outcome, Outcome::None);
        assert!(r.no_credits);
        let m = r.message.unwrap();
        assert!(m.contains("sem transcrição") && m.contains("sem créditos") && m.contains("não foi baixado"), "{m}");
        assert_eq!(r.download.unwrap().approx_mb, 671);
    }

    #[test]
    fn local_model_ready_transcribes_at_the_end() {
        let r = readiness(&Facts { has_key: false, ready: Some(LocalEngine::WhisperCpu), ..facts() });
        assert_eq!(r.outcome, Outcome::After);
        assert!(!r.no_credits && r.download.is_none());
        let m = r.message.unwrap();
        assert!(m.contains("chave") && m.contains("Whisper transcreve ao encerrar"), "{m}");
    }

    #[test]
    fn budget_block_is_the_reason_and_is_not_about_credits() {
        let r = readiness(&Facts { budget_block: Some("Teto mensal atingido.".into()), no_credits: true, to_download: None, ..facts() });
        assert!(!r.no_credits && r.download.is_none());
        let m = r.message.unwrap();
        assert!(m.contains("Teto mensal") && !m.contains("motor local"), "{m}");
    }
}
