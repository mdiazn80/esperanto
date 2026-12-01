//! Integration tests against the real models. They are ignored by default
//! because they need the models on disk:
//!
//! ESPERANTO_MODELS=<models dir> ESPERANTO_AUDIO=<dir with a1/a2/b1.wav> \
//!   cargo test -- --ignored --nocapture

use std::path::PathBuf;

use crate::diarizer::{Embedder, SpeakerTracker};
use crate::segmenter::{Event, Segmenter};
use crate::transcriber::Transcriber;
use crate::translator::Translator;

fn models() -> PathBuf {
    PathBuf::from(std::env::var("ESPERANTO_MODELS").expect("set ESPERANTO_MODELS"))
}

/// Reads a 32-bit float mono WAV (as produced by `say --data-format=LEF32@16000`).
fn wav(name: &str) -> Vec<f32> {
    let dir = PathBuf::from(std::env::var("ESPERANTO_AUDIO").expect("set ESPERANTO_AUDIO"));
    let bytes = std::fs::read(dir.join(name)).unwrap();
    let pos = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
    bytes[pos..]
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn cos(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[test]
#[ignore]
fn translates_english_to_spanish() {
    let mut t = Translator::load(&models().join("opus-mt-en-es")).unwrap();
    let start = std::time::Instant::now();
    let out = t
        .translate("Good morning everyone, thanks for joining the meeting today.")
        .unwrap();
    println!("translation ({:?}): {}", start.elapsed(), out.text);
    assert!(out.text.to_lowercase().contains("buenos días"), "{}", out.text);
}

#[test]
#[ignore]
fn aligns_words_and_expressions() {
    let mut t = Translator::load(&models().join("opus-mt-en-es")).unwrap();
    let source = "I need to take care of my little brother tomorrow.";
    let out = t.translate(source).unwrap();
    let src: Vec<&str> = source.split_whitespace().collect();
    let tgt: Vec<&str> = out.text.split_whitespace().collect();
    let show = |g: &crate::translator::AlignGroup| {
        let s: Vec<&str> = g.source.iter().map(|&i| src[i]).collect();
        let t: Vec<&str> = g.target.iter().map(|&i| tgt[i]).collect();
        format!("{} = {}", s.join(" "), t.join(" "))
    };
    let groups: Vec<String> = out.groups.iter().map(show).collect();
    println!("{} -> {}\n{groups:#?}", source, out.text);
    let partner = |word: &str| {
        out.groups
            .iter()
            .find(|g| g.target.iter().any(|&i| tgt[i] == word))
            .map(show)
            .unwrap_or_default()
    };
    assert!(partner("hermano").contains("brother"), "{groups:?}");
    assert!(partner("cuidar").contains("care"), "{groups:?}");
}

#[test]
#[ignore]
fn transcribes_and_separates_speakers() {
    let mut whisper = Transcriber::load(&models().join("whisper-base"), "en").unwrap();
    let mut emb = Embedder::load(&models().join("speaker-wespeaker")).unwrap();
    let (a1, a2, b1) = (wav("a1.wav"), wav("a2.wav"), wav("b1.wav"));

    let start = std::time::Instant::now();
    let t = whisper.transcribe(&a1, false).unwrap().unwrap();
    println!("whisper ({:?}): [{}] {}", start.elapsed(), t.lang, t.text);
    assert!(t.text.to_lowercase().contains("meeting"));

    let (ea1, ea2, eb1) = (
        emb.embed(&a1).unwrap(),
        emb.embed(&a2).unwrap(),
        emb.embed(&b1).unwrap(),
    );
    let same = cos(&ea1, &ea2);
    let diff = cos(&ea1, &eb1);
    println!("same speaker {same:.3}, different speaker {diff:.3}");
    assert!(same > diff + 0.15);

    let mut tracker = SpeakerTracker::default();
    tracker.configure(0.5, 6);
    let s1 = tracker.assign(1, Some(ea1));
    let s2 = tracker.assign(2, Some(eb1));
    let s3 = tracker.assign(3, Some(ea2));
    println!("speakers: {s1} {s2} {s3}");
    assert_eq!(s1, s3);
    assert_ne!(s1, s2);
}

#[test]
fn segmenter_splits_on_pauses() {
    let tone = |n: usize| {
        (0..n)
            .map(|i| (i as f32 * 0.05).sin() * 0.2)
            .collect::<Vec<f32>>()
    };
    let silence = |n: usize| vec![0.0f32; n];
    let mut seg = Segmenter::new(500, 12);
    let mut events = Vec::new();
    let mut audio = silence(8000);
    audio.extend(tone(16000));
    audio.extend(silence(16000));
    audio.extend(tone(24000));
    audio.extend(silence(16000));
    for chunk in audio.chunks(1600) {
        seg.push(chunk, &mut events);
    }
    let utterances: Vec<usize> = events
        .iter()
        .filter_map(|e| match e {
            Event::Utterance { samples, .. } => Some(samples.len()),
            _ => None,
        })
        .collect();
    assert_eq!(utterances.len(), 2, "{utterances:?}");
}

/// Needs the "System Audio Recording Only" permission for the process that
/// runs the test (the terminal). Plays a WAV and checks the tap hears it.
#[test]
#[ignore]
fn captures_system_audio() {
    use crate::audio::{Capture, permission};
    println!("permission: {:?}", permission());
    let (tx, rx) = crossbeam_channel::unbounded();
    let capture = Capture::start(tx).expect("tap");
    let dir = PathBuf::from(std::env::var("ESPERANTO_AUDIO").expect("set ESPERANTO_AUDIO"));
    let status = std::process::Command::new("afplay")
        .arg(dir.join("a1.wav"))
        .status()
        .unwrap();
    assert!(status.success());
    capture.stop();
    let samples: Vec<f32> = rx.try_iter().flatten().collect();
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    println!(
        "captured {} samples ({:.1} s), peak {peak:.3}",
        samples.len(),
        samples.len() as f32 / 16000.0
    );
    assert!(samples.len() > 16000 * 3);
    assert!(peak > 0.01, "silence: permission missing?");

    // The resampled capture must still be intelligible for Whisper.
    if std::env::var("ESPERANTO_MODELS").is_ok() {
        let mut whisper = Transcriber::load(&models().join("whisper-base"), "en").unwrap();
        let t = whisper.transcribe(&samples, false).unwrap().unwrap();
        println!("from capture: {}", t.text);
        assert!(t.text.to_lowercase().contains("meeting"));
    }
}
