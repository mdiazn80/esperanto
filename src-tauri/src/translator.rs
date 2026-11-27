//! Machine translation with Opus-MT (MarianMT) exported to ONNX.
//!
//! Greedy decoding over the quantized encoder/decoder graphs published by
//! Xenova on Hugging Face. Sentences coming from speech are short, so this is
//! fast enough on the CPU (tens of milliseconds per sentence).

use std::path::Path;

use anyhow::{Result, anyhow};
use ort::session::Session;
use ort::value::Tensor;
use tokenizers::Tokenizer;

pub struct Translator {
    encoder: Session,
    decoder: Session,
    tokenizer: Tokenizer,
    eos: i64,
    pad: i64,
    decoder_start: i64,
}

fn ort_err<E: std::fmt::Display>(e: E) -> anyhow::Error {
    anyhow!("onnxruntime: {e}")
}

/// One ONNX Runtime environment shared by every model of the app.
fn environment() -> Result<&'static ort::environment::Environment> {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let env = ort::init()
        .with_name("esperanto")
        .build()
        .map_err(ort_err)?;
    Ok(ENV.get_or_init(|| env))
}

pub fn session(path: &Path) -> Result<Session> {
    Session::builder(environment()?)
        .map_err(ort_err)?
        .with_intra_threads(4)
        .map_err(ort_err)?
        .commit_from_file(path)
        .map_err(ort_err)
}

/// The Xenova exports carry a `Precompiled` normalizer with a null charsmap,
/// which the Rust tokenizers crate rejects (it panics). It is a no-op, so drop it.
fn load_tokenizer(path: &Path) -> Result<Tokenizer> {
    let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let is_empty_precompiled = |n: &serde_json::Value| {
        n.get("type").and_then(|t| t.as_str()) == Some("Precompiled")
            && n.get("precompiled_charsmap").is_none_or(|c| c.is_null())
    };
    if let Some(norm) = json.get_mut("normalizer") {
        if is_empty_precompiled(norm) {
            *norm = serde_json::Value::Null;
        } else if let Some(list) = norm.get_mut("normalizers").and_then(|l| l.as_array_mut()) {
            list.retain(|n| !is_empty_precompiled(n));
        }
    }
    Tokenizer::from_bytes(serde_json::to_vec(&json)?).map_err(|e| anyhow!("tokenizer: {e}"))
}

impl Translator {
    pub fn load(dir: &Path) -> Result<Self> {
        let config: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("config.json"))?)?;
        let id = |k: &str, default: i64| config.get(k).and_then(|v| v.as_i64()).unwrap_or(default);
        let tokenizer = load_tokenizer(&dir.join("tokenizer.json"))?;
        Ok(Self {
            encoder: session(&dir.join("encoder.onnx"))?,
            decoder: session(&dir.join("decoder.onnx"))?,
            tokenizer,
            eos: id("eos_token_id", 0),
            pad: id("pad_token_id", 65000),
            decoder_start: id("decoder_start_token_id", 65000),
        })
    }

    pub fn translate(&mut self, text: &str) -> Result<String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(String::new());
        }
        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| anyhow!("tokenize: {e}"))?;
        let ids: Vec<i64> = encoding
            .get_ids()
            .iter()
            .map(|&i| i as i64)
            .take(510)
            .collect();
        let n = ids.len();
        let mask = vec![1i64; n];

        let enc_out = self
            .encoder
            .run(ort::inputs! {
                "input_ids" => Tensor::from_array(([1usize, n], ids)).map_err(ort_err)?,
                "attention_mask" => Tensor::from_array(([1usize, n], mask.clone())).map_err(ort_err)?,
            })
            .map_err(ort_err)?;
        let (shape, hidden) = enc_out[0].try_extract_tensor::<f32>().map_err(ort_err)?;
        let hidden_dim = shape[2] as usize;
        let hidden = hidden.to_vec();
        drop(enc_out);

        let max_len = (n * 2 + 10).min(256);
        let mut out = vec![self.decoder_start];
        for _ in 0..max_len {
            let t = out.len();
            let logits = self
                .decoder
                .run(ort::inputs! {
                    "input_ids" => Tensor::from_array(([1usize, t], out.clone())).map_err(ort_err)?,
                    "encoder_hidden_states" => Tensor::from_array(([1usize, n, hidden_dim], hidden.clone())).map_err(ort_err)?,
                    "encoder_attention_mask" => Tensor::from_array(([1usize, n], mask.clone())).map_err(ort_err)?,
                })
                .map_err(ort_err)?;
            let (shape, data) = logits[0].try_extract_tensor::<f32>().map_err(ort_err)?;
            let vocab = shape[2] as usize;
            let last = &data[(t - 1) * vocab..t * vocab];
            let mut best = 0usize;
            let mut best_score = f32::NEG_INFINITY;
            for (i, &s) in last.iter().enumerate() {
                if i as i64 == self.pad {
                    continue; // bad_words_ids
                }
                if s > best_score {
                    best_score = s;
                    best = i;
                }
            }
            let next = best as i64;
            if next == self.eos {
                break;
            }
            out.push(next);
            // Guard against degenerate loops ("la la la la ...").
            if out.len() > 8 && out[out.len() - 4..].iter().all(|&x| x == next) {
                break;
            }
        }

        let ids: Vec<u32> = out[1..].iter().map(|&i| i as u32).collect();
        let text = self
            .tokenizer
            .decode(&ids, true)
            .map_err(|e| anyhow!("detokenize: {e}"))?;
        Ok(text.trim().to_string())
    }
}
