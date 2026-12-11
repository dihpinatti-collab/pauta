use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::meetings::TurnOrigin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionSignal {
    Ignore,
    Ambiguous,
    StrongQuestion,
}

const STOPWORDS_PT: &[&str] = &[
    "de", "da", "do", "das", "dos", "em", "no", "na", "nos", "nas", "um", "uma", "uns", "umas",
    "os", "as", "ao", "aos", "com", "sem", "por", "para", "pra", "que", "se", "ou", "mas", "como",
    "mais", "menos", "muito", "muita", "muitos", "muitas", "ja", "nao", "sim", "isso", "isto",
    "esse", "essa", "esses", "essas", "este", "esta", "estes", "estas", "aquele", "aquela",
    "aqueles", "aquelas", "ele", "ela", "eles", "elas", "eu", "tu", "voce", "voces", "seu", "sua",
    "seus", "suas", "meu", "minha", "meus", "minhas", "nosso", "nossa", "nossos", "nossas",
    "dele", "dela", "deles", "delas", "ser", "estar", "ter", "haver", "foi", "era", "sao",
    "estao", "tem", "tinha", "vai", "vao", "pode", "podem", "aqui", "ali", "la", "entao",
    "tambem", "so", "ate", "sobre", "entre", "apos", "ante", "pelo", "pela", "pelos", "pelas",
    "numa", "num", "ne", "ta", "ok", "bom", "boa", "dia", "tarde", "noite", "ola", "oi", "tudo",
    "bem", "obrigado", "obrigada", "valeu", "gente", "pessoal", "coisa", "tipo", "assim", "ai",
    "ah", "eh", "hum", "certo", "beleza", "claro", "perfeito", "exato", "verdade", "entendi",
    "entendido", "qual", "quais", "quem", "quando", "onde", "quanto", "quanta", "quantos",
    "quantas", "porque", "pois", "caso", "ainda", "mesmo", "mesma", "agora", "depois", "antes",
    "todo", "toda", "todos", "todas", "cada", "outro", "outra", "outros", "outras", "algum",
    "alguma", "alguns", "algumas", "nenhum", "nenhuma", "fazer", "faz", "feito", "fica", "ficam",
    "ficar", "dar", "ver", "saber", "dizer", "falar", "gente", "doutor", "doutora", "pessoal",
    "aqui", "vamos", "estou", "estamos", "esta", "esteja", "seja", "for", "fora", "dentro",
];

const SOCIAL_PHRASES: &[&str] = &[
    "oi",
    "ola",
    "alo",
    "bom dia",
    "boa tarde",
    "boa noite",
    "tudo bem",
    "tudo certo",
    "tudo otimo",
    "tudo joia",
    "como vai",
    "como voce esta",
    "como voces estao",
    "obrigado",
    "obrigada",
    "muito obrigado",
    "muito obrigada",
    "valeu",
    "perfeito",
    "beleza",
    "combinado",
    "entendi",
    "entendido",
    "ok",
    "certo",
    "claro",
    "sim",
    "nao",
    "pode me ouvir",
    "voce pode me ouvir",
    "voces podem me ouvir",
    "esta me ouvindo",
    "ta me ouvindo",
    "estao me ouvindo",
    "consegue me ouvir",
    "conseguem me ouvir",
    "me ouve",
    "me ouvem",
    "me escuta",
    "me escutam",
    "som esta bom",
    "o som esta bom",
    "audio esta bom",
    "o audio esta bom",
    "esta vendo minha tela",
    "ta vendo minha tela",
    "consegue ver minha tela",
    "conseguem ver a tela",
    "so um segundo",
    "um segundo",
    "um momento",
    "so um minutinho",
    "voltei",
    "testando",
    "teste de som",
    "teste de audio",
    "ate logo",
    "ate mais",
    "tchau",
    "abraco",
    "um abraco",
    "bom trabalho",
    "bom fim de semana",
];

const QUESTION_TRIGGERS: &[&str] = &[
    "qual ",
    "quais ",
    "como funciona",
    "como fica",
    "como faz",
    "como fazer",
    "como podemos",
    "como posso",
    "como devemos",
    "como e ",
    "como sera",
    "quando ",
    "onde ",
    "quanto ",
    "quanta ",
    "quantos ",
    "quantas ",
    "por que ",
    "porque ",
    "sera que ",
    "da para ",
    "da pra ",
    "pode me dizer",
    "poderia me dizer",
    "poderia explicar",
    "pode explicar",
    "podem confirmar",
    "pode confirmar",
    "me confirma",
    "me esclarece",
    "me explica",
    "gostaria de saber",
    "queria saber",
    "quero saber",
    "tenho uma duvida",
    "minha duvida",
    "uma duvida",
    "duvida sobre",
    "a gente pode",
    "nos podemos",
    "precisamos pagar",
    "tem direito",
    "temos direito",
    "gera credito",
    "da credito",
    "perde credito",
    "cabe ressarcimento",
    "entra na base",
    "incide cbs",
    "incide ibs",
    "existe risco",
    "ha risco",
    "qual o prazo",
    "qual a aliquota",
    "qual o risco",
    "qual e o",
    "qual e a",
];

