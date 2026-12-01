import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ask, save } from "@tauri-apps/plugin-dialog";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { error as logError } from "@tauri-apps/plugin-log";

import { type AlignGroup, api, DEFAULT_SETTINGS, type AudioPermission, loadSettings, requiredModels, saveSettings, type Lang, type ModelInfo, type Segment, type Settings } from "./api";
import { I18nContext, makeT } from "./i18n";
import { speakerName } from "./speakers";
import { Transcript } from "./components/Transcript";
import { SpeakersPanel } from "./components/SpeakersPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import { ModelRow, type Progress } from "./components/Models";
import "./App.css";

type RunState = "idle" | "loading" | "listening";

const PRIVACY_URL = "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

export default function App() {
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [ready, setReady] = useState(false);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [modelsDir, setModelsDir] = useState("");
  const [progress, setProgress] = useState<Record<string, Progress>>({});
  const [downloading, setDownloading] = useState<string[]>([]);
  const [permission, setPermission] = useState<AudioPermission>("unknown");
  const [run, setRun] = useState<RunState>("idle");
  const [segments, setSegments] = useState<Segment[]>([]);
  const [partial, setPartial] = useState({ text: "", translation: "" });
  const [names, setNames] = useState<Record<number, string>>({});
  const [level, setLevel] = useState(0);
  const [showSettings, setShowSettings] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const t = useMemo(() => makeT(settings.uiLanguage), [settings.uiLanguage]);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  const refreshModels = useCallback(() => api.listModels().then(setModels), []);
  const checkPermission = useCallback(() => api.audioPermission().then(setPermission), []);

  // ---------------------------------------------------------------- setup
  useEffect(() => {
    loadSettings().then((s) => {
      setSettings(s);
      setReady(true);
    });
    refreshModels();
    checkPermission();
    api.modelsDir().then(setModelsDir);
    const unlisten = getCurrentWindow().onFocusChanged(({ payload }) => payload && checkPermission());
    return () => {
      unlisten.then((u) => u());
    };
  }, [refreshModels, checkPermission]);

  useEffect(() => {
    document.documentElement.lang = settings.uiLanguage;
  }, [settings.uiLanguage]);

  // -------------------------------------------------------- appearance
  const [systemDark, setSystemDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);
  const dark = settings.theme === "system" ? systemDark : settings.theme === "dark";
  const darkIcon = settings.appIcon === "auto" ? dark : settings.appIcon === "dark";
  const iconSrc = darkIcon ? "/icon-dark.png" : "/icon.png";

  useEffect(() => {
    if (!ready) return;
    const root = document.documentElement;
    if (settings.theme === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", settings.theme);
    getCurrentWindow()
      .setTheme(settings.theme === "system" ? null : settings.theme)
      .catch(() => {});
  }, [ready, settings.theme]);

  useEffect(() => {
    if (ready) api.setAppIcon(darkIcon).catch(() => {});
  }, [ready, darkIcon]);

  // --------------------------------------------------------------- events
  useEffect(() => {
    const subs = [
      listen<{ id: string; downloaded: number; total: number }>("models://progress", ({ payload }) =>
        setProgress((p) => ({ ...p, [payload.id]: payload })),
      ),
      listen<{ state: string; message?: string }>("pipeline://status", ({ payload }) => {
        if (payload.state === "loading" || payload.state === "listening" || payload.state === "idle") {
          setRun(payload.state);
        }
        if (payload.state === "idle") {
          setLevel(0);
          setPartial({ text: "", translation: "" });
        }
        if (payload.state === "warning" && payload.message?.startsWith("translation:")) {
          setToast(makeT(settingsRef.current.uiLanguage)("errTranslationModel", { model: payload.message.slice(12) }));
        }
      }),
      listen<number>("pipeline://level", ({ payload }) => setLevel(payload)),
      listen<{ text: string }>("pipeline://partial", ({ payload }) =>
        setPartial((p) => (payload.text ? { text: payload.text, translation: p.translation } : { text: "", translation: "" })),
      ),
      listen<Segment>("pipeline://segment", ({ payload }) => setSegments((s) => [...s, payload])),
      listen<{ id: number | null; text: string; target: string; groups: AlignGroup[] }>("pipeline://translation", ({ payload }) => {
        if (payload.id == null) {
          setPartial((p) => (p.text ? { ...p, translation: payload.text } : p));
        } else {
          setSegments((all) =>
            all.map((s) => (s.id === payload.id ? { ...s, translation: payload.text, translationTarget: payload.target, alignment: payload.groups } : s)),
          );
        }
      }),
    ];
    return () => {
      subs.forEach((p) => p.then((u) => u()));
    };
  }, []);

  // ------------------------------------------------------------- settings
  const updateSettings = (patch: Partial<Settings>) => {
    const next = { ...settingsRef.current, ...patch };
    setSettings(next);
    saveSettings(next);
    if (run !== "idle") {
      if (patch.outputLanguage) api.setOutputLanguage(patch.outputLanguage);
      if (patch.liveTranslation !== undefined) api.setLiveTranslation(patch.liveTranslation);
    }
  };

  // --------------------------------------------------------------- models
  const download = async (id: string) => {
    setDownloading((d) => [...d, id]);
    try {
      await api.downloadModel(id);
    } catch (e) {
      setToast(String(e));
      logError(`download ${id}: ${e}`);
    } finally {
      setDownloading((d) => d.filter((x) => x !== id));
      refreshModels();
    }
  };
  const remove = async (id: string) => {
    await api.deleteModel(id).catch((e) => setToast(String(e)));
    refreshModels();
  };

  const missing = useMemo(() => {
    const needed = requiredModels(settings);
    return models.filter((m) => needed.includes(m.id) && !m.installed);
  }, [models, settings]);

  // -------------------------------------------------------------- session
  const start = async () => {
    setToast(null);
    setRun("loading");
    try {
      await api.startSession(settingsRef.current);
    } catch (e) {
      setRun("idle");
      const msg = String(e);
      if (msg.includes("permission:audio")) {
        setPermission("denied");
        setToast(t("errPermission"));
      } else {
        setToast(msg);
      }
      logError(`start: ${msg}`);
    }
  };
  const stop = async () => {
    await api.stopSession();
    setRun("idle");
  };

  // ------------------------------------------------------------- speakers
  const speakers = useMemo(
    () => [...new Set(segments.map((s) => s.speaker).filter((x): x is number => x != null))].sort((a, b) => a - b),
    [segments],
  );
  const reassign = async (segment: number, speaker: number) => {
    const final = await api.reassignSegment(segment, speaker);
    setSegments((all) => all.map((s) => (s.id === segment ? { ...s, speaker: final } : s)));
  };
  const merge = async (from: number, into: number) => {
    await api.mergeSpeakers(from, into);
    setSegments((all) => all.map((s) => (s.speaker === from ? { ...s, speaker: into } : s)));
  };

  // ------------------------------------------------------------ transcript
  const asText = () => {
    const pad = (n: number) => String(n).padStart(2, "0");
    return segments
      .map((s) => {
        const sec = Math.floor(s.startMs / 1000);
        const time = `[${pad(Math.floor(sec / 60))}:${pad(sec % 60)}]`;
        const who = s.speaker != null && settings.diarization ? ` ${speakerName(s.speaker, names, t)}:` : "";
        const tr = s.translation ? `\n    → ${s.translation}` : "";
        return `${time}${who} ${s.text}${tr}`;
      })
      .join("\n");
  };
  const copyAll = async () => {
    await writeText(asText());
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  const exportAll = async () => {
    const stamp = new Date().toISOString().slice(0, 16).replace(/[:T]/g, "-");
    const path = await save({
      title: t("exportTitle"),
      defaultPath: `esperanto-${stamp}.txt`,
      filters: [{ name: "Text", extensions: ["txt", "md"] }],
    });
    if (path) await api.saveTextFile(path, asText()).catch((e) => setToast(String(e)));
  };
  const clearAll = async () => {
    if (!(await ask(t("clearConfirm"), { title: "Esperanto", kind: "warning" }))) return;
    setSegments([]);
    setPartial({ text: "", translation: "" });
    setNames({});
    await api.clearSpeakers();
  };

  if (!ready) return null;

  const canStart = permission !== "denied" && missing.length === 0;
  const meter = Math.min(1, Math.sqrt(level) * 3);

  return (
    <I18nContext.Provider value={t}>
      <div className={`app size-${settings.textSize}`}>
        <header className="toolbar">
          <div className="brand">
            <img src={iconSrc} alt="" />
            <div>
              <strong>Esperanto</strong>
              <small>{t("appTagline")}</small>
            </div>
          </div>

          <div className="controls">
            {run === "idle" ? (
              <button className="primary" disabled={!canStart} onClick={start}>
                <span className="rec" /> {t("start")}
              </button>
            ) : (
              <button className="primary stop" disabled={run === "loading"} onClick={stop}>
                <span className="sq" /> {run === "loading" ? t("loading") : t("stop")}
              </button>
            )}
            <div className={`status ${run}`}>
              <div className="meter">
                <div style={{ transform: `scaleY(${run === "listening" ? Math.max(0.08, meter) : 0.08})` }} />
                <div style={{ transform: `scaleY(${run === "listening" ? Math.max(0.08, meter * 0.6) : 0.08})` }} />
                <div style={{ transform: `scaleY(${run === "listening" ? Math.max(0.08, meter * 0.85) : 0.08})` }} />
              </div>
              <span>{t(run === "idle" ? "idle" : run === "loading" ? "loading" : "listening")}</span>
            </div>

            <label className="lang-select">
              <span>{t("translateTo")}</span>
              <select value={settings.outputLanguage} onChange={(e) => updateSettings({ outputLanguage: e.currentTarget.value as Lang })}>
                <option value="es">{t("langEs")}</option>
                <option value="en">{t("langEn")}</option>
              </select>
            </label>
          </div>

          <div className="actions">
            <button className="ghost" disabled={!segments.length} onClick={copyAll}>
              {copied ? t("copied") : t("copy")}
            </button>
            <button className="ghost" disabled={!segments.length} onClick={exportAll}>
              {t("export")}
            </button>
            <button className="ghost" disabled={!segments.length} onClick={clearAll}>
              {t("clear")}
            </button>
            <button className="icon" onClick={() => setShowSettings(true)} title={t("settings")} aria-label={t("settings")}>
              ⚙︎
            </button>
          </div>
        </header>

        {(permission !== "granted" || missing.length > 0) && run === "idle" && (
          <section className="setup">
            <h2>{t("setupTitle")}</h2>
            {permission !== "granted" && (
              <div className="card">
                <h3>{t("permTitle")}</h3>
                <p>{t("permBody")}</p>
                {permission === "denied" && <p className="warn">{t("permDenied")}</p>}
                <div className="row">
                  {permission === "unknown" && (
                    <button className="small" onClick={() => api.requestAudioPermission().then(setPermission)}>
                      {t("permRequest")}
                    </button>
                  )}
                  <button className="small ghost" onClick={() => openUrl(PRIVACY_URL)}>
                    {t("permOpen")}
                  </button>
                </div>
              </div>
            )}
            {missing.length > 0 && (
              <div className="card">
                <p>{t("modelsMissing")}</p>
                {missing.map((m) => (
                  <ModelRow key={m.id} model={m} progress={progress[m.id]} busy={downloading.includes(m.id)} onDownload={download} />
                ))}
              </div>
            )}
          </section>
        )}

        <main className="content">
          <Transcript
            icon={iconSrc}
            segments={segments}
            partial={partial}
            speakers={speakers}
            names={names}
            showTranslation={settings.showTranslation}
            diarization={settings.diarization}
            onReassign={reassign}
          />
          {settings.diarization && speakers.length > 0 && (
            <SpeakersPanel
              speakers={speakers}
              segments={segments}
              names={names}
              onRename={(id, name) => setNames((n) => ({ ...n, [id]: name }))}
              onMerge={merge}
            />
          )}
        </main>

        {toast && (
          <div className="toast" role="alert" onClick={() => setToast(null)}>
            <strong>{t("error")}:</strong> {toast}
            <span className="x">✕</span>
          </div>
        )}

        {showSettings && (
          <SettingsPanel
            settings={settings}
            models={models}
            progress={progress}
            downloading={downloading}
            modelsDir={modelsDir}
            running={run !== "idle"}
            onChange={updateSettings}
            onDownload={download}
            onDelete={remove}
            onClose={() => setShowSettings(false)}
          />
        )}
      </div>
    </I18nContext.Provider>
  );
}
