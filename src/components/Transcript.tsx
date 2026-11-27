import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Segment } from "../api";
import { useT } from "../i18n";
import { speakerColor, speakerName } from "../speakers";

interface Props {
  icon: string;
  segments: Segment[];
  partial: { text: string; translation: string };
  speakers: number[];
  names: Record<number, string>;
  showTranslation: boolean;
  diarization: boolean;
  onReassign: (segment: number, speaker: number) => void;
}

function fmtTime(ms: number) {
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export function Transcript({ icon, segments, partial, speakers, names, showTranslation, diarization, onReassign }: Props) {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const [menu, setMenu] = useState<number | null>(null);

  // Follow new text unless the user scrolled up to read something.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [segments, partial]);

  useEffect(() => {
    if (menu === null) return;
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, [menu]);

  const onScroll = () => {
    const el = scroller.current;
    if (el) stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 60;
  };

  if (!segments.length && !partial.text) {
    return (
      <div className="transcript empty">
        <img src={icon} alt="" className="empty-icon" />
        <h2>{t("emptyTitle")}</h2>
        <p>{t("emptyBody")}</p>
      </div>
    );
  }

  return (
    <div className="transcript" ref={scroller} onScroll={onScroll}>
      {segments.map((s, i) => {
        const prev = segments[i - 1];
        const sameSpeaker = prev && prev.speaker === s.speaker;
        const color = s.speaker != null ? speakerColor(s.speaker) : "var(--muted)";
        return (
          <article key={s.id} className={`line ${sameSpeaker ? "cont" : ""}`} style={{ ["--spk" as string]: color }}>
            <div className="line-meta">
              {diarization && s.speaker != null && !sameSpeaker && (
                <div className="spk-wrap">
                  <button
                    className="spk-chip"
                    onClick={(e) => {
                      e.stopPropagation();
                      setMenu(menu === s.id ? null : s.id);
                    }}
                  >
                    {speakerName(s.speaker, names, t)}
                  </button>
                  {menu === s.id && <SpeakerMenu current={s.speaker} speakers={speakers} names={names} onPick={(sp) => onReassign(s.id, sp)} />}
                </div>
              )}
              {diarization && s.speaker != null && sameSpeaker && (
                <div className="spk-wrap">
                  <button
                    className="spk-dot"
                    title={speakerName(s.speaker, names, t)}
                    onClick={(e) => {
                      e.stopPropagation();
                      setMenu(menu === s.id ? null : s.id);
                    }}
                  />
                  {menu === s.id && <SpeakerMenu current={s.speaker} speakers={speakers} names={names} onPick={(sp) => onReassign(s.id, sp)} />}
                </div>
              )}
              <time>{fmtTime(s.startMs)}</time>
            </div>
            <div className="line-body">
              <p className="original" lang={s.lang}>{s.text}</p>
              {showTranslation && s.translation && (
                <p className="translated" lang={s.translationTarget}>{s.translation}</p>
              )}
            </div>
          </article>
        );
      })}
      {partial.text && (
        <article className="line partial">
          <div className="line-meta" />
          <div className="line-body">
            <p className="original">
              {partial.text}
              <span className="caret" />
            </p>
            {showTranslation && partial.translation && <p className="translated">{partial.translation}</p>}
          </div>
        </article>
      )}
    </div>
  );
}

function SpeakerMenu({
  current,
  speakers,
  names,
  onPick,
}: {
  current: number;
  speakers: number[];
  names: Record<number, string>;
  onPick: (speaker: number) => void;
}) {
  const t = useT();
  return (
    <div className="menu" onClick={(e) => e.stopPropagation()}>
      <div className="menu-title">{t("assignTo")}</div>
      {speakers.map((id) => (
        <button key={id} className={id === current ? "active" : ""} onClick={() => onPick(id)}>
          <span className="dot" style={{ background: speakerColor(id) }} />
          {speakerName(id, names, t)}
        </button>
      ))}
      <button onClick={() => onPick(0)}>
        <span className="dot plus">+</span>
        {t("newSpeaker")}
      </button>
    </div>
  );
}
