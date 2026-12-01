import { invoke } from "@tauri-apps/api/core";
import { LazyStore } from "@tauri-apps/plugin-store";
import type { UiLanguage } from "./i18n";

export type Lang = "en" | "es";

/** State of the macOS "System Audio Recording Only" permission. */
export type AudioPermission = "granted" | "denied" | "unknown";

export interface ModelInfo {
  id: string;
  kind: "transcription" | "translation" | "diarization";
  name: string;
  sizeMb: number;
  installed: boolean;
}

/** Original and translated words that correspond to each other (word indices
 * of the whitespace-split, trimmed texts). */
export interface AlignGroup {
  source: number[];
  target: number[];
}

export interface Segment {
  id: number;
  startMs: number;
  endMs: number;
  speaker: number | null;
  text: string;
  lang: string;
  translation?: string;
  translationTarget?: string;
  alignment?: AlignGroup[];
}

export interface Settings {
  uiLanguage: UiLanguage;
  whisperModel: string;
  inputLanguage: "auto" | Lang;
  outputLanguage: Lang;
  diarization: boolean;
  maxSpeakers: number;
  speakerThreshold: number;
  pauseMs: number;
  liveTranslation: boolean;
  showTranslation: boolean;
  textSize: "s" | "m" | "l";
  /** Interface appearance. */
  theme: "system" | "light" | "dark";
  /** Dock icon variant; "auto" follows the effective appearance. */
  appIcon: "auto" | "light" | "dark";
}

export const DEFAULT_SETTINGS: Settings = {
  uiLanguage: "en", // FR-12: English by default.
  whisperModel: "whisper-base",
  inputLanguage: "en",
  outputLanguage: "es",
  diarization: true,
  maxSpeakers: 6,
  speakerThreshold: 0.5,
  pauseMs: 600,
  liveTranslation: true,
  showTranslation: true,
  textSize: "m",
  theme: "system",
  appIcon: "auto",
};

const store = new LazyStore("settings.json", { defaults: {}, autoSave: 300 });

export async function loadSettings(): Promise<Settings> {
  const saved = (await store.get<Partial<Settings>>("settings")) ?? {};
  return { ...DEFAULT_SETTINGS, ...saved };
}

export async function saveSettings(s: Settings) {
  await store.set("settings", s);
}

/** Which models the current settings need. */
export function requiredModels(s: Settings): string[] {
  const ids = [s.whisperModel];
  const sources: Lang[] = s.inputLanguage === "auto" ? ["en", "es"] : [s.inputLanguage];
  for (const src of sources) if (src !== s.outputLanguage) ids.push(`opus-mt-${src}-${s.outputLanguage}`);
  if (s.diarization) ids.push("speaker-wespeaker");
  return ids;
}

export const api = {
  listModels: () => invoke<ModelInfo[]>("list_models"),
  downloadModel: (id: string) => invoke<void>("download_model", { id }),
  deleteModel: (id: string) => invoke<void>("delete_model", { id }),
  modelsDir: () => invoke<string>("models_dir"),
  audioPermission: () => invoke<AudioPermission>("audio_permission"),
  requestAudioPermission: () => invoke<AudioPermission>("request_audio_permission"),
  startSession: (s: Settings) =>
    invoke<void>("start_session", {
      config: {
        whisperModel: s.whisperModel,
        inputLanguage: s.inputLanguage,
        outputLanguage: s.outputLanguage,
        diarization: s.diarization,
        maxSpeakers: s.maxSpeakers,
        speakerThreshold: s.speakerThreshold,
        pauseMs: s.pauseMs,
        liveTranslation: s.liveTranslation,
      },
    }),
  stopSession: () => invoke<void>("stop_session"),
  setOutputLanguage: (language: Lang) => invoke<void>("set_output_language", { language }),
  setLiveTranslation: (enabled: boolean) => invoke<void>("set_live_translation", { enabled }),
  reassignSegment: (segment: number, speaker: number) =>
    invoke<number>("reassign_segment", { segment, speaker }),
  mergeSpeakers: (from: number, into: number) => invoke<void>("merge_speakers", { from, into }),
  clearSpeakers: () => invoke<void>("clear_speakers"),
  setAppIcon: (dark: boolean) => invoke<void>("set_app_icon", { dark }),
  saveTextFile: (path: string, contents: string) => invoke<void>("save_text_file", { path, contents }),
};
