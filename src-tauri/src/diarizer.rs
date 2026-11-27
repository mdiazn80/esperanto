//! Speaker diarization (FR-07..FR-10b).
//!
//! Meeting apps mix every participant into a single stream, so speakers are
//! told apart by their voice: each utterance is turned into a voice embedding
//! with a sherpa-onnx (WeSpeaker) model, and embeddings are clustered online
//! by cosine similarity. The user can correct assignments; corrections move
//! the embedding to the right speaker so later decisions improve.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use ort::session::Session;
use ort::value::Tensor;
use rustfft::{FftPlanner, num_complex::Complex32};

use crate::audio::SAMPLE_RATE;
use crate::translator::session;

// ---------------------------------------------------------------------------
// Kaldi compatible log-mel filterbank (what WeSpeaker / 3D-Speaker expect).
// ---------------------------------------------------------------------------

const FRAME_LEN: usize = 400; // 25 ms
const FRAME_SHIFT: usize = 160; // 10 ms
const FFT_LEN: usize = 512;
const NUM_MELS: usize = 80;

struct Fbank {
    window: Vec<f32>,
    mel_banks: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn rustfft::Fft<f32>>,
}

impl Fbank {
    fn new() -> Self {
        // Povey window.
        let window = (0..FRAME_LEN)
            .map(|i| {
                let a = 2.0 * std::f32::consts::PI * i as f32 / (FRAME_LEN - 1) as f32;
                (0.5 - 0.5 * a.cos()).powf(0.85)
            })
            .collect();

        let mel = |f: f32| 1127.0 * (1.0 + f / 700.0).ln();
        let (low, high) = (mel(20.0), mel(SAMPLE_RATE as f32 / 2.0));
        let delta = (high - low) / (NUM_MELS + 1) as f32;
        let bin_hz = SAMPLE_RATE as f32 / FFT_LEN as f32;
        let mel_banks = (0..NUM_MELS)
            .map(|m| {
                let (l, c, r) = (
                    low + m as f32 * delta,
                    low + (m + 1) as f32 * delta,
                    low + (m + 2) as f32 * delta,
                );
                let mut first = None;
                let mut weights = Vec::new();
                for k in 0..FFT_LEN / 2 {
                    let mf = mel(k as f32 * bin_hz);
                    let w = if mf > l && mf < r {
                        if mf <= c {
                            (mf - l) / (c - l)
                        } else {
                            (r - mf) / (r - c)
                        }
                    } else {
                        0.0
                    };
                    if w > 0.0 {
                        first.get_or_insert(k);
                        weights.push(w);
                    } else if first.is_some() {
                        break;
                    }
                }
                (first.unwrap_or(0), weights)
            })
            .collect();

        let fft = FftPlanner::new().plan_fft_forward(FFT_LEN);
        Self {
            window,
            mel_banks,
            fft,
        }
    }

    /// Returns `frames x 80` features, mean normalized over time.
    fn compute(&self, samples: &[f32], scale: f32) -> (usize, Vec<f32>) {
        if samples.len() < FRAME_LEN {
            return (0, Vec::new());
        }
        let frames = 1 + (samples.len() - FRAME_LEN) / FRAME_SHIFT;
        let mut feats = Vec::with_capacity(frames * NUM_MELS);
        let mut buf = vec![Complex32::new(0.0, 0.0); FFT_LEN];
        let mut frame = [0f32; FRAME_LEN];
        for f in 0..frames {
            let start = f * FRAME_SHIFT;
            for (i, s) in samples[start..start + FRAME_LEN].iter().enumerate() {
                frame[i] = s * scale;
            }
            let mean = frame.iter().sum::<f32>() / FRAME_LEN as f32;
            frame.iter_mut().for_each(|s| *s -= mean);
            for i in (1..FRAME_LEN).rev() {
                frame[i] -= 0.97 * frame[i - 1];
            }
            frame[0] -= 0.97 * frame[0];
            for (i, b) in buf.iter_mut().enumerate() {
                *b = if i < FRAME_LEN {
                    Complex32::new(frame[i] * self.window[i], 0.0)
                } else {
                    Complex32::new(0.0, 0.0)
                };
            }
            self.fft.process(&mut buf);
            for (first, weights) in &self.mel_banks {
                let energy: f32 = weights
                    .iter()
                    .enumerate()
                    .map(|(j, w)| w * buf[first + j].norm_sqr())
                    .sum();
                feats.push(energy.max(f32::EPSILON).ln());
            }
        }
        // Global mean normalization (CMN).
        for m in 0..NUM_MELS {
            let mean = (0..frames).map(|f| feats[f * NUM_MELS + m]).sum::<f32>() / frames as f32;
            for f in 0..frames {
                feats[f * NUM_MELS + m] -= mean;
            }
        }
        (frames, feats)
    }
}

