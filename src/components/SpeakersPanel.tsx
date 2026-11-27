import type { Segment } from "../api";
import { useT } from "../i18n";
import { speakerColor, speakerName } from "../speakers";

interface Props {
  speakers: number[];
  segments: Segment[];
  names: Record<number, string>;
  onRename: (id: number, name: string) => void;
  onMerge: (from: number, into: number) => void;
}

export function SpeakersPanel({ speakers, segments, names, onRename, onMerge }: Props) {
  const t = useT();
  return (
    <aside className="speakers">
      <h3>{t("speakers")}</h3>
      <p className="hint">{t("speakersHint")}</p>
      <ul>
        {speakers.map((id) => {
          const count = segments.filter((s) => s.speaker === id).length;
          return (
            <li key={id} style={{ ["--spk" as string]: speakerColor(id) }}>
              <span className="dot" style={{ background: speakerColor(id) }} />
              <input
                value={names[id] ?? ""}
                placeholder={t("speakerDefault", { n: id })}
                onChange={(e) => onRename(id, e.currentTarget.value)}
                spellCheck={false}
              />
              <span className="count">{count}</span>
              {speakers.length > 1 && (
                <select
                  className="merge"
                  value=""
                  title={t("mergeInto")}
                  onChange={(e) => e.currentTarget.value && onMerge(id, Number(e.currentTarget.value))}
                >
                  <option value="">⇢</option>
                  <option value="" disabled>
                    {t("mergeInto")}
                  </option>
                  {speakers
                    .filter((o) => o !== id)
                    .map((o) => (
                      <option key={o} value={o}>
                        {speakerName(o, names, t)}
                      </option>
                    ))}
                </select>
              )}
            </li>
          );
        })}
      </ul>
    </aside>
  );
}
