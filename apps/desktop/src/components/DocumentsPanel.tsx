import { useRef } from "react";
import {
  ExternalLink,
  FilePlus2,
  FileText,
  RotateCcw,
  Search,
  Trash2,
} from "lucide-react";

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
  search: string;
  sortBy: string;
  fileType: string;
  onChooseFiles: () => void;
  onPreviewFile: () => void;
  onSearchChange: (value: string) => void;
  onSortChange: (value: string) => void;
  onFileTypeChange: (value: string) => void;
  onSelectDocument: (document: IndexedDocument) => void;
  onDeleteDocument: (document: IndexedDocument) => void;
  onReindexDocument: (document: IndexedDocument) => void;
  onOpenOriginal: (document: IndexedDocument) => void;
};

export function DocumentsPanel({
  settings,
  documents,
  selectedDocumentId,
  progress,
  previewMode,
  search,
  sortBy,
  fileType,
  onChooseFiles,
  onPreviewFile,
  onSearchChange,
  onSortChange,
  onFileTypeChange,
  onSelectDocument,
  onDeleteDocument,
  onReindexDocument,
  onOpenOriginal,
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

      <div className="document-filters">
        <label className="search-field">
          <Search size={15} aria-hidden="true" />
          <span className="sr-only">{t("searchDocuments")}</span>
          <input
            value={search}
            onChange={(event) => onSearchChange(event.target.value)}
            placeholder={t("searchDocuments")}
            maxLength={256}
          />
        </label>
        <label>
          <span className="sr-only">{t("sortDocuments")}</span>
          <select
            value={sortBy}
            onChange={(event) => onSortChange(event.target.value)}
            aria-label={t("sortDocuments")}
          >
            <option value="filename">{t("sortName")}</option>
            <option value="size">{t("sortSize")}</option>
            <option value="type">{t("sortType")}</option>
            <option value="imported">{t("sortImported")}</option>
          </select>
        </label>
        <label>
          <span className="sr-only">{t("filterFormat")}</span>
          <select
            value={fileType}
            onChange={(event) => onFileTypeChange(event.target.value)}
            aria-label={t("filterFormat")}
          >
            <option value="">{t("allFormats")}</option>
            <option value="pdf">PDF</option>
            <option value="docx">DOCX</option>
            <option value="txt">TXT</option>
            <option value="markdown">Markdown</option>
          </select>
        </label>
      </div>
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
                    {document.fileType} · {formatBytes(document.fileSize)} ·{" "}
                    {document.chunkCount} {t("chunks")}
                  </span>
                  {!document.sourceAvailable && (
                    <span className="inline-warning">{t("sourceUnavailable")}</span>
                  )}
                </span>
              </button>
              <button
                type="button"
                className="icon-button"
                onClick={() => onOpenOriginal(document)}
                disabled={!document.sourceAvailable}
                aria-label={`${t("openOriginal")} ${document.filename}`}
                title={t("openOriginal")}
              >
                <ExternalLink size={15} />
              </button>
              <button
                type="button"
                className="icon-button"
                onClick={() => onReindexDocument(document)}
                disabled={!document.sourceAvailable}
                aria-label={`${t("reindexDocument")} ${document.filename}`}
                title={t("reindexDocument")}
              >
                <RotateCcw size={15} />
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

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KiB", "MiB", "GiB"];
  let value = bytes / 1024;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  return `${value.toFixed(1)} ${units[unitIndex]}`;
}
