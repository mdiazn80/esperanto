# Esperanto: Specification

| Field | Value |
|---|---|
| Version | 0.1 (draft) |
| Date | 27/11/2026 |
| Author | Miguel |

## 1. Description

Esperanto is a desktop application built on the **Tauri v2** framework. It captures the computer's audio and processes it to produce its transcription and its simultaneous translation into the output language chosen by the user.

### Goal

The goal of the application is to help people understand English better. Transcription helps train the ear, and translation is an extra aid.

## 2. Scope

### First scope

- **Platform:** macOS.
- **Functionality:**
  - Transcription of the captured audio.
  - Simultaneous translation of that transcription into the output language (English or Spanish).

## 3. Requirements

### 3.1 Audio capture

- FR-01: The application must capture the system audio. The microphone is not captured.
- FR-02: The application must process the captured audio.
- FR-02b: The typical use is capturing audio from meeting applications such as Microsoft Teams, Google Meet or Zoom.

### 3.2 Transcription

- FR-03: The application must generate the transcription of the captured audio.
- FR-03b: Transcription must be performed with the lowest possible latency.

### 3.3 Translation

- FR-04: The application must translate the transcription simultaneously into the output language.
- FR-05: The user selects the output language using a selector.
- FR-06: The available output languages are English and Spanish.
- FR-06b: Translation must be performed with the lowest possible latency.

### 3.4 Speakers

- FR-07: The typical case is a conversation between two speakers.
- FR-08: Optionally, the application can detect different speakers. Since Teams, Meet and Zoom mix all participants into a single audio output, there is no per-person channel: detection is done by recognizing each voice (diarization).
- FR-09: The user can give a name to each detected speaker.
- FR-10: In the transcription, the text of each detected speaker is shown in a different color.
- FR-10b: Live diarization can confuse similar voices, especially at the beginning; for that reason the user can correct the assignment and give names.

### 3.5 Interface languages

- FR-11: The interface must be available in English and Spanish.
- FR-12: English is the default language.

### 3.6 Platform and technology

- TR-01: The application is developed with Tauri v2.
- TR-02: In the first scope, the application runs on macOS.
- TR-03: Everything runs locally on the Mac, with no dependency on servers or the cloud.
- TR-04: The application uses three AI models:

| Function | Model |
|---|---|
| Transcription | Whisper (whisper.cpp) |
| Translation | Opus-MT |
| Speakers (diarization) | Lightweight voice-embedding model, such as those from sherpa-onnx or pyannote |
