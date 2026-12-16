//! Modelos dos motores locais (whisper e Parakeet): onde ficam, tamanhos e download (só com o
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
    let dest = model_path(dir, model);
    download_file(url, &dest, progress).await?;
    Ok(dest)
}

async fn download_file(url: &str, dest: &Path, progress: impl Fn(u64, u64) -> bool) -> PautaResult<()> {
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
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
    tokio::fs::rename(&part, dest).await?;
    Ok(())
}

pub async fn download(model: WhisperModel, progress: impl Fn(u64, u64) -> bool) -> PautaResult<PathBuf> {
    download_from(&model.url(), &models_dir()?, model, progress).await
}

// ---------- Parakeet ----------

/// Revisão fixa do modelo oficial convertido pelo projeto sherpa-onnx (Parakeet TDT 0.6b v3
/// da NVIDIA, int8, licença CC-BY-4.0): uma troca no repositório não muda o que é baixado.
const PARAKEET_URL: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/47ae16ffe8296c615b38407145d645adf5f9e8c0";
/// Arquivos do modelo e o tamanho exato de cada um.
pub const PARAKEET_FILES: [(&str, u64); 4] = [
    ("tokens.txt", 93_939),
    ("joiner.int8.onnx", 6_355_277),
    ("decoder.int8.onnx", 11_845_274),
    ("encoder.int8.onnx", 653_312_901),
];

pub fn parakeet_mb() -> u32 {
    (PARAKEET_FILES.iter().map(|(_, n)| n).sum::<u64>() / 1_000_000) as u32
}

pub fn parakeet_dir(models: &Path) -> PathBuf {
    models.join("parakeet-tdt-0.6b-v3-int8")
}

fn has_file(dir: &Path, name: &str, size: u64) -> bool {
    std::fs::metadata(dir.join(name)).map(|m| m.len() == size).unwrap_or(false)
}

/// Todos os arquivos baixados por inteiro?
pub fn parakeet_ready(models: &Path) -> bool {
    let dir = parakeet_dir(models);
    PARAKEET_FILES.iter().all(|(n, size)| has_file(&dir, n, *size))
}

/// Baixa o que falta do Parakeet. Um arquivo já completo não é baixado de novo.
pub async fn download_parakeet(progress: impl Fn(u64, u64) -> bool) -> PautaResult<()> {
    download_parakeet_from(PARAKEET_URL, &models_dir()?, &PARAKEET_FILES, progress).await
}

async fn download_parakeet_from(
    base_url: &str,
    models: &Path,
    files: &[(&str, u64)],
    progress: impl Fn(u64, u64) -> bool,
) -> PautaResult<()> {
    let dir = parakeet_dir(models);
    let total: u64 = files.iter().map(|(_, n)| n).sum();
    let mut before = 0;
    for (name, size) in files {
        if !has_file(&dir, name, *size) {
            download_file(&format!("{base_url}/{name}"), &dir.join(name), |got, _| progress(before + got, total)).await?;
            if !has_file(&dir, name, *size) {
                let _ = std::fs::remove_file(dir.join(name));
                return Err(PautaError::Api(format!("o arquivo {name} do modelo veio com tamanho diferente do esperado")));
            }
        }
        before += size;
    }
    progress(total, total);
    Ok(())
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

    /// Servidor que entrega `len` bytes em cada pedido e conta os pedidos.
    async fn serve(len: usize) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {len}\r\nconnection: close\r\n\r\n");
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&vec![1u8; len]).await;
            }
        });
        (url, hits)
    }

    #[tokio::test]
    async fn parakeet_downloads_only_what_is_missing_with_one_progress() {
        let (url, hits) = serve(1000).await;
        let dir = tempfile::tempdir().unwrap();
        let files = [("a.txt", 1000u64), ("b.onnx", 1000)];
        std::fs::create_dir_all(parakeet_dir(dir.path())).unwrap();
        std::fs::write(parakeet_dir(dir.path()).join("a.txt"), vec![0u8; 1000]).unwrap();
        let last = std::sync::Mutex::new((0, 0));
        download_parakeet_from(&url, dir.path(), &files, |a, b| {
            *last.lock().unwrap() = (a, b);
            true
        })
        .await
        .unwrap();
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "a.txt já estava completo");
        assert_eq!(*last.lock().unwrap(), (2000, 2000));
        assert!(!parakeet_ready(dir.path()), "os arquivos do modelo real não estão lá");
    }

    #[tokio::test]
    async fn parakeet_refuses_a_file_with_the_wrong_size() {
        let (url, _) = serve(10).await;
        let dir = tempfile::tempdir().unwrap();
        let err = download_parakeet_from(&url, dir.path(), &[("a.txt", 1000)], |_, _| true).await.unwrap_err();
        assert!(err.to_string().contains("tamanho diferente"), "{err}");
        assert!(!parakeet_dir(dir.path()).join("a.txt").exists());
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
