//! Machine translation with Opus-MT (MarianMT) exported to ONNX.
//!
//! Greedy decoding over the quantized encoder/decoder graphs published by
//! Xenova on Hugging Face. Sentences coming from speech are short, so this is
//! fast enough on the CPU (tens of milliseconds per sentence).
//!
//! Word alignment (which words of the original produced which words of the
//! translation) comes from the decoder's cross-attention. The published
//! graphs compute it but do not expose it, so when loading the decoder we
//! declare a few of those internal tensors as extra graph outputs (see
//! [`expose_outputs`]); no re-export or extra download is needed.

use std::path::Path;

use anyhow::{Result, anyhow};
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use tokenizers::Tokenizer;

/// Cross-attention layers averaged for alignment. In these 6-layer Marian
/// models the middle-upper layers line up best with words; the first ones
/// attend broadly and the last one mostly to the end-of-sentence token.
const ALIGN_LAYERS: [usize; 2] = [3, 4];

fn attention_output(layer: usize) -> String {
    format!("/model/decoder/layers.{layer}/encoder_attn/Softmax_output_0")
}

/// Original words and translated words that correspond to each other.
/// Indices count whitespace-separated words of the trimmed texts.
#[derive(Clone, Debug, Serialize)]
pub struct AlignGroup {
    pub source: Vec<usize>,
    pub target: Vec<usize>,
}

pub struct Translated {
    pub text: String,
    /// Empty when the alignment could not be computed.
    pub groups: Vec<AlignGroup>,
}

pub struct Translator {
    encoder: Session,
    decoder: Session,
    /// The decoder graph exposes the cross-attention used for alignment.
    aligns: bool,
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

fn session_from_memory(bytes: &[u8]) -> Result<Session> {
    Session::builder(environment()?)
        .map_err(ort_err)?
        .with_intra_threads(4)
        .map_err(ort_err)?
        .commit_from_memory(bytes)
        .map_err(ort_err)
}

/// Returns the model with `names` declared as extra float graph outputs.
///
/// Protobuf merges a repeated message field that appears twice, so appending
/// `ModelProto.graph { output: [...] }` to the serialized model adds outputs
/// without decoding (or even understanding) the rest of the file.
fn expose_outputs(model: &[u8], names: &[String]) -> Vec<u8> {
    fn varint(mut n: usize, out: &mut Vec<u8>) {
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(byte);
                return;
            }
            out.push(byte | 0x80);
        }
    }
    fn field(number: usize, payload: &[u8], out: &mut Vec<u8>) {
        varint(number << 3 | 2, out); // length-delimited
        varint(payload.len(), out);
        out.extend_from_slice(payload);
    }
    let mut graph = Vec::new();
    for name in names {
        let tensor = [0x08, 0x01]; // TypeProto.Tensor { elem_type: FLOAT }
        let mut ty = Vec::new();
        field(1, &tensor, &mut ty); // TypeProto.tensor_type
        let mut info = Vec::new();
        field(1, name.as_bytes(), &mut info); // ValueInfoProto.name
        field(2, &ty, &mut info); // ValueInfoProto.type
        field(12, &info, &mut graph); // GraphProto.output
    }
    let mut out = model.to_vec();
    field(7, &graph, &mut out); // ModelProto.graph
    out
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
        let decoder_path = dir.join("decoder.onnx");
        let names: Vec<String> = ALIGN_LAYERS.iter().map(|&l| attention_output(l)).collect();
        let patched = std::fs::read(&decoder_path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| session_from_memory(&expose_outputs(&bytes, &names)));
        let (decoder, aligns) = match patched {
            Ok(s) => (s, true),
            Err(e) => {
                log::warn!("word alignment unavailable: {e:#}");
                (session(&decoder_path)?, false)
            }
        };
        Ok(Self {
            encoder: session(&dir.join("encoder.onnx"))?,
            decoder,
            aligns,
            tokenizer,
            eos: id("eos_token_id", 0),
            pad: id("pad_token_id", 65000),
            decoder_start: id("decoder_start_token_id", 65000),
        })
    }

    pub fn translate(&mut self, text: &str) -> Result<Translated> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Translated {
                text: String::new(),
                groups: Vec::new(),
            });
        }
        let encoding = self
            .tokenizer
            .encode_char_offsets(text, true)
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
                "input_ids" => Tensor::from_array(([1usize, n], ids.clone())).map_err(ort_err)?,
                "attention_mask" => Tensor::from_array(([1usize, n], mask.clone())).map_err(ort_err)?,
            })
            .map_err(ort_err)?;
        let (shape, hidden) = enc_out[0].try_extract_tensor::<f32>().map_err(ort_err)?;
        let hidden_dim = shape[2] as usize;
        let hidden = hidden.to_vec();
        drop(enc_out);

        let max_len = (n * 2 + 10).min(256);
        let mut out = vec![self.decoder_start];
        // Cross-attention of the step that produced end-of-sentence: by then
        // every target token is an input, so it covers the whole sentence.
        let mut attention: Option<Vec<f32>> = None;
        for _ in 0..max_len {
            let t = out.len();
            let outputs = self
                .decoder
                .run(ort::inputs! {
                    "input_ids" => Tensor::from_array(([1usize, t], out.clone())).map_err(ort_err)?,
                    "encoder_hidden_states" => Tensor::from_array(([1usize, n, hidden_dim], hidden.clone())).map_err(ort_err)?,
                    "encoder_attention_mask" => Tensor::from_array(([1usize, n], mask.clone())).map_err(ort_err)?,
                })
                .map_err(ort_err)?;
            let (shape, data) = outputs["logits"].try_extract_tensor::<f32>().map_err(ort_err)?;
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
                if self.aligns {
                    attention = mean_attention(&outputs, t, n);
                }
                break;
            }
            out.push(next);
            // Guard against degenerate loops ("la la la la ...").
            if out.len() > 8 && out[out.len() - 4..].iter().all(|&x| x == next) {
                break;
            }
        }

        let target_ids: Vec<u32> = out[1..].iter().map(|&i| i as u32).collect();
        let translated = self
            .tokenizer
            .decode(&target_ids, true)
            .map_err(|e| anyhow!("detokenize: {e}"))?
            .trim()
            .to_string();

        let groups = attention
            .and_then(|a| {
                let source = source_words(text, encoding.get_offsets(), &ids, self.eos);
                let target_tokens: Vec<String> = target_ids
                    .iter()
                    .map(|&i| self.tokenizer.id_to_token(i).unwrap_or_default())
                    .collect();
                let target = target_words(&target_tokens, &translated)?;
                Some(align(&a, n, &source, text, &target, &translated))
            })
            .unwrap_or_default();

        Ok(Translated {
            text: translated,
            groups,
        })
    }
}

