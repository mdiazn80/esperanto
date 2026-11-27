//! Catalog of the local AI models used by Esperanto and their download logic.
//!
//! Every model lives under `<app_data_dir>/models/<model id>/`. Nothing is
//! bundled with the app: models are downloaded once on demand and then the
//! app works fully offline (TR-03).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    Transcription,
    Translation,
    Diarization,
}

pub struct ModelFile {
    /// Path relative to the model directory.
    pub path: &'static str,
    pub url: &'static str,
}

pub struct ModelSpec {
    pub id: &'static str,
    pub kind: ModelKind,
    pub name: &'static str,
    /// Approximate download size in MB (shown in the UI).
    pub size_mb: u32,
    pub files: &'static [ModelFile],
}

macro_rules! whisper {
    ($id:literal, $name:literal, $file:literal, $mb:literal) => {
        ModelSpec {
            id: $id,
            kind: ModelKind::Transcription,
            name: $name,
            size_mb: $mb,
            files: &[ModelFile {
                path: "model.bin",
                url: concat!(
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/",
                    $file
                ),
            }],
        }
    };
}

macro_rules! opus_mt {
    ($id:literal, $name:literal, $repo:literal) => {
        ModelSpec {
            id: $id,
            kind: ModelKind::Translation,
            name: $name,
            size_mb: 115,
            files: &[
                ModelFile {
                    path: "config.json",
                    url: concat!(
                        "https://huggingface.co/",
                        $repo,
                        "/resolve/main/config.json"
                    ),
                },
                ModelFile {
                    path: "tokenizer.json",
                    url: concat!(
                        "https://huggingface.co/",
                        $repo,
                        "/resolve/main/tokenizer.json"
                    ),
                },
                ModelFile {
                    path: "encoder.onnx",
                    url: concat!(
                        "https://huggingface.co/",
                        $repo,
                        "/resolve/main/onnx/encoder_model_quantized.onnx"
                    ),
                },
                ModelFile {
                    path: "decoder.onnx",
                    url: concat!(
                        "https://huggingface.co/",
                        $repo,
                        "/resolve/main/onnx/decoder_model_quantized.onnx"
                    ),
                },
            ],
        }
    };
}

pub static CATALOG: &[ModelSpec] = &[
    whisper!("whisper-tiny", "Whisper tiny", "ggml-tiny.bin", 75),
    whisper!("whisper-base", "Whisper base", "ggml-base.bin", 142),
    whisper!("whisper-small", "Whisper small", "ggml-small.bin", 466),
    whisper!(
        "whisper-large-v3-turbo",
        "Whisper large-v3 turbo (q5)",
        "ggml-large-v3-turbo-q5_0.bin",
        547
    ),
    opus_mt!(
        "opus-mt-en-es",
        "Opus-MT English → Spanish",
        "Xenova/opus-mt-en-es"
    ),
    opus_mt!(
        "opus-mt-es-en",
        "Opus-MT Spanish → English",
        "Xenova/opus-mt-es-en"
    ),
    ModelSpec {
        id: "speaker-wespeaker",
        kind: ModelKind::Diarization,
        name: "WeSpeaker ResNet34 (sherpa-onnx)",
        size_mb: 26,
        files: &[ModelFile {
            path: "model.onnx",
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_en_voxceleb_resnet34_LM.onnx",
        }],
    },
];

pub fn spec(id: &str) -> Result<&'static ModelSpec> {
    CATALOG
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| anyhow!("unknown model `{id}`"))
}

pub fn model_dir(root: &Path, id: &str) -> PathBuf {
    root.join(id)
}

pub fn is_installed(root: &Path, spec: &ModelSpec) -> bool {
    let dir = model_dir(root, spec.id);
    spec.files.iter().all(|f| dir.join(f.path).is_file())
}

/// Returns the directory of an installed model or a descriptive error.
pub fn require(root: &Path, id: &str) -> Result<PathBuf> {
    let spec = spec(id)?;
    if !is_installed(root, spec) {
        return Err(anyhow!("model `{}` is not downloaded", spec.name));
    }
    Ok(model_dir(root, id))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: &'static str,
    pub kind: ModelKind,
    pub name: &'static str,
    pub size_mb: u32,
    pub installed: bool,
}

pub fn list(root: &Path) -> Vec<ModelInfo> {
    CATALOG
        .iter()
        .map(|m| ModelInfo {
            id: m.id,
            kind: m.kind,
            name: m.name,
            size_mb: m.size_mb,
            installed: is_installed(root, m),
        })
        .collect()
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadProgress<'a> {
    id: &'a str,
    downloaded: u64,
    total: u64,
}

pub async fn download(app: &AppHandle, root: &Path, id: &str) -> Result<()> {
    let spec = spec(id)?;
    let dir = model_dir(root, id);
    tokio::fs::create_dir_all(&dir).await?;

    let client = reqwest::Client::builder()
        .user_agent("esperanto-desktop")
        .build()?;

    // First pass: ask for sizes so the progress bar covers every file.
    let mut sizes = Vec::with_capacity(spec.files.len());
    for f in spec.files {
        let len = client
            .head(f.url)
            .send()
            .await
            .ok()
            .and_then(|r| r.content_length())
            .unwrap_or(0);
        sizes.push(len);
    }
    let total: u64 = sizes.iter().sum();
    let mut done: u64 = 0;
    let mut last_emit = std::time::Instant::now();

    for f in spec.files {
        let target = dir.join(f.path);
        if target.is_file() {
            done += tokio::fs::metadata(&target)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            continue;
        }
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let part = target.with_extension("part");
        let resp = client
            .get(f.url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .with_context(|| format!("downloading {}", f.url))?;
        let mut file = tokio::fs::File::create(&part).await?;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            done += chunk.len() as u64;
            if last_emit.elapsed().as_millis() > 150 {
                last_emit = std::time::Instant::now();
                let _ = app.emit(
                    "models://progress",
                    DownloadProgress {
                        id,
                        downloaded: done,
                        total: total.max(done),
                    },
                );
            }
        }
        file.flush().await?;
        drop(file);
        tokio::fs::rename(&part, &target).await?;
    }
    let _ = app.emit(
        "models://progress",
        DownloadProgress {
            id,
            downloaded: total.max(done),
            total: total.max(done),
        },
    );
    Ok(())
}

pub fn delete(root: &Path, id: &str) -> Result<()> {
    spec(id)?;
    let dir = model_dir(root, id);
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}