const MATERIAL_TERMS: &[&str] = &[
    "risco",
    "riscos",
    "prazo",
    "prazos",
    "glosa",
    "glosas",
    "credito",
    "creditos",
    "ressarcimento",
    "compensacao",
    "compensar",
    "contrato",
    "contratos",
    "clausula",
    "clausulas",
    "prescricao",
    "decadencia",
    "proposta",
    "propostas",
    "aliquota",
    "aliquotas",
    "cbs",
    "ibs",
    "pis",
    "cofins",
    "icms",
    "iss",
    "ipi",
    "sped",
    "efd",
    "perdcomp",
    "puc",
    "estoque",
    "estoques",
    "abertura",
    "transicao",
    "reforma",
    "tributaria",
    "tributario",
    "tributo",
    "tributos",
    "imposto",
    "impostos",
    "isencao",
    "imunidade",
    "reducao",
    "monofasico",
    "cumulativo",
    "cumulatividade",
    "fornecedor",
    "fornecedores",
    "simples",
    "lucro",
    "presumido",
    "real",
    "split",
    "payment",
    "retencao",
    "autuacao",
    "multa",
    "juros",
    "fiscalizacao",
    "malha",
    "parecer",
    "norma",
    "normas",
    "lei",
    "decreto",
    "artigo",
    "vigencia",
    "lc",
    "214",
    "ec",
    "132",
    "rfb",
    "receita",
    "insumo",
    "insumos",
    "consumo",
    "pessoal",
    "ativo",
    "imobilizado",
    "exportacao",
    "importacao",
    "nfe",
    "nota",
    "faturamento",
    "margem",
    "preco",
    "repasse",
    "seletivo",
    "apuracao",
    "escrituracao",
    "contribuicoes",
    "saldo",
    "credor",
];

/// Normaliza texto em português: decomposição Unicode NFD sem marcas combinantes (NonSpacingMark),
/// conversão para minúsculas e colapso de espaços.
pub fn normalize_pt(input: &str) -> String {
    let stripped: String = input
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(|c| c.to_lowercase())
        .collect();

    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = true;
    for c in stripped.chars() {
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Extrai termos substantivos `[a-z0-9]{2,40}` sem stopwords em português,
/// preservando a ordem da primeira ocorrência.
pub fn extract_terms(input: &str) -> Vec<String> {
    let norm = normalize_pt(input);
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for token in norm.split(|c: char| !c.is_ascii_alphanumeric()) {
        let len = token.len();
        if !(2..=40).contains(&len) {
            continue;
        }
        if STOPWORDS_PT.contains(&token) {
            continue;
        }
        if seen.insert(token.to_string()) {
            out.push(token.to_string());
        }
    }
    out
}

/// Similaridade de Jaccard entre conjuntos de termos substantivos.
pub fn jaccard_similarity(a: &str, b: &str) -> f64 {
    let set_a: HashSet<String> = extract_terms(a).into_iter().collect();
    let set_b: HashSet<String> = extract_terms(b).into_iter().collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let intersection = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        intersection / union
    }
}

/// Corta texto com segurança UTF-8 garantindo no máximo `max_chars` caracteres.
pub fn clip_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let prefix: String = text.chars().take(max_chars - 1).collect();
    format!("{}…", prefix.trim_end())
}