/// Averages the alignment layers and heads into a `[t, n]` matrix.
fn mean_attention(outputs: &ort::session::SessionOutputs, t: usize, n: usize) -> Option<Vec<f32>> {
    let mut sum = vec![0f32; t * n];
    let mut count = 0usize;
    for layer in ALIGN_LAYERS {
        let value = outputs.get(attention_output(layer))?;
        let (shape, data) = value.try_extract_tensor::<f32>().ok()?;
        // [batch * heads, t, n]
        if shape.len() != 3 || shape[1] as usize != t || shape[2] as usize != n {
            return None;
        }
        for head in data.chunks_exact(t * n) {
            for (acc, v) in sum.iter_mut().zip(head) {
                *acc += v;
            }
            count += 1;
        }
    }
    (count > 0).then(|| sum.into_iter().map(|v| v / count as f32).collect())
}

/// Whitespace word index of each source token (`None` for special tokens).
fn source_words(text: &str, offsets: &[(usize, usize)], ids: &[i64], eos: i64) -> Vec<Option<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut word_of_char = Vec::with_capacity(chars.len());
    let mut word = 0usize;
    let mut in_word = false;
    for c in &chars {
        if c.is_whitespace() {
            if in_word {
                word += 1;
                in_word = false;
            }
            word_of_char.push(None);
        } else {
            in_word = true;
            word_of_char.push(Some(word));
        }
    }
    ids.iter()
        .zip(offsets)
        .map(|(&id, &(start, end))| {
            if id == eos || start >= end {
                return None;
            }
            (start..end.min(word_of_char.len())).find_map(|i| word_of_char[i])
        })
        .collect()
}

