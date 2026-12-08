import { useRef } from "react";
import { FilePlus2, FileText, Trash2 } from "lucide-react";

import { translate } from "../lib/i18n";
import type {
  AppSettings,
  IndexProgress,
  IndexedDocument,
} from "../types";

type Props = {
  settings: AppSettings;
  documents: IndexedDocument[];
  selectedDocumentId: string | null;
  progress: IndexProgress | null;
  previewMode: boolean;
  onChooseFiles: () => void;
  onPreviewFile: () => void;
  onSelectDocument: (document: IndexedDocument) => void;
  onDeleteDocument: (document: IndexedDocument) => void;
};

export function DocumentsPanel({
  settings,
  documents,
  selectedDocumentId,
  progress,
  previewMode,
  onChooseFiles,
  onPreviewFile,
  onSelectDocument,
  onDeleteDocument,
}: Props) {
  const fileInput = useRef<HTMLInputElement>(null);
  const t = (key: Parameters<typeof translate>[1]) =>
    translate(settings.locale, key);

  const chooseFiles = () => {
    if (previewMode) fileInput.current?.click();
    else onChooseFiles();
  };

  return (
    <section className="page-section" aria-labelledby="documents-heading">
      <div className="page-heading-row">
        <div>
          <p className="eyebrow">{t("documents")}</p>
          <h1 id="documents-heading">{t("documentsTitle")}</h1>
        </div>
        <button type="button" className="primary-button" onClick={chooseFiles}>
          <FilePlus2 size={17} aria-hidden="true" />
          {t("upload")}
        </button>
      </div>

      <button
        type="button"
        className="drop-zone"
        onClick={chooseFiles}
        onDragOver={(event) => event.preventDefault()}
        onDrop={(event) => {
          event.preventDefault();
          if (previewMode && event.dataTransfer.files.length > 0) onPreviewFile();
        }}
        aria-label={t("dropFiles")}
      >
        <span className="drop-icon">
          <FilePlus2 size={22} aria-hidden="true" />
        </span>
        <span className="drop-title">{t("dropFiles")}</span>
        <span className="drop-subtitle">{t("supportedFiles")}</span>
      </button>
      {previewMode && (
        <input
          ref={fileInput}
          className="sr-only"
          type="file"
          multiple
          accept=".pdf,.docx,.txt,.md,.markdown"
          onChange={onPreviewFile}
          aria-label={t("upload")}
        />
      )}

      {progress && (
        <div className="progress-card" role="status" aria-live="polite">
          <div className="progress-spinner" aria-hidden="true" />
          <div className="progress-copy">
            <strong>{t("indexingProgress")}</strong>
            <span>
              {progress.completed}/{progress.total} · {progress.filename} ·{" "}
              {t(progress.status)}
            </span>
            {progress.error && (
              <span className="inline-error">{progress.error}</span>
            )}
          </div>
          <progress
            max={progress.total}
            value={progress.completed}
            aria-label={t("indexingProgress")}
          />
        </div>
      )}

      <div className="list-heading">
        <h2>{t("indexedDocuments")}</h2>
        <span className="count-pill">{documents.length}</span>
      </div>
      {documents.length === 0 ? (
        <div className="empty-card">
          <FileText size={22} aria-hidden="true" />
          <p>{t("noDocuments")}</p>
        </div>
      ) : (
        <ul className="document-list">
          {documents.map((document) => (
            <li
              className={`document-row ${
                selectedDocumentId === document.documentId
                  ? "document-row-selected"
                  : ""
              }`}
              key={document.documentId}
            >
              <button
                type="button"
                className="document-open"
                onClick={() => onSelectDocument(document)}
              >
                <span className="document-file-icon">
                  <FileText size={18} aria-hidden="true" />
                </span>
                <span className="document-main">
                  <strong>{document.filename}</strong>
                  <span>
                    {document.fileType} · {document.chunkCount} {t("chunks")}
                  </span>
                </span>
              </button>
              <button
                type="button"
                className="icon-button danger-button"
                onClick={() => onDeleteDocument(document)}
                aria-label={`${t("delete")} ${document.filename}`}
                title={t("delete")}
              >
                <Trash2 size={16} aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
