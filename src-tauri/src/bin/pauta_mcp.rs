//! Binário `pauta-mcp`: servidor MCP (stdio) do Pauta para o Claude Desktop / Claude Code.
//! Não usa Tauri; compila com `--no-default-features`.

use pauta_lib::config::db_path;
use pauta_lib::mcp::{run_stdio, DbSource, McpServer};

fn main() {
    let path = match std::env::var_os("PAUTA_DB_PATH") {
        Some(p) => std::path::PathBuf::from(p),
        None => match db_path() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("pauta-mcp: não foi possível localizar o banco do Pauta: {e}");
                std::process::exit(1);
            }
        },
    };
    if !path.exists() {
        eprintln!("pauta-mcp: banco não encontrado em {}. Abra o Pauta ao menos uma vez.", path.display());
        std::process::exit(1);
    }
    let server = McpServer::new(DbSource::Path(path));
    if let Err(e) = run_stdio(&server) {
        eprintln!("pauta-mcp: erro de E/S: {e}");
        std::process::exit(1);
    }
}
