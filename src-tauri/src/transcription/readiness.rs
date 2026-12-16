//! Checagem antes de gravar: o que vai acontecer com a transcrição e com as respostas desta
//! reunião, dito antes do clique em Gravar, e não depois que ela terminou.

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
    /// Motor que transcreverá ao vivo (`transcription::live_engine`).
    pub live: Option<&'static str>,
    /// Motor local com o modelo baixado.
    pub ready: Option<LocalEngine>,
    /// Motor local a oferecer para baixar (esta compilação tem algum?) e o tamanho em MB.
    pub to_download: Option<(LocalEngine, u32)>,
    /// As respostas usam um endereço próprio, que não depende da conta da OpenAI.
    pub own_answers: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Transcrição ao vivo.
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
    /// Motor ao vivo (`parakeet` ou `openai`), com `outcome = live`.
    pub engine: Option<&'static str>,
    pub message: Option<String>,
    pub download: Option<DownloadOffer>,
    /// Por que as perguntas ficarão sem resposta sugerida; `None` = haverá resposta.
    pub answers_off: Option<String>,
    /// O motivo é falta de créditos: a tela oferece conferir de novo.
    pub no_credits: bool,
}

pub fn readiness(f: &Facts) -> Readiness {
    let openai_off = if !f.has_key {
        Some("falta a chave da OpenAI")
    } else if f.budget_block.is_some() {
        Some("o teto de gastos do mês foi atingido")
    } else if f.no_credits {
        Some("a conta da OpenAI está sem créditos")
    } else {
        None
    };
    let answers_off = openai_off
        .filter(|_| !f.own_answers)
        .map(|r| format!("Perguntas sem resposta sugerida: {r}. Elas ficam guardadas nas pendentes."));
    let no_credits = f.has_key && f.budget_block.is_none() && f.no_credits;
    let download = || f.to_download.map(|(engine, approx_mb)| DownloadOffer { engine, name: engine.name(), approx_mb });
    let (outcome, message, download) = match (f.live, f.ready) {
        (Some(_), _) => (Outcome::Live, None, None),
        (None, Some(e)) => (
            Outcome::After,
            Some(format!("A conversa não aparece durante a reunião: o {} transcreve ao encerrar.", e.name())),
            download().filter(|d| d.engine != e),
        ),
        (None, None) => (
            Outcome::None,
            Some(format!(
                "A reunião só será gravada. Dá para transcrever depois{}.",
                if f.to_download.is_some() { ", com o motor deste computador" } else { "" }
            )),
            download(),
        ),
    };
    Readiness { outcome, engine: f.live, message, download, answers_off, no_credits }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            has_key: true,
            budget_block: None,
            no_credits: false,
            live: Some("openai"),
            ready: None,
            to_download: Some((LocalEngine::Parakeet, 671)),
            own_answers: false,
        }
    }

    #[test]
    fn everything_working_has_nothing_to_say() {
        let r = readiness(&facts());
        assert_eq!((r.outcome, r.engine, r.message, r.download, r.answers_off), (Outcome::Live, Some("openai"), None, None, None));
    }

    #[test]
    fn without_credits_this_computer_still_transcribes_but_there_are_no_answers() {
        let f = Facts { no_credits: true, live: Some("parakeet"), ready: Some(LocalEngine::Parakeet), ..facts() };
        let r = readiness(&f);
        assert_eq!((r.outcome, r.no_credits), (Outcome::Live, true));
        assert!(r.message.is_none() && r.answers_off.unwrap().contains("sem créditos"));
        let own = readiness(&Facts { own_answers: true, ..f });
        assert!(own.answers_off.is_none(), "respostas por um endereço próprio não dependem da OpenAI");
    }

    #[test]
    fn nothing_ready_warns_and_offers_the_download() {
        let r = readiness(&Facts { no_credits: true, live: None, ..facts() });
        assert_eq!(r.outcome, Outcome::None);
        assert!(r.message.unwrap().contains("só será gravada"));
        assert_eq!(r.download.unwrap().approx_mb, 671);
    }

    #[test]
    fn whisper_ready_transcribes_at_the_end_and_still_offers_the_live_engine() {
        let r = readiness(&Facts { has_key: false, live: None, ready: Some(LocalEngine::WhisperCpu), ..facts() });
        assert_eq!((r.outcome, r.no_credits), (Outcome::After, false));
        assert!(r.message.unwrap().contains("Whisper transcreve ao encerrar"));
        assert_eq!(r.download.unwrap().engine, LocalEngine::Parakeet);
        assert!(r.answers_off.unwrap().contains("chave"));
    }

    #[test]
    fn budget_block_is_the_reason_and_is_not_about_credits() {
        let r = readiness(&Facts { budget_block: Some("Teto mensal atingido.".into()), no_credits: true, live: None, to_download: None, ..facts() });
        assert!(!r.no_credits && r.download.is_none());
        assert!(r.answers_off.unwrap().contains("teto"));
    }
}
