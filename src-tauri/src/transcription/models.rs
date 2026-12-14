//! Modelos do whisper para o motor local: onde ficam, tamanhos e download (só com o
//! consentimento do usuário, na primeira vez que o motor local é usado).

use std::path::{Path, PathBuf};

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::error::{PautaError, PautaResult};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WhisperModel {
    Base,
    Small,
    Medium,
    /// large-v3-turbo quantizado (q5_0): qualidade perto do large-v3 em português, com
    /// tamanho próximo ao do small. Pesado em CPU: indicado para "Transcrever depois".
    LargeV3Turbo,
}

impl WhisperModel {
    pub fn file_name(self) -> &'static str {
        match self {
            WhisperModel::Base => "ggml-base.bin",
            WhisperModel::Small => "ggml-small.bin",
            WhisperModel::Medium => "ggml-medium.bin",
            WhisperModel::LargeV3Turbo => "ggml-large-v3-turbo-q5_0.bin",
        }
    }

    /// Tamanho aproximado, para o pedido de consentimento.
    pub fn approx_mb(self) -> u32 {
        match self {
            WhisperModel::Base => 148,
            WhisperModel::Small => 488,
            WhisperModel::Medium => 1533,
            WhisperModel::LargeV3Turbo => 574,
        }
    }

    /// Repositório oficial dos modelos do whisper.cpp.
    pub fn url(self) -> String {
        format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}", self.file_name())
    }
}

/// `%APPDATA%\Pauta\models`.
pub fn models_dir() -> PautaResult<PathBuf> {
    Ok(crate::config::data_dir()?.join("models"))
}

pub fn model_path(dir: &Path, model: WhisperModel) -> PathBuf {
    dir.join(model.file_name())
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelStatus {
    pub model: WhisperModel,
    pub downloaded: bool,
    pub approx_mb: u32,
    pub path: String,
}

pub fn status(dir: &Path, model: WhisperModel) -> ModelStatus {
    let p = model_path(dir, model);
    ModelStatus { model, downloaded: p.exists(), approx_mb: model.approx_mb(), path: p.display().to_string() }
}

/// Baixa o modelo de `url` para `dir`, em `.part` renomeado só no fim (nunca fica um
/// modelo pela metade com o nome final). `progress(baixado, total)` devolve `false` para
/// cancelar: o download para no bloco seguinte e o `.part` é apagado.
pub async fn download_from(
    url: &str,
    dir: &Path,
    model: WhisperModel,
    progress: impl Fn(u64, u64) -> bool,
) -> PautaResult<PathBuf> {
    tokio::fs::create_dir_all(dir).await?;
    let dest = model_path(dir, model);
    let part = dest.with_extension("part");
    let resp = reqwest::Client::builder()
        .build()
        .map_err(|e| PautaError::Internal(e.to_string()))?
        .get(url)
        .send()
        .await
        .map_err(|e| PautaError::Api(format!("não foi possível baixar o modelo: {}", e.without_url())))?;
    if !resp.status().is_success() {
        return Err(PautaError::Api(format!("download do modelo recusado ({})", resp.status())));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(&part).await?;
    let mut got = 0u64;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| PautaError::Api(format!("download interrompido: {}", e.without_url())))?;
        file.write_all(&chunk).await?;
        got += chunk.len() as u64;
        if !progress(got, total) {
            drop(file);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(PautaError::Config("download do modelo cancelado".into()));
        }
    }
    file.flush().await?;
    drop(file);
    if total > 0 && got != total {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(PautaError::Api(format!("download incompleto ({got} de {total} bytes)")));
    }
    tokio::fs::rename(&part, &dest).await?;
    Ok(dest)
}

pub async fn download(model: WhisperModel, progress: impl Fn(u64, u64) -> bool) -> PautaResult<PathBuf> {
    download_from(&model.url(), &models_dir()?, model, progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn downloads_to_part_then_renames() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let body = vec![7u8; 10_000];
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            sock.write_all(head.as_bytes()).await.unwrap();
            sock.write_all(&body).await.unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let last = std::sync::Mutex::new((0, 0));
        let p = download_from(&format!("http://127.0.0.1:{port}/m.bin"), dir.path(), WhisperModel::Base, |a, b| {
            *last.lock().unwrap() = (a, b);
            true
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(&p).unwrap().len(), 10_000);
        assert_eq!(*last.lock().unwrap(), (10_000, 10_000));
        assert!(status(dir.path(), WhisperModel::Base).downloaded);
        assert!(!status(dir.path(), WhisperModel::Small).downloaded);
        assert!(!p.with_extension("part").exists());
    }

    #[tokio::test]
    async fn canceled_download_leaves_no_file() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let head = "HTTP/1.1 200 OK\r\ncontent-length: 10000\r\nconnection: close\r\n\r\n";
            sock.write_all(head.as_bytes()).await.unwrap();
            let _ = sock.write_all(&[7u8; 10_000]).await;
        });
        let dir = tempfile::tempdir().unwrap();
        let err = download_from(&format!("http://127.0.0.1:{port}/m.bin"), dir.path(), WhisperModel::Base, |_, _| false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("cancelado"), "{err}");
        assert!(!status(dir.path(), WhisperModel::Base).downloaded);
        assert!(!model_path(dir.path(), WhisperModel::Base).with_extension("part").exists());
    }

    #[test]
    fn large_v3_turbo_points_to_the_quantized_file() {
        let m: WhisperModel = serde_json::from_str("\"large_v3_turbo\"").unwrap();
        assert_eq!(m, WhisperModel::LargeV3Turbo);
        assert_eq!(
            m.url(),
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin"
        );
    }
}
