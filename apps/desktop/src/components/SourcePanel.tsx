import { FileText, Quote, Sparkles } from "lucide-react";

import { translate } from "../lib/i18n";
import type {
  AppSettings,
  Citation,
  DocumentChunkPreview,
} from "../types";

type Props = {
  settings: AppSettings;
  citations: Citation[];
  previews: DocumentChunkPreview[];
  previewFilename: string | null;
  selectedSourceId: string | null;
  onSelectSource: (sourceId: string) => void;
};

export function SourcePanel({
  settings,
  citations,
  previews,
  previewFilename,
  selectedSourceId,
  onSelectSource,
}: Props) {
  const t = (key: Parameters<typeof translate>[1]) =>
    translate(settings.locale, key);

  return (
    <aside className="source-panel" aria-label={t("sources")}>
      <div className="source-panel-heading">
        <div>
          <p className="eyebrow">{t("sources")}</p>
          <h2>
            {previewFilename ?? `${citations.length} ${t("sourcesCount")}`}
          </h2>
        </div>
        {previewFilename ? (
          <FileText size={17} aria-hidden="true" />
        ) : (
          <Sparkles size={17} aria-hidden="true" />
        )}
      </div>

      {previewFilename ? (
        previews.length === 0 ? (
          <div className="source-empty">
            <FileText size={19} aria-hidden="true" />
            <p>{t("noSelection")}</p>
          </div>
        ) : (
          <div className="source-list">
            {previews.map((preview) => (
              <article
                className={`source-card ${
                  selectedSourceId === preview.chunkId
                    ? "source-card-selected"
                    : ""
                }`}
                id={`source-${preview.chunkId}`}
                key={preview.chunkId}
              >
                <div className="source-card-meta">
                  <span className="source-tag">
                    <Quote size={12} aria-hidden="true" />
                    {preview.chunkId.slice(0, 10)}
                  </span>
                  {preview.pageNumber !== null && (
                    <span>
                      {t("page")} {preview.pageNumber}
                    </span>
                  )}
                </div>
                {preview.sectionTitle && (
                  <h3 className="source-section-title">
                    {preview.sectionTitle}
                  </h3>
                )}
                <p className="source-excerpt">{preview.text}</p>
              </article>
            ))}
          </div>
        )
      ) : citations.length === 0 ? (
        <div className="source-empty">
          <Quote size={19} aria-hidden="true" />
          <p>{t("noSources")}</p>
        </div>
      ) : (
        <div className="source-list">
          {citations.map((citation) => (
            <button
              type="button"
              className={`source-card source-card-button ${
                selectedSourceId === citation.sourceId
                  ? "source-card-selected"
                  : ""
              }`}
              id={`source-${citation.sourceId}`}
              key={citation.sourceId}
              onClick={() => onSelectSource(citation.sourceId)}
            >
              <span className="source-card-meta">
                <span className="source-tag">
                  <Quote size={12} aria-hidden="true" />
                  {citation.sourceId}
                </span>
                {citation.pageNumber !== null && (
                  <span>
                    {t("page")} {citation.pageNumber}
                  </span>
                )}
              </span>
              <strong className="source-filename">{citation.filename}</strong>
              {!citation.sourceAvailable && (
                <span className="inline-warning">{t("historicalSourceUnavailable")}</span>
              )}
              <span className="source-excerpt">{citation.excerpt}</span>
            </button>
          ))}
        </div>
      )}
    </aside>
  );
}
