use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PautaError {
    #[error("Erro no banco de dados local: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Erro ao acessar o Gerenciador de Credenciais do Windows: {0}")]
    Keyring(String),

    #[error("Erro de autenticação: {0}")]
    Auth(String),

    #[error("Erro de conexão IMAP: {0}")]
    Imap(String),

    #[error("Configuração ausente ou inválida: {0}")]
    Config(String),

    #[error("Erro de entrada/saída: {0}")]
    Io(#[from] std::io::Error),

    #[error("Item não encontrado: {0}")]
    NotFound(String),

    #[error("Erro interno: {0}")]
    Internal(String),

    #[error("Erro na API da OpenAI: {0}")]
    Api(String),

    #[error("{0}")]
    BudgetBlocked(String),

    /// A gravação não tem voz nenhuma: a mensagem já explica, sem prefixo técnico.
    #[error("{0}")]
    NoVoice(String),
}

impl Serialize for PautaError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type PautaResult<T> = Result<T, PautaError>;
