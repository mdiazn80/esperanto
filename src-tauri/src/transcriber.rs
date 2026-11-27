//! Speech to text with whisper.cpp (Metal accelerated on Apple Silicon).

use std::path::Path;

use anyhow::{Result, anyhow};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::audio::SAMPLE_RATE;

pub struct Transcript {
    pub text: String,
    pub lang: String,
}

pub struct Transcriber {
    // The context must outlive the state created from it.
    _ctx: WhisperContext,
    state: WhisperState,
    language: Option<String>,
    threads: i32,
}

impl Transcriber {
    pub fn load(model_dir: &Path, language: &str) -> Result<Self> {
        whisper_rs::install_logging_hooks();
        let path = model_dir.join("model.bin");
        let mut params = WhisperContextParameters::default();
        params.use_gpu(true);
        params.flash_attn(true);
        let ctx = WhisperContext::new_with_params(
            path.to_str().ok_or_else(|| anyhow!("invalid model path"))?,
            params,
        )
        .map_err(|e| anyhow!("cannot load Whisper model: {e}"))?;
        let state = ctx
            .create_state()
            .map_err(|e| anyhow!("whisper state: {e}"))?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8) as i32)
            .unwrap_or(4);
        Ok(Self {
            _ctx: ctx,
            state,
            language: (language != "auto").then(|| language.to_string()),
            threads,
        })
    }

    /// `partial` trades accuracy for speed: used for the live line.
    pub fn transcribe(&mut self, samples: &[f32], partial: bool) -> Result<Option<Transcript>> {
        // Whisper refuses inputs under one second: pad with silence.
        let min = SAMPLE_RATE + SAMPLE_RATE / 10;
        let padded;
        let audio = if samples.len() < min {
            let mut v = samples.to_vec();
            v.resize(min, 0.0);
            padded = v;
            &padded[..]
        } else {
            samples
        };

        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_n_threads(self.threads);
        p.set_language(Some(self.language.as_deref().unwrap_or("auto")));
        p.set_translate(false);
        p.set_no_context(true);
        p.set_single_segment(partial);
        p.set_no_timestamps(true);
        p.set_suppress_blank(true);
        p.set_suppress_nst(true);
        p.set_print_special(false);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        if partial {
            p.set_temperature_inc(0.0);
        }

        self.state
            .full(p, audio)
            .map_err(|e| anyhow!("whisper failed: {e}"))?;

        let mut text = String::new();
        let mut speech_segments = 0;
        for segment in self.state.as_iter() {
            if segment.no_speech_probability() > 0.6 {
                continue;
            }
            if let Ok(s) = segment.to_str_lossy() {
                let s = s.trim();
                if s.is_empty() || is_noise_tag(s) {
                    continue;
                }
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(s);
                speech_segments += 1;
            }
        }
        if speech_segments == 0 {
            return Ok(None);
        }
        let lang = match &self.language {
            Some(l) => l.clone(),
            None => whisper_rs::get_lang_str(self.state.full_lang_id_from_state())
                .unwrap_or("en")
                .to_string(),
        };
        Ok(Some(Transcript { text, lang }))
    }
}

/// Whisper emits tags such as `[BLANK_AUDIO]`, `(music)` or `*laughs*` for non speech.
fn is_noise_tag(s: &str) -> bool {
    let wrapped = |o: char, c: char| s.starts_with(o) && s.ends_with(c);
    wrapped('[', ']')
        || wrapped('(', ')')
        || wrapped('*', '*')
        || s.chars().all(|c| !c.is_alphanumeric())
}
