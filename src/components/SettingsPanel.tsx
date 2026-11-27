import type { ModelInfo, Settings } from "../api";
import { useT } from "../i18n";
import { ModelRow, type Progress } from "./Models";

interface Props {
  settings: Settings;
  models: ModelInfo[];
  progress: Record<string, Progress>;
  downloading: string[];
  modelsDir: string;
  running: boolean;
  onChange: (patch: Partial<Settings>) => void;
  onDownload: (id: string) => void;
  onDelete: (id: string) => void;
  onClose: () => void;
}

export function SettingsPanel(p: Props) {
  const t = useT();
  const { settings: s, onChange } = p;
  const row = (m: ModelInfo) => (
    <ModelRow
      key={m.id}
      model={m}
      progress={p.progress[m.id]}
      busy={p.downloading.includes(m.id)}
      onDownload={p.onDownload}
      onDelete={p.running ? undefined : p.onDelete}
    />
  );
  const byKind = (k: ModelInfo["kind"]) => p.models.filter((m) => m.kind === k);

  return (
    <div className="drawer-backdrop" onClick={p.onClose}>
      <aside className="drawer" onClick={(e) => e.stopPropagation()}>
        <header>
          <h2>{t("settings")}</h2>
          <button className="icon" onClick={p.onClose} aria-label={t("close")}>
            ✕
          </button>
        </header>

        <section>
          <h3>{t("general")}</h3>
          <label className="field">
            <span>{t("interfaceLanguage")}</span>
            <select value={s.uiLanguage} onChange={(e) => onChange({ uiLanguage: e.currentTarget.value as Settings["uiLanguage"] })}>
              <option value="en">English</option>
              <option value="es">Español</option>
            </select>
          </label>
          <label className="field">
            <span>{t("appearance")}</span>
            <div className="segmented">
              {(["system", "light", "dark"] as const).map((v) => (
                <button key={v} className={s.theme === v ? "on" : ""} onClick={() => onChange({ theme: v })}>
                  {t(v === "system" ? "themeSystem" : v === "light" ? "themeLight" : "themeDark")}
                </button>
              ))}
            </div>
          </label>
          <div className="field">
            <span>{t("appIcon")}</span>
            <div className="icon-picker">
              {(["auto", "light", "dark"] as const).map((v) => (
                <button key={v} className={s.appIcon === v ? "on" : ""} onClick={() => onChange({ appIcon: v })}>
                  {v === "auto" ? (
                    <span className="icon-auto">
                      <img src="/icon.png" alt="" />
                      <img src="/icon-dark.png" alt="" />
                    </span>
                  ) : (
                    <img src={v === "dark" ? "/icon-dark.png" : "/icon.png"} alt="" />
                  )}
                  <small>{t(v === "auto" ? "iconAuto" : v === "light" ? "themeLight" : "themeDark")}</small>
                </button>
              ))}
            </div>
            <p className="hint">{t("iconHint")}</p>
          </div>
          <label className="field">
            <span>{t("textSize")}</span>
            <div className="segmented">
              {(["s", "m", "l"] as const).map((z) => (
                <button key={z} className={s.textSize === z ? "on" : ""} onClick={() => onChange({ textSize: z })}>
                  {t(z === "s" ? "sizeS" : z === "m" ? "sizeM" : "sizeL")}
                </button>
              ))}
            </div>
          </label>
          <label className="check">
            <input type="checkbox" checked={s.showTranslation} onChange={(e) => onChange({ showTranslation: e.currentTarget.checked })} />
            {t("showTranslation")}
          </label>
        </section>

        <section>
          <h3>{t("transcription")}</h3>
          <label className="field">
            <span>{t("inputLanguage")}</span>
            <select
              value={s.inputLanguage}
              disabled={p.running}
              onChange={(e) => onChange({ inputLanguage: e.currentTarget.value as Settings["inputLanguage"] })}
            >
              <option value="en">{t("langEn")}</option>
              <option value="es">{t("langEs")}</option>
              <option value="auto">{t("langAuto")}</option>
            </select>
          </label>
          <label className="field">
            <span>{t("whisperModel")}</span>
            <select value={s.whisperModel} disabled={p.running} onChange={(e) => onChange({ whisperModel: e.currentTarget.value })}>
              {byKind("transcription").map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name} {m.installed ? "✓" : ""}
                </option>
              ))}
            </select>
          </label>
          <p className="hint">{t("whisperHint")}</p>
          <label className="field">
            <span>
              {t("pause")} <b>{s.pauseMs} ms</b>
            </span>
            <input
              type="range"
              min={300}
              max={1500}
              step={50}
              value={s.pauseMs}
              disabled={p.running}
              onChange={(e) => onChange({ pauseMs: Number(e.currentTarget.value) })}
            />
          </label>
          {byKind("transcription").map(row)}
        </section>

        <section>
          <h3>{t("translation")}</h3>
          <label className="field">
            <span>{t("outputLanguage")}</span>
            <select value={s.outputLanguage} onChange={(e) => onChange({ outputLanguage: e.currentTarget.value as Settings["outputLanguage"] })}>
              <option value="es">{t("langEs")}</option>
              <option value="en">{t("langEn")}</option>
            </select>
          </label>
          <label className="check">
            <input type="checkbox" checked={s.liveTranslation} onChange={(e) => onChange({ liveTranslation: e.currentTarget.checked })} />
            {t("liveTranslation")}
          </label>
          <p className="hint">{t("translationHint")}</p>
          {byKind("translation").map(row)}
        </section>

        <section>
          <h3>{t("diarization")}</h3>
          <label className="check">
            <input
              type="checkbox"
              checked={s.diarization}
              disabled={p.running}
              onChange={(e) => onChange({ diarization: e.currentTarget.checked })}
            />
            {t("diarizationEnable")}
          </label>
          <p className="hint">{t("diarizationHint")}</p>
          <label className="field">
            <span>
              {t("maxSpeakers")} <b>{s.maxSpeakers}</b>
            </span>
            <input
              type="range"
              min={2}
              max={10}
              value={s.maxSpeakers}
              disabled={p.running || !s.diarization}
              onChange={(e) => onChange({ maxSpeakers: Number(e.currentTarget.value) })}
            />
          </label>
          <label className="field">
            <span>
              {t("similarity")} <b>{s.speakerThreshold.toFixed(2)}</b>
            </span>
            <input
              type="range"
              min={0.2}
              max={0.8}
              step={0.05}
              value={s.speakerThreshold}
              disabled={p.running || !s.diarization}
              onChange={(e) => onChange({ speakerThreshold: Number(e.currentTarget.value) })}
            />
          </label>
          <p className="hint">{t("similarityHint")}</p>
          {byKind("diarization").map(row)}
        </section>

        <section>
          <h3>{t("modelsFolder")}</h3>
          <code className="path">{p.modelsDir}</code>
          <p className="hint">{t("privacy")}</p>
        </section>
      </aside>
    </div>
  );
}