fn strip_punctuation_spaces(norm: &str) -> String {
    let mut out = String::with_capacity(norm.len());
    let mut prev_space = true;
    for c in norm.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn is_pure_social(plain: &str) -> bool {
    if plain.is_empty() {
        return true;
    }
    if SOCIAL_PHRASES.contains(&plain) {
        return true;
    }

    // Verifica combinações curtas de saudações/verificação de áudio (ex.: "oi bom dia tudo bem").
    let mut remainder = format!(" {plain} ");
    let mut matched_any = false;
    for phrase in SOCIAL_PHRASES {
        let needle = format!(" {phrase} ");
        if remainder.contains(&needle) {
            remainder = remainder.replace(&needle, " ");
            matched_any = true;
        }
    }
    if !matched_any {
        return false;
    }

    let leftover_terms = extract_terms(&remainder);
    leftover_terms.is_empty()
}

/// Classifica localmente uma fala de transcrição.
///
/// REGRA OBRIGATÓRIA: só detecta perguntas no canal `TurnOrigin::Outros`.
/// Qualquer fala de `TurnOrigin::Diretor` retorna sempre `QuestionSignal::Ignore`.
pub fn classify_turn_local(origin: TurnOrigin, text: &str) -> QuestionSignal {
    if origin != TurnOrigin::Outros {
        return QuestionSignal::Ignore;
    }

    let norm = normalize_pt(text);
    if norm.len() < 4 {
        return QuestionSignal::Ignore;
    }

    let plain = strip_punctuation_spaces(&norm);
    if is_pure_social(&plain) {
        return QuestionSignal::Ignore;
    }

    let terms = extract_terms(&norm);
    if terms.is_empty() {
        return QuestionSignal::Ignore;
    }

    let padded = format!(" {plain} ");
    let has_question_mark = norm.contains('?');
    let has_trigger = QUESTION_TRIGGERS.iter().any(|trigger| {
        plain.starts_with(trigger) || padded.contains(&format!(" {trigger}"))
    });

    if has_question_mark {
        return QuestionSignal::StrongQuestion;
    }
    if has_trigger && terms.len() >= 2 {
        return QuestionSignal::StrongQuestion;
    }

    let has_material = terms
        .iter()
        .any(|t| MATERIAL_TERMS.contains(&t.as_str()));

    if (terms.len() >= 3 && has_material) || terms.len() >= 12 {
        return QuestionSignal::Ambiguous;
    }

    QuestionSignal::Ignore
}

/// Verifica se duas perguntas são equivalentes (texto normalizado igual ou Jaccard >= 0.82).
pub fn is_repeated_question(a: &str, b: &str) -> bool {
    let pa = strip_punctuation_spaces(&normalize_pt(a));
    let pb = strip_punctuation_spaces(&normalize_pt(b));
    if !pa.is_empty() && pa == pb {
        return true;
    }
    jaccard_similarity(a, b) >= 0.82
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn director_channel_is_always_ignored() {
        assert_eq!(
            classify_turn_local(
                TurnOrigin::Diretor,
                "Qual o prazo para compensar créditos históricos de PIS e Cofins na CBS?"
            ),
            QuestionSignal::Ignore
        );
        assert_eq!(
            classify_turn_local(
                TurnOrigin::Diretor,
                "Existe risco de glosa sobre o estoque de abertura em 2027?"
            ),
            QuestionSignal::Ignore
        );
    }

    #[test]
    fn filters_social_greetings_and_audio_checks() {
        for phrase in [
            "Oi, bom dia!",
            "Boa tarde, tudo bem?",
            "Pode me ouvir?",
            "Vocês estão me ouvindo?",
            "Perfeito, obrigado!",
            "Olá, tudo certo?",
        ] {
            assert_eq!(
                classify_turn_local(TurnOrigin::Outros, phrase),
                QuestionSignal::Ignore,
                "Frase social deveria ser ignorada: {phrase}"
            );
        }
    }

    #[test]
    fn detects_strong_questions_only_from_outros() {
        assert_eq!(
            classify_turn_local(
                TurnOrigin::Outros,
                "Qual o prazo de prescrição para pedir ressarcimento dos créditos de PIS?"
            ),
            QuestionSignal::StrongQuestion
        );
        assert_eq!(
            classify_turn_local(
                TurnOrigin::Outros,
                "Bom dia, gostaria de saber como fica o estoque de abertura na transição da CBS"
            ),
            QuestionSignal::StrongQuestion
        );
    }

    #[test]
    fn detects_ambiguous_material_statements_and_long_turns() {
        assert_eq!(
            classify_turn_local(
                TurnOrigin::Outros,
                "Estamos preocupados com risco de glosa no ressarcimento dos créditos"
            ),
            QuestionSignal::Ambiguous
        );
        assert_eq!(
            classify_turn_local(
                TurnOrigin::Outros,
                "Nosso departamento financeiro revisou planilhas trimestrais filiais operacionais estoque regional logistica entregas contratos comerciais fornecedores externos"
            ),
            QuestionSignal::Ambiguous
        );
    }

    #[test]
    fn normalizes_portuguese_and_detects_repeated_questions() {
        assert_eq!(
            normalize_pt("  Atenção:  Crédito Presumido — Transição! "),
            "atencao: credito presumido — transicao!"
        );
        assert!(is_repeated_question(
            "Qual o prazo do ressarcimento de créditos de PIS e Cofins?",
            "qual o prazo do ressarcimento de creditos de pis e cofins"
        ));
        assert!(is_repeated_question(
            "Como funciona o crédito do estoque de abertura na CBS em 2027?",
            "Como funciona o credito de estoque de abertura na CBS 2027?"
        ));
        assert!(!is_repeated_question(
            "Qual a alíquota do Imposto Seletivo?",
            "Qual o prazo para compensação de créditos históricos?"
        ));
    }

    #[test]
    fn clips_utf8_safely() {
        let clipped = clip_chars("Crédito presumido sobre estoque", 10);
        assert!(clipped.chars().count() <= 10);
        assert!(clipped.ends_with('…'));
        assert_eq!(clip_chars("Curto", 10), "Curto");
    }
}
