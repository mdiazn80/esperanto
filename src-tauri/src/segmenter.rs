//! Energy based voice activity detection and utterance segmentation.
//!
//! Low latency (FR-03b) comes from two things: utterances are closed as soon
//! as a short pause is detected, and while someone is still talking the open
//! utterance is periodically re-transcribed to show a live "partial" line.

use crate::audio::SAMPLE_RATE;

const FRAME: usize = SAMPLE_RATE * 30 / 1000; // 30 ms
const PRE_ROLL_FRAMES: usize = 7; // ~200 ms kept before speech onset
const MIN_SPEECH_MS: usize = 300;

pub enum Event {
    /// The open utterance grew; the caller may refresh its partial transcript.
    Speaking,
    /// A finished utterance: samples and absolute start offset (in samples).
    Utterance { samples: Vec<f32>, start: usize },
}

pub struct Segmenter {
    pause_frames: usize,
    max_samples: usize,
    pending: Vec<f32>,
    buffer: Vec<f32>,
    pre_roll: std::collections::VecDeque<Vec<f32>>,
    in_speech: bool,
    silence_run: usize,
    speech_frames: usize,
    noise_floor: f32,
    /// Samples consumed since the start of the session.
    clock: usize,
    utterance_start: usize,
    pub level: f32,
}

impl Segmenter {
    pub fn new(pause_ms: u32, max_utterance_s: u32) -> Self {
        Self {
            pause_frames: (pause_ms as usize / 30).max(5),
            max_samples: max_utterance_s.max(3) as usize * SAMPLE_RATE,
            pending: Vec::new(),
            buffer: Vec::new(),
            pre_roll: Default::default(),
            in_speech: false,
            silence_run: 0,
            speech_frames: 0,
            noise_floor: 0.002,
            clock: 0,
            utterance_start: 0,
            level: 0.0,
        }
    }

    pub fn open_utterance(&self) -> Option<&[f32]> {
        (self.in_speech && !self.buffer.is_empty()).then_some(&self.buffer[..])
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<Event>) {
        self.pending.extend_from_slice(samples);
        let mut offset = 0;
        let mut grew = false;
        while self.pending.len() - offset >= FRAME {
            let frame = self.pending[offset..offset + FRAME].to_vec();
            offset += FRAME;
            self.clock += FRAME;
            grew |= self.process_frame(frame, out);
        }
        self.pending.drain(..offset);
        if grew {
            out.push(Event::Speaking);
        }
    }

    /// Closes whatever is open (used when the session stops).
    pub fn flush(&mut self, out: &mut Vec<Event>) {
        if self.in_speech {
            self.close(out);
        }
    }

    fn process_frame(&mut self, frame: Vec<f32>, out: &mut Vec<Event>) -> bool {
        let rms = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
        self.level = self.level * 0.7 + rms * 0.3;

        // Track the background level: fall fast, rise slowly.
        if rms < self.noise_floor {
            self.noise_floor = self.noise_floor * 0.9 + rms * 0.1;
        } else {
            self.noise_floor = (self.noise_floor * 0.999 + rms * 0.001).min(0.05);
        }
        let threshold = (self.noise_floor * 3.0).max(0.006);
        let voiced = rms > threshold;

        if !self.in_speech {
            self.pre_roll.push_back(frame);
            if self.pre_roll.len() > PRE_ROLL_FRAMES {
                self.pre_roll.pop_front();
            }
            if voiced {
                self.in_speech = true;
                self.silence_run = 0;
                self.speech_frames = 1;
                self.utterance_start = self.clock - self.pre_roll.len() * FRAME;
                self.buffer = self.pre_roll.drain(..).flatten().collect();
                return true;
            }
            return false;
        }

        self.buffer.extend_from_slice(&frame);
        if voiced {
            self.silence_run = 0;
            self.speech_frames += 1;
        } else {
            self.silence_run += 1;
        }

        if self.silence_run >= self.pause_frames {
            self.close(out);
        } else if self.buffer.len() >= self.max_samples {
            self.split_long(out);
        }
        true
    }

    fn close(&mut self, out: &mut Vec<Event>) {
        self.in_speech = false;
        // Trim most of the trailing silence, keep ~150 ms.
        let keep_tail = (self.silence_run.saturating_sub(5)) * FRAME;
        let len = self.buffer.len().saturating_sub(keep_tail);
        self.buffer.truncate(len);
        let samples = std::mem::take(&mut self.buffer);
        if self.speech_frames * 30 >= MIN_SPEECH_MS {
            out.push(Event::Utterance {
                samples,
                start: self.utterance_start,
            });
        }
        self.silence_run = 0;
        self.speech_frames = 0;
    }

    /// The speaker never paused: cut at the quietest point of the last 3 s.
    fn split_long(&mut self, out: &mut Vec<Event>) {
        let search_from = self.buffer.len().saturating_sub(3 * SAMPLE_RATE);
        let mut best = self.buffer.len();
        let mut best_energy = f32::MAX;
        let mut i = search_from;
        while i + FRAME <= self.buffer.len() {
            let e: f32 = self.buffer[i..i + FRAME].iter().map(|s| s * s).sum();
            if e < best_energy {
                best_energy = e;
                best = i + FRAME / 2;
            }
            i += FRAME;
        }
        let rest = self.buffer.split_off(best);
        let samples = std::mem::replace(&mut self.buffer, rest);
        out.push(Event::Utterance {
            samples,
            start: self.utterance_start,
        });
        self.utterance_start += best;
        self.speech_frames = self.buffer.len() / FRAME;
    }
}