pub struct Embedder {
    session: Session,
    fbank: Fbank,
    input: String,
    scale: f32,
}

impl Embedder {
    pub fn load(dir: &Path) -> Result<Self> {
        let session = session(&dir.join("model.onnx"))?;
        let input = session.inputs()[0].name().to_string();
        // sherpa-onnx metadata: WeSpeaker models expect int16-range samples.
        let normalize = session
            .metadata()
            .ok()
            .and_then(|m| m.custom("normalize_samples"))
            .map(|v| v.trim() == "1")
            .unwrap_or(false);
        Ok(Self {
            session,
            fbank: Fbank::new(),
            input,
            scale: if normalize { 1.0 } else { 32768.0 },
        })
    }

    pub fn embed(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        let (frames, feats) = self.fbank.compute(samples, self.scale);
        if frames < 50 {
            return Err(anyhow!("utterance too short for a voice embedding"));
        }
        let out = self
            .session
            .run(ort::inputs! {
                self.input.as_str() => Tensor::from_array(([1usize, frames, NUM_MELS], feats)).map_err(|e| anyhow!("{e}"))?,
            })
            .map_err(|e| anyhow!("speaker model: {e}"))?;
        let (_, data) = out[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow!("{e}"))?;
        Ok(normalize(data.to_vec()))
    }
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= n);
    v
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// ---------------------------------------------------------------------------
// Online clustering with user corrections.
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct SpeakerTracker {
    pub threshold: f32,
    pub max_speakers: u32,
    next_id: u32,
    /// segment id -> (speaker id, embedding)
    segments: BTreeMap<u64, (u32, Option<Vec<f32>>)>,
    centroids: BTreeMap<u32, Vec<f32>>,
    last_speaker: Option<u32>,
}

impl SpeakerTracker {
    /// Speakers survive stop/start so the transcript stays consistent; only
    /// clearing the transcript forgets them.
    pub fn configure(&mut self, threshold: f32, max_speakers: u32) {
        self.threshold = threshold;
        self.max_speakers = max_speakers.max(1);
    }

    pub fn clear(&mut self) {
        *self = Self {
            threshold: self.threshold,
            max_speakers: self.max_speakers,
            ..Default::default()
        };
    }

    fn new_speaker(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// Assigns a speaker to a new segment. Without embedding (too short) the
    /// previous speaker is assumed, which is right most of the time.
    pub fn assign(&mut self, segment: u64, embedding: Option<Vec<f32>>) -> u32 {
        let speaker = match &embedding {
            None => self.last_speaker.unwrap_or_else(|| self.new_speaker()),
            Some(e) => {
                let best = self
                    .centroids
                    .iter()
                    .map(|(id, c)| (*id, cosine(e, c)))
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                match best {
                    Some((id, score)) if score >= self.threshold => id,
                    Some((id, _)) if self.centroids.len() as u32 >= self.max_speakers => id,
                    _ => self.new_speaker(),
                }
            }
        };
        self.segments.insert(segment, (speaker, embedding));
        self.last_speaker = Some(speaker);
        self.recompute(speaker);
        speaker
    }

    /// User correction (FR-10b). `speaker == 0` means "a new speaker".
    pub fn reassign(&mut self, segment: u64, speaker: u32) -> u32 {
        let speaker = if speaker == 0 {
            self.new_speaker()
        } else {
            speaker
        };
        self.next_id = self.next_id.max(speaker);
        if let Some(entry) = self.segments.get_mut(&segment) {
            let old = entry.0;
            entry.0 = speaker;
            self.recompute(old);
            self.recompute(speaker);
        }
        speaker
    }

    pub fn merge(&mut self, from: u32, into: u32) {
        for entry in self.segments.values_mut() {
            if entry.0 == from {
                entry.0 = into;
            }
        }
        if self.last_speaker == Some(from) {
            self.last_speaker = Some(into);
        }
        self.recompute(from);
        self.recompute(into);
    }

    fn recompute(&mut self, speaker: u32) {
        let mut sum: Option<Vec<f32>> = None;
        for (s, e) in self.segments.values() {
            if *s != speaker {
                continue;
            }
            if let Some(e) = e {
                match &mut sum {
                    None => sum = Some(e.clone()),
                    Some(acc) => acc.iter_mut().zip(e).for_each(|(a, b)| *a += b),
                }
            }
        }
        match sum {
            Some(v) => {
                self.centroids.insert(speaker, normalize(v));
            }
            None => {
                self.centroids.remove(&speaker);
            }
        }
    }
}
