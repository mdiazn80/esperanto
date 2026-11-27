import type { ModelInfo } from "../api";
import { useT } from "../i18n";

export interface Progress {
  downloaded: number;
  total: number;
}

interface Props {
  model: ModelInfo;
  progress?: Progress;
  busy: boolean;
  onDownload: (id: string) => void;
  onDelete?: (id: string) => void;
}

export function ModelRow({ model, progress, busy, onDownload, onDelete }: Props) {
  const t = useT();
  const pct = progress && progress.total ? Math.round((progress.downloaded / progress.total) * 100) : 0;
  return (
    <div className="model-row">
      <div className="model-name">
        <span>{model.name}</span>
        <small>{model.sizeMb} MB</small>
      </div>
      {busy ? (
        <div className="progress" title={`${pct}%`}>
          <div style={{ width: `${pct}%` }} />
          <span>{pct}%</span>
        </div>
      ) : model.installed ? (
        <div className="model-actions">
          <span className="ok">✓ {t("installed")}</span>
          {onDelete && (
            <button className="link danger" onClick={() => onDelete(model.id)}>
              {t("delete")}
            </button>
          )}
        </div>
      ) : (
        <button className="small" onClick={() => onDownload(model.id)}>
          {t("download")}
        </button>
      )}
    </div>
  );
}
