# Esperanto

Desktop app (Tauri v2 + React) that captures the audio played by your Mac — Teams, Meet, Zoom… — and shows its live **transcription** and **translation** (English ⇄ Spanish), telling the **speakers** apart. Everything runs locally; see [SPEC.md](SPEC.md).

## How it works

```
Core Audio process tap (system audio only → 16 kHz mono, no screen, no microphone)
      │
      ▼
Energy VAD / segmenter ──► Whisper (whisper.cpp, Metal) ──► live line + final segments
                                    │
                                    ├──► WeSpeaker embedding (sherpa-onnx model, ONNX Runtime) ──► online speaker clustering
                                    └──► Opus-MT (MarianMT ONNX, ONNX Runtime) ──► translation + word alignment
```

Hovering a word in a finished line highlights what it corresponds to in the
other language (whole expressions included). The alignment comes from the
translator's own cross-attention, exposed as extra outputs when the decoder
is loaded, so it needs no extra model.

| Area | Code |
|---|---|
| Audio capture | `src-tauri/src/audio.rs` |
| Voice activity / utterances | `src-tauri/src/segmenter.rs` |
| Transcription | `src-tauri/src/transcriber.rs` |
| Translation & word alignment | `src-tauri/src/translator.rs` |
| Speakers (diarization) | `src-tauri/src/diarizer.rs` |
| Model catalog & download | `src-tauri/src/models.rs` |
| Session orchestration | `src-tauri/src/pipeline.rs` |
| UI | `src/` |

Models are not bundled: the app downloads them on demand into
`~/Library/Application Support/com.mdiazn80.esperanto/models` and works offline afterwards.

| Model | Source | Size |
|---|---|---|
| Whisper tiny / base / small / large-v3-turbo (q5) | `ggerganov/whisper.cpp` | 75–547 MB |
| Opus-MT en→es, es→en (quantized ONNX) | `Xenova/opus-mt-*` | ~115 MB each |
| WeSpeaker ResNet34 | sherpa-onnx speaker-recognition models | 26 MB |

## Tauri plugins

| Plugin | Use |
|---|---|
| `single-instance` | A second launch focuses the existing window |
| `window-state` | Remembers window size and position |
| `store` | Persists the settings |
| `log` | Logs to stdout, the webview console and `~/Library/Logs/com.mdiazn80.esperanto` |
| `dialog` | Save dialog for exporting, confirmations |
| `clipboard-manager` | Copy the transcript |
| `opener` | Opens the macOS privacy settings |

## Appearance

Settings → General lets the user choose the interface appearance (System / Light / Dark) and the app icon (Match appearance / Light / Dark). The Dock icon switches at runtime; the icon inside the bundle (Finder, Launchpad) is the light one. Both variants live in `icon/` and `task icons` regenerates everything from `icon/icon.png`.

## Development

Requirements: macOS 14.4+, Xcode command line tools, Rust, Node + pnpm, cmake, [Task](https://taskfile.dev).

```bash
task setup     # toolchain + dependencies
task dev       # run in development mode
task build     # release .app + .dmg
task           # list every task
```

## Permission

Esperanto captures audio with a Core Audio **process tap** (macOS 14.4+), so it only needs the **System Audio Recording Only** permission (`NSAudioCaptureUsageDescription`), shown under *Privacy & Security → Screen & System Audio Recording*. It does **not** request screen recording or the microphone.

macOS asks the first time you press **Start**. `task reset:permission` resets it. In `task dev` the permission belongs to the terminal that launched the app, so test the real prompt with a built `.app` (`task build:app`).

Apple has no public API to *query* this permission; the app uses the TCC SPI (`TCCAccessPreflight` / `TCCAccessRequest`) only to show its state in the UI. Capture itself relies solely on public Core Audio APIs.