/// Whitespace word index of each target token, or `None` if the tokens and
/// the decoded text do not split into the same words.
fn target_words(tokens: &[String], decoded: &str) -> Option<Vec<Option<usize>>> {
    let mut words: Vec<String> = Vec::new();
    let mut of_token = Vec::with_capacity(tokens.len());
    let mut open = false;
    for token in tokens {
        let starts = token.starts_with('\u{2581}');
        let piece = token.trim_start_matches('\u{2581}');
        if piece.is_empty() {
            // A bare word separator: the next piece starts a new word.
            open = false;
            of_token.push(None);
            continue;
        }
        if starts || !open {
            words.push(String::new());
            open = true;
        }
        words.last_mut()?.push_str(piece);
        of_token.push(Some(words.len() - 1));
    }
    let expected: Vec<&str> = decoded.split_whitespace().collect();
    (words.len() == expected.len()).then_some(of_token)
}

fn is_word(w: &str) -> bool {
    w.chars().any(char::is_alphanumeric)
}

/// Links each translated word to the original word it attends to most (and
/// each original word to its strongest translated word), then joins linked
/// words into groups, so multi-word expressions ("take care of" / "cuidar
/// de") end up together.
fn align(
    attention: &[f32],
    n: usize,
    source: &[Option<usize>],
    source_text: &str,
    target: &[Option<usize>],
    target_text: &str,
) -> Vec<AlignGroup> {
    let src_words: Vec<&str> = source_text.split_whitespace().collect();
    let tgt_words: Vec<&str> = target_text.split_whitespace().collect();
    let (ns, nt) = (src_words.len(), tgt_words.len());
    if ns == 0 || nt == 0 {
        return Vec::new();
    }

    // Word-level scores: for each target word, the share of attention that
    // lands on each source word, averaged over the word's tokens.
    let mut score = vec![0f32; nt * ns];
    let mut tokens_in = vec![0usize; nt];
    for (k, tw) in target.iter().enumerate() {
        let Some(tw) = *tw else { continue };
        let row = &attention[k * n..(k + 1) * n];
        // Ignore special tokens (mostly end-of-sentence, which soaks up
        // attention) and renormalise over real words.
        let total: f32 = row.iter().zip(source).filter(|(_, s)| s.is_some()).map(|(v, _)| v).sum();
        if total <= 0.0 {
            continue;
        }
        for (v, s) in row.iter().zip(source) {
            if let Some(sw) = *s {
                score[tw * ns + sw] += v / total;
            }
        }
        tokens_in[tw] += 1;
    }
    for tw in 0..nt {
        if tokens_in[tw] > 1 {
            for sw in 0..ns {
                score[tw * ns + sw] /= tokens_in[tw] as f32;
            }
        }
    }

    let mut links = Vec::new();
    for tw in (0..nt).filter(|&w| is_word(tgt_words[w]) && tokens_in[w] > 0) {
        if let Some(sw) = (0..ns)
            .filter(|&w| is_word(src_words[w]))
            .max_by(|&a, &b| score[tw * ns + a].total_cmp(&score[tw * ns + b]))
            && score[tw * ns + sw] > 0.15
        {
            links.push((sw, tw));
        }
    }
    for sw in (0..ns).filter(|&w| is_word(src_words[w])) {
        if let Some(tw) = (0..nt)
            .filter(|&w| is_word(tgt_words[w]) && tokens_in[w] > 0)
            .max_by(|&a, &b| score[a * ns + sw].total_cmp(&score[b * ns + sw]))
            && score[tw * ns + sw] > 0.3
        {
            links.push((sw, tw));
        }
    }

    // Union-find over source words (0..ns) and target words (ns..ns + nt).
    let mut parent: Vec<usize> = (0..ns + nt).collect();
    fn root(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for &(sw, tw) in &links {
        let (a, b) = (root(&mut parent, sw), root(&mut parent, ns + tw));
        parent[a] = b;
    }
    let mut linked = vec![false; ns + nt];
    for &(sw, tw) in &links {
        linked[sw] = true;
        linked[ns + tw] = true;
    }
    let mut groups: Vec<(usize, AlignGroup)> = Vec::new();
    for node in (0..ns + nt).filter(|&x| linked[x]) {
        let r = root(&mut parent, node);
        let i = match groups.iter().position(|(g, _)| *g == r) {
            Some(i) => i,
            None => {
                groups.push((
                    r,
                    AlignGroup {
                        source: Vec::new(),
                        target: Vec::new(),
                    },
                ));
                groups.len() - 1
            }
        };
        if node < ns {
            groups[i].1.source.push(node);
        } else {
            groups[i].1.target.push(node - ns);
        }
    }
    groups.into_iter().map(|(_, g)| g).collect()
}
