//! Orchestrates a live session:
//!
//! ```text
//! Core Audio tap ──► VAD/segmenter ──► Whisper ──► speaker embedding ──► UI (segment)
//!                                         │                                   ▲
//!                                         └──────────► Opus-MT ───────────────┘ (translation)
//! ```
//!
//! Transcription and translation run on separate threads so the original
//! text is shown as soon as it is ready and the translation follows.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::audio::{Capture, SAMPLE_RATE};
use crate::diarizer::{Embedder, SpeakerTracker};
use crate::models;
use crate::segmenter::{Event, Segmenter};
use crate::transcriber::Transcriber;
use crate::translator::{AlignGroup, Translator};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfig {
    pub whisper_model: String,
    /// "auto", "en" or "es".
    pub input_language: String,
    /// "en" or "es".
    pub output_language: String,
    pub diarization: bool,
    pub max_speakers: u32,
    pub speaker_threshold: f32,
    pub pause_ms: u32,
    pub live_translation: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    state: &'static str,
    message: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Partial {
    text: String,
    lang: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    id: u64,
    start_ms: u64,
    end_ms: u64,
    speaker: Option<u32>,
    text: String,
    lang: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Translation {
    /// Segment id, or `None` for the live partial line.
    id: Option<u64>,
    text: String,
    target: String,
    /// Word correspondences with the original (finished segments only).
    groups: Vec<AlignGroup>,
}

/// Segment ids are unique for the whole app run, across sessions.
static NEXT_SEGMENT_ID: AtomicU64 = AtomicU64::new(1);

enum Job {
    Final { id: u64, text: String, lang: String },
    Partial { text: String, lang: String },
}

/// Settings that can change while a session is running.
pub struct LiveSettings {
    pub output_language: String,
    pub live_translation: bool,
}

pub struct Pipeline {
    stop: Arc<AtomicBool>,
    capture: Option<Capture>,
    threads: Vec<JoinHandle<()>>,
    pub live: Arc<RwLock<LiveSettings>>,
}

fn status(app: &AppHandle, state: &'static str, message: Option<String>) {
    let _ = app.emit("pipeline://status", Status { state, message });
}

impl Pipeline {
    pub fn start(
        app: AppHandle,
        models_root: PathBuf,
        config: SessionConfig,
        tracker: Arc<Mutex<SpeakerTracker>>,
    ) -> Result<Self> {
        // Fail fast if something is missing, before touching the audio.
        let whisper_dir = models::require(&models_root, &config.whisper_model)?;
        let speaker_dir = if config.diarization {
            Some(models::require(&models_root, "speaker-wespeaker")?)
        } else {
            None
        };
        // Only "System Audio Recording Only" is needed (no screen recording).
        use crate::audio::{Permission, permission, request_permission};
        let perm = match permission() {
            Permission::Unknown => request_permission(),
            p => p,
        };
        if perm == Permission::Denied {
            anyhow::bail!("permission:audio");
        }

        tracker
            .lock()
            .configure(config.speaker_threshold, config.max_speakers);
        status(&app, "loading", None);

        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(RwLock::new(LiveSettings {
            output_language: config.output_language.clone(),
            live_translation: config.live_translation,
        }));
        let (audio_tx, audio_rx) = bounded::<Vec<f32>>(512);
        let (job_tx, job_rx) = unbounded::<Job>();
        let (ready_tx, ready_rx) = bounded::<Result<(), String>>(1);

        let mut threads = Vec::new();
        {
            let (app, stop, live, root) =
                (app.clone(), stop.clone(), live.clone(), models_root.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("translate".into())
                    .spawn(move || translate_loop(app, root, job_rx, stop, live))?,
            );
        }
        {
            let (app, stop, live) = (app.clone(), stop.clone(), live.clone());
            let cfg = config.clone();
            threads.push(
                std::thread::Builder::new()
                    .name("transcribe".into())
                    .spawn(move || {
                        let setup = || -> Result<(Transcriber, Option<Embedder>)> {
                            let t = Transcriber::load(&whisper_dir, &cfg.input_language)?;
                            let e = speaker_dir.as_deref().map(Embedder::load).transpose()?;
                            Ok((t, e))
                        };
                        match setup() {
                            Ok((t, e)) => {
                                let _ = ready_tx.send(Ok(()));
                                transcribe_loop(
                                    app, cfg, audio_rx, job_tx, stop, live, t, e, tracker,
                                );
                            }
                            Err(err) => {
                                let _ = ready_tx.send(Err(format!("{err:#}")));
                            }
                        }
                    })?,
            );
        }

        let mut pipeline = Self {
            stop,
            capture: None,
            threads,
            live,
        };
        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                pipeline.stop();
                anyhow::bail!(e);
            }
            Err(_) => {
                pipeline.stop();
                anyhow::bail!("the transcription engine stopped unexpectedly");
            }
        }
        match Capture::start(audio_tx) {
            Ok(c) => pipeline.capture = Some(c),
            Err(e) => {
                pipeline.stop();
                return Err(e);
            }
        }
        status(&app, "listening", None);
        Ok(pipeline)
    }

    pub fn stop(&mut self) {
        if let Some(c) = self.capture.take() {
            c.stop();
        }
        self.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn transcribe_loop(
    app: AppHandle,
    cfg: SessionConfig,
    audio_rx: Receiver<Vec<f32>>,
    jobs: Sender<Job>,
    stop: Arc<AtomicBool>,
    live: Arc<RwLock<LiveSettings>>,
    mut whisper: Transcriber,
    mut embedder: Option<Embedder>,
    tracker: Arc<Mutex<SpeakerTracker>>,
) {
    let mut seg = Segmenter::new(cfg.pause_ms, 12);
    let mut events = Vec::new();
    let mut last_partial = Instant::now();
    let mut last_partial_len = 0usize;
    let mut last_level = Instant::now();
    let partial_every = Duration::from_millis(700);

    let finish = |samples: Vec<f32>,
                  start: usize,
                  whisper: &mut Transcriber,
                  embedder: &mut Option<Embedder>| {
        let transcript = match whisper.transcribe(&samples, false) {
            Ok(Some(t)) => t,
            Ok(None) => {
                let _ = app.emit(
                    "pipeline://partial",
                    Partial {
                        text: String::new(),
                        lang: String::new(),
                    },
                );
                return;
            }
            Err(e) => {
                log::error!("transcription failed: {e:#}");
                return;
            }
        };
        let id = NEXT_SEGMENT_ID.fetch_add(1, Ordering::Relaxed);
        let speaker = embedder.as_mut().map(|emb| {
            let embedding = if samples.len() >= SAMPLE_RATE {
                emb.embed(&samples).ok()
            } else {
                None
            };
            tracker.lock().assign(id, embedding)
        });
        let to_ms = |s: usize| (s as u64 * 1000) / SAMPLE_RATE as u64;
        let _ = app.emit(
            "pipeline://segment",
            Segment {
                id,
                start_ms: to_ms(start),
                end_ms: to_ms(start + samples.len()),
                speaker,
                text: transcript.text.clone(),
                lang: transcript.lang.clone(),
            },
        );
        let _ = app.emit(
            "pipeline://partial",
            Partial {
                text: String::new(),
                lang: String::new(),
            },
        );
        let _ = jobs.send(Job::Final {
            id,
            text: transcript.text,
            lang: transcript.lang,
        });
    };

    loop {
        let stopping = stop.load(Ordering::SeqCst);
        match audio_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => {
                seg.push(&chunk, &mut events);
                // Drain whatever piled up while Whisper was busy.
                while let Ok(chunk) = audio_rx.try_recv() {
                    seg.push(&chunk, &mut events);
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                if !stopping {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        if stopping {
            seg.flush(&mut events);
        }

        if last_level.elapsed() > Duration::from_millis(100) {
            last_level = Instant::now();
            let _ = app.emit("pipeline://level", seg.level);
        }

        let mut speaking = false;
        for ev in events.drain(..) {
            match ev {
                Event::Speaking => speaking = true,
                Event::Utterance { samples, start } => {
                    finish(samples, start, &mut whisper, &mut embedder);
                    last_partial_len = 0;
                }
            }
        }

        if stopping {
            break;
        }

        // Live partial line while the utterance is still open.
        if speaking
            && last_partial.elapsed() >= partial_every
            && let Some(open) = seg.open_utterance()
            && open.len() >= SAMPLE_RATE / 2
            && open.len() > last_partial_len + SAMPLE_RATE / 4
        {
            last_partial = Instant::now();
            last_partial_len = open.len();
            let open = open.to_vec();
            if let Ok(Some(t)) = whisper.transcribe(&open, true) {
                let _ = app.emit(
                    "pipeline://partial",
                    Partial {
                        text: t.text.clone(),
                        lang: t.lang.clone(),
                    },
                );
                if live.read().live_translation {
                    let _ = jobs.send(Job::Partial {
                        text: t.text,
                        lang: t.lang,
                    });
                }
            }
        }
    }
    status(&app, "idle", None);
}

fn translate_loop(
    app: AppHandle,
    root: PathBuf,
    jobs: Receiver<Job>,
    stop: Arc<AtomicBool>,
    live: Arc<RwLock<LiveSettings>>,
) {
    let mut engines: Vec<(String, Translator)> = Vec::new();
    let mut warned: Vec<String> = Vec::new();

    loop {
        let job = match jobs.recv_timeout(Duration::from_millis(200)) {
            Ok(j) => j,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }
            Err(_) => break,
        };
        // Only the newest partial matters; finals are never dropped.
        let mut batch = vec![job];
        while let Ok(j) = jobs.try_recv() {
            batch.push(j);
        }
        let last_partial = batch.iter().rposition(|j| matches!(j, Job::Partial { .. }));
        let batch: Vec<Job> = batch
            .into_iter()
            .enumerate()
            .filter(|(i, j)| !matches!(j, Job::Partial { .. }) || Some(*i) == last_partial)
            .map(|(_, j)| j)
            .collect();

        for job in batch {
            let (id, text, lang) = match job {
                Job::Final { id, text, lang } => (Some(id), text, lang),
                Job::Partial { text, lang } => (None, text, lang),
            };
            let target = live.read().output_language.clone();
            if lang == target {
                continue; // Already in the output language.
            }
            let source = if lang == "es" { "es" } else { "en" };
            if source == target {
                continue;
            }
            let model = format!("opus-mt-{source}-{target}");
            if !engines.iter().any(|(m, _)| *m == model) {
                match models::require(&root, &model).and_then(|dir| Translator::load(&dir)) {
                    Ok(t) => engines.push((model.clone(), t)),
                    Err(e) => {
                        if !warned.contains(&model) {
                            warned.push(model.clone());
                            log::warn!("translation unavailable: {e:#}");
                            status(&app, "warning", Some(format!("translation:{model}")));
                        }
                        continue;
                    }
                }
            }
            let engine = &mut engines.iter_mut().find(|(m, _)| *m == model).unwrap().1;
            match engine.translate(&text) {
                Ok(t) => {
                    let _ = app.emit(
                        "pipeline://translation",
                        Translation {
                            id,
                            text: t.text,
                            target,
                            groups: if id.is_some() { t.groups } else { Vec::new() },
                        },
                    );
                }
                Err(e) => log::error!("translation failed: {e:#}"),
            }
        }
    }
}
