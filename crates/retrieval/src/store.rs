use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{EmbeddingProvider, InputKind, RetrievalError};

const MODEL_KEY: &str = "embedding_model";
const DIMENSIONS_KEY: &str = "embedding_dimensions";
pub const DEFAULT_WORKSPACE_ID: &str = "default";
const DATABASE_SCHEMA_VERSION: i64 = 3;

pub struct Store {
    connection: Connection,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexOutcome {
    Indexed { chunks: usize },
    AlreadyIndexed { chunks: usize },
    Reindexed { chunks: usize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexingOptions {
    pub batch_size: usize,
    pub reindex: bool,
}

impl Default for IndexingOptions {
    fn default() -> Self {
        Self {
            batch_size: 16,
            reindex: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexedDocument {
    pub document_id: String,
    pub filename: String,
    pub file_type: String,
    pub file_hash: String,
    pub chunk_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceDocument {
    pub document_id: String,
    pub filename: String,
    pub file_type: String,
    pub file_hash: String,
    pub chunk_count: usize,
    pub source_path: Option<String>,
    pub file_size: u64,
    pub imported_at: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentListOptions<'a> {
    pub query: Option<&'a str>,
    pub file_type: Option<&'a str>,
    pub sort_by: &'a str,
    pub descending: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationSummary {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredMessage {
    pub id: String,
    pub conversation_id: String,
    pub position: usize,
    pub role: String,
    pub content: String,
    pub status: String,
    pub citations_json: String,
    pub insufficient_evidence: bool,
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationHistory {
    pub question: String,
    pub answer: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentChunkPreview {
    pub chunk_id: String,
    pub page_number: Option<u32>,
    pub section_title: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchFilter {
    pub filename: Option<String>,
    pub document_id: Option<String>,
    pub page_number: Option<u32>,
    pub workspace_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchOptions {
    pub top_k: usize,
    pub rrf_constant: usize,
    pub filter: SearchFilter,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            top_k: 5,
            rrf_constant: 60,
            filter: SearchFilter::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchResult {
    pub document_id: String,
    pub chunk_id: String,
    pub filename: String,
    pub page_number: Option<u32>,
    pub section_title: Option<String>,
    pub start_offset: usize,
    pub end_offset: usize,
    pub text: String,
    pub score: f64,
    pub semantic_rank: Option<usize>,
    pub lexical_rank: Option<usize>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RetrievalError> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let _: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        migrate_database(&mut connection)?;
        Ok(Self { connection })
    }

    pub fn index_document(
        &mut self,
        document: &rust_rag_ingestion::Document,
        provider: &mut dyn EmbeddingProvider,
        options: IndexingOptions,
    ) -> Result<IndexOutcome, RetrievalError> {
        self.index_document_in_workspace(document, provider, options, DEFAULT_WORKSPACE_ID, None, 0)
    }

    pub fn index_document_in_workspace(
        &mut self,
        document: &rust_rag_ingestion::Document,
        provider: &mut dyn EmbeddingProvider,
        options: IndexingOptions,
        workspace_id: &str,
        source_path: Option<&str>,
        file_size: u64,
    ) -> Result<IndexOutcome, RetrievalError> {
        if options.batch_size == 0 {
            return Err(RetrievalError::InvalidInput(
                "indexing batch size must be greater than zero",
            ));
        }
        let dimensions = provider.dimensions();
        if dimensions == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding dimension must be greater than zero",
            ));
        }
        self.ensure_compatible(provider.model_id(), dimensions)?;

        let previous_count = self
            .connection
            .query_row(
                "SELECT COUNT(*) FROM chunks WHERE document_id = ?1",
                [document.metadata.id.as_str()],
                |row| row.get::<_, usize>(0),
            )
            .optional()?
            .unwrap_or(0);
        let previous_associations = if previous_count > 0 && options.reindex {
            let mut statement = self.connection.prepare(
                "SELECT workspace_id, source_path, file_size FROM workspace_documents
                 WHERE document_id = ?1",
            )?;
            let rows = statement.query_map([document.metadata.id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        if previous_count > 0 && !options.reindex {
            let transaction = self.connection.transaction()?;
            associate_document(
                &transaction,
                workspace_id,
                document.metadata.id.as_str(),
                source_path,
                file_size,
            )?;
            transaction.commit()?;
            return Ok(IndexOutcome::AlreadyIndexed {
                chunks: previous_count,
            });
        }
        if document.chunks.is_empty() {
            return Err(RetrievalError::InvalidInput(
                "cannot index a document without chunks",
            ));
        }

        let transaction = self.connection.transaction()?;
        write_embedding_signature(&transaction, provider.model_id(), dimensions)?;
        if previous_count > 0 {
            delete_document_in_transaction(&transaction, document.metadata.id.as_str())?;
        }
        transaction.execute(
            "INSERT INTO documents(document_id, filename, file_type, file_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                document.metadata.id.as_str(),
                document.metadata.filename,
                document.metadata.file_type.to_string(),
                document.metadata.file_hash.as_str(),
            ],
        )?;
        for (workspace, path, size) in previous_associations {
            transaction.execute(
                "INSERT INTO workspace_documents(
                     workspace_id, document_id, source_path, file_size
                 ) VALUES (?1, ?2, ?3, ?4)",
                params![workspace, document.metadata.id.as_str(), path, size],
            )?;
        }
        associate_document(
            &transaction,
            workspace_id,
            document.metadata.id.as_str(),
            source_path,
            file_size,
        )?;

        {
            let mut chunk_statement = transaction.prepare(
                "INSERT INTO chunks(
                     chunk_id, document_id, page_number, section_title, start_offset,
                     end_offset, content, embedding
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            let mut search_statement = transaction
                .prepare("INSERT INTO chunk_search(chunk_id, content) VALUES (?1, ?2)")?;

            for batch in document.chunks.chunks(options.batch_size) {
                let texts: Vec<&str> = batch.iter().map(|chunk| chunk.text.as_str()).collect();
                let embeddings = provider.embed(&texts, InputKind::Passage)?;
                if embeddings.len() != batch.len() {
                    return Err(RetrievalError::InvalidEmbeddingCount {
                        expected: batch.len(),
                        actual: embeddings.len(),
                    });
                }

                for (chunk, embedding) in batch.iter().zip(embeddings) {
                    let normalized = normalize_embedding(embedding, dimensions)?;
                    let page = chunk.source.page_number.map(i64::from);
                    let start = i64::try_from(chunk.source.start_offset).map_err(|_| {
                        RetrievalError::InvalidInput("chunk offset exceeds SQLite range")
                    })?;
                    let end = i64::try_from(chunk.source.end_offset).map_err(|_| {
                        RetrievalError::InvalidInput("chunk offset exceeds SQLite range")
                    })?;
                    let encoded = encode_embedding(&normalized);
                    chunk_statement.execute(params![
                        chunk.id.as_str(),
                        document.metadata.id.as_str(),
                        page,
                        chunk.source.section_title.as_deref(),
                        start,
                        end,
                        chunk.text,
                        encoded,
                    ])?;
                    search_statement.execute(params![chunk.id.as_str(), chunk.text])?;
                }
            }
        }
        transaction.commit()?;

        Ok(if previous_count > 0 {
            IndexOutcome::Reindexed {
                chunks: document.chunks.len(),
            }
        } else {
            IndexOutcome::Indexed {
                chunks: document.chunks.len(),
            }
        })
    }

    pub fn search(
        &self,
        query: &str,
        provider: &mut dyn EmbeddingProvider,
        options: &SearchOptions,
    ) -> Result<Vec<SearchResult>, RetrievalError> {
        if query.trim().is_empty() {
            return Err(RetrievalError::InvalidInput(
                "search query must not be empty",
            ));
        }
        if options.top_k == 0 || options.rrf_constant == 0 {
            return Err(RetrievalError::InvalidInput(
                "top-k and reciprocal-rank-fusion constant must be greater than zero",
            ));
        }
        if provider.dimensions() == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding dimension must be greater than zero",
            ));
        }
        let configured_model: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [MODEL_KEY],
                |row| row.get(0),
            )
            .optional()?;
        if configured_model.is_none() {
            return Err(RetrievalError::NoEmbeddingModelConfigured);
        }
        self.ensure_compatible(provider.model_id(), provider.dimensions())?;
        let mut query_embedding = provider.embed(&[query], InputKind::Query)?;
        if query_embedding.len() != 1 {
            return Err(RetrievalError::InvalidEmbeddingCount {
                expected: 1,
                actual: query_embedding.len(),
            });
        }
        let query_embedding = normalize_embedding(
            query_embedding.pop().ok_or(RetrievalError::InvalidInput(
                "embedding provider returned no query vector",
            ))?,
            provider.dimensions(),
        )?;

        let candidate_limit = options.top_k.saturating_mul(4).max(options.top_k);
        let semantic =
            self.semantic_candidates(&query_embedding, candidate_limit, &options.filter)?;
        let lexical = self.lexical_candidates(query, candidate_limit, &options.filter)?;
        // One query loads every semantic candidate instead of one query per
        // candidate; the result map is keyed by chunk ID so ranking is unchanged.
        let mut loaded =
            self.load_search_results(semantic.iter().map(|(chunk_id, _)| chunk_id.as_str()))?;
        let mut results = HashMap::with_capacity(semantic.len() + lexical.len());

        for (rank, (chunk_id, _similarity)) in semantic.into_iter().enumerate() {
            let mut result = loaded
                .remove(&chunk_id)
                .ok_or(RetrievalError::InvalidInput(
                    "index entry disappeared while constructing search results",
                ))?;
            result.semantic_rank = Some(rank + 1);
            results.insert(chunk_id, result);
        }
        for (rank, result) in lexical.into_iter().enumerate() {
            let entry = results.entry(result.chunk_id.clone()).or_insert(result);
            entry.lexical_rank = Some(rank + 1);
        }

        for result in results.values_mut() {
            result.score = reciprocal_rank_score(
                result.semantic_rank,
                result.lexical_rank,
                options.rrf_constant,
            );
        }
        let mut results: Vec<_> = results.into_values().collect();
        results.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.document_id.cmp(&right.document_id))
                .then_with(|| left.chunk_id.cmp(&right.chunk_id))
        });
        results.truncate(options.top_k);
        Ok(results)
    }

    pub fn list_documents(&self) -> Result<Vec<IndexedDocument>, RetrievalError> {
        let mut statement = self.connection.prepare(
            "SELECT d.document_id, d.filename, d.file_type, d.file_hash, COUNT(c.chunk_id)
             FROM documents AS d
             LEFT JOIN chunks AS c ON c.document_id = d.document_id
             GROUP BY d.document_id, d.filename, d.file_type, d.file_hash
             ORDER BY d.filename, d.document_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(IndexedDocument {
                document_id: row.get(0)?,
                filename: row.get(1)?,
                file_type: row.get(2)?,
                file_hash: row.get(3)?,
                chunk_count: row.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn list_workspaces(&self) -> Result<Vec<Workspace>, RetrievalError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, created_at FROM workspaces ORDER BY name COLLATE NOCASE")?;
        let rows = statement.query_map([], |row| {
            Ok(Workspace {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn create_workspace(&mut self, id: &str, name: &str) -> Result<Workspace, RetrievalError> {
        validate_workspace_name(name)?;
        self.connection.execute(
            "INSERT INTO workspaces(id, name) VALUES (?1, ?2)",
            params![id, name.trim()],
        )?;
        self.workspace(id)
    }

    pub fn rename_workspace(&mut self, id: &str, name: &str) -> Result<(), RetrievalError> {
        validate_workspace_name(name)?;
        let updated = self.connection.execute(
            "UPDATE workspaces SET name = ?1 WHERE id = ?2",
            params![name.trim(), id],
        )?;
        if updated == 0 {
            return Err(RetrievalError::InvalidInput("workspace does not exist"));
        }
        Ok(())
    }

    pub fn delete_workspace(&mut self, id: &str) -> Result<bool, RetrievalError> {
        if id == DEFAULT_WORKSPACE_ID {
            return Err(RetrievalError::InvalidInput(
                "the default workspace cannot be deleted",
            ));
        }
        let transaction = self.connection.transaction()?;
        let exists: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?;
        if exists {
            transaction.execute(
                "INSERT OR IGNORE INTO workspace_documents(
                     workspace_id, document_id, source_path, file_size, imported_at
                 )
                 SELECT ?1, document_id, source_path, file_size, imported_at
                 FROM workspace_documents WHERE workspace_id = ?2",
                params![DEFAULT_WORKSPACE_ID, id],
            )?;
            transaction.execute(
                "UPDATE conversations SET workspace_id = ?1 WHERE workspace_id = ?2",
                params![DEFAULT_WORKSPACE_ID, id],
            )?;
            transaction.execute("DELETE FROM workspaces WHERE id = ?1", [id])?;
        }
        transaction.commit()?;
        Ok(exists)
    }

    pub fn discard_workspace_after_failed_restore(
        &mut self,
        id: &str,
    ) -> Result<(), RetrievalError> {
        if id == DEFAULT_WORKSPACE_ID {
            return Err(RetrievalError::InvalidInput(
                "the default workspace cannot be discarded",
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute("DELETE FROM workspaces WHERE id = ?1", [id])?;
        delete_orphaned_documents(&transaction)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn list_documents_in_workspace(
        &self,
        workspace_id: &str,
        options: DocumentListOptions<'_>,
    ) -> Result<Vec<WorkspaceDocument>, RetrievalError> {
        if !(1..=500).contains(&options.limit) || options.offset > i64::MAX as usize {
            return Err(RetrievalError::InvalidInput(
                "document page limit or offset is outside the supported range",
            ));
        }
        let order_column = match options.sort_by {
            "size" => "wd.file_size",
            "imported" => "wd.imported_at",
            "type" => "d.file_type",
            _ => "d.filename COLLATE NOCASE",
        };
        let order_direction = if options.descending { "DESC" } else { "ASC" };
        let sql = format!(
            "SELECT d.document_id, d.filename, d.file_type, d.file_hash,
                    COUNT(c.chunk_id), wd.source_path, wd.file_size, wd.imported_at
             FROM workspace_documents AS wd
             JOIN documents AS d ON d.document_id = wd.document_id
             LEFT JOIN chunks AS c ON c.document_id = d.document_id
             WHERE wd.workspace_id = ?1
               AND (?2 IS NULL OR instr(lower(d.filename), lower(?2)) > 0)
               AND (?3 IS NULL OR lower(d.file_type) = lower(?3))
             GROUP BY d.document_id, d.filename, d.file_type, d.file_hash,
                      wd.source_path, wd.file_size, wd.imported_at
             ORDER BY {order_column} {order_direction}, d.document_id
             LIMIT ?4 OFFSET ?5"
        );
        let mut statement = self.connection.prepare(&sql)?;
        let rows = statement.query_map(
            params![
                workspace_id,
                options.query,
                options.file_type,
                options.limit as i64,
                options.offset as i64
            ],
            |row| {
                Ok(WorkspaceDocument {
                    document_id: row.get(0)?,
                    filename: row.get(1)?,
                    file_type: row.get(2)?,
                    file_hash: row.get(3)?,
                    chunk_count: row.get(4)?,
                    source_path: row.get(5)?,
                    file_size: row.get(6)?,
                    imported_at: row.get(7)?,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn workspace_document(
        &self,
        workspace_id: &str,
        document_id: &str,
    ) -> Result<WorkspaceDocument, RetrievalError> {
        self.connection
            .query_row(
                "SELECT d.document_id, d.filename, d.file_type, d.file_hash,
                        (SELECT COUNT(*) FROM chunks c WHERE c.document_id = d.document_id),
                        wd.source_path, wd.file_size, wd.imported_at
                 FROM workspace_documents wd
                 JOIN documents d ON d.document_id = wd.document_id
                 WHERE wd.workspace_id = ?1 AND d.document_id = ?2",
                params![workspace_id, document_id],
                |row| {
                    Ok(WorkspaceDocument {
                        document_id: row.get(0)?,
                        filename: row.get(1)?,
                        file_type: row.get(2)?,
                        file_hash: row.get(3)?,
                        chunk_count: row.get(4)?,
                        source_path: row.get(5)?,
                        file_size: row.get(6)?,
                        imported_at: row.get(7)?,
                    })
                },
            )
            .optional()?
            .ok_or(RetrievalError::InvalidInput(
                "document does not exist in this workspace",
            ))
    }

    pub fn workspace_has_document(
        &self,
        workspace_id: &str,
        document_id: &str,
    ) -> Result<bool, RetrievalError> {
        self.connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workspace_documents
                 WHERE workspace_id = ?1 AND document_id = ?2)",
                params![workspace_id, document_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub fn remove_document_from_workspace(
        &mut self,
        workspace_id: &str,
        document_id: &str,
    ) -> Result<bool, RetrievalError> {
        let transaction = self.connection.transaction()?;
        let removed = transaction.execute(
            "DELETE FROM workspace_documents
             WHERE workspace_id = ?1 AND document_id = ?2",
            params![workspace_id, document_id],
        )?;
        if removed > 0 {
            delete_orphaned_documents(&transaction)?;
        }
        transaction.commit()?;
        Ok(removed > 0)
    }

    pub fn create_conversation(
        &mut self,
        id: &str,
        workspace_id: &str,
        title: &str,
    ) -> Result<ConversationSummary, RetrievalError> {
        validate_conversation_title(title)?;
        self.connection.execute(
            "INSERT INTO conversations(id, workspace_id, title) VALUES (?1, ?2, ?3)",
            params![id, workspace_id, title.trim()],
        )?;
        self.conversation(workspace_id, id)
    }

    pub fn restore_conversation(
        &mut self,
        id: &str,
        workspace_id: &str,
        title: &str,
        created_at: &str,
        updated_at: &str,
        messages: &[StoredMessage],
    ) -> Result<(), RetrievalError> {
        validate_conversation_title(title)?;
        if messages.len() > 10_000
            || created_at.is_empty()
            || created_at.len() > 64
            || updated_at.is_empty()
            || updated_at.len() > 64
        {
            return Err(RetrievalError::InvalidInput(
                "conversation backup metadata is invalid",
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO conversations(id, workspace_id, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, workspace_id, title.trim(), created_at, updated_at],
        )?;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO messages(
                     message_id, conversation_id, position, role, content, status,
                     citations_json, insufficient_evidence, error, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for message in messages {
                if message.position > i64::MAX as usize
                    || !matches!(message.role.as_str(), "user" | "assistant")
                    || !matches!(
                        message.status.as_str(),
                        "complete" | "cancelled" | "error" | "interrupted" | "streaming"
                    )
                    || message.content.chars().count() > 1_000_000
                    || message.citations_json.len() > 1_000_000
                    || message
                        .error
                        .as_ref()
                        .is_some_and(|error| error.len() > 16_000)
                    || message.created_at.is_empty()
                    || message.created_at.len() > 64
                {
                    return Err(RetrievalError::InvalidInput(
                        "conversation backup contains an invalid message",
                    ));
                }
                statement.execute(params![
                    message.id,
                    id,
                    message.position as i64,
                    message.role,
                    message.content,
                    if message.status == "streaming" {
                        "interrupted"
                    } else {
                        message.status.as_str()
                    },
                    message.citations_json,
                    message.insufficient_evidence,
                    message.error,
                    message.created_at,
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn list_conversations(
        &self,
        workspace_id: &str,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ConversationSummary>, RetrievalError> {
        if !(1..=100).contains(&limit) || offset > i64::MAX as usize {
            return Err(RetrievalError::InvalidInput(
                "conversation page limit or offset is outside the supported range",
            ));
        }
        let mut statement = self.connection.prepare(
            "SELECT c.id, c.workspace_id, c.title, c.created_at, c.updated_at,
                    COUNT(m.message_id)
             FROM conversations AS c
             LEFT JOIN messages AS m ON m.conversation_id = c.id
             WHERE c.workspace_id = ?1
               AND (?2 IS NULL OR instr(lower(c.title), lower(?2)) > 0
                    OR EXISTS (
                        SELECT 1 FROM messages AS searched
                        WHERE searched.conversation_id = c.id
                          AND instr(lower(searched.content), lower(?2)) > 0
                    ))
             GROUP BY c.id
             ORDER BY c.updated_at DESC, c.id
             LIMIT ?3 OFFSET ?4",
        )?;
        let rows = statement.query_map(
            params![workspace_id, query, limit as i64, offset as i64],
            conversation_summary_from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn rename_conversation(
        &mut self,
        workspace_id: &str,
        conversation_id: &str,
        title: &str,
    ) -> Result<(), RetrievalError> {
        validate_conversation_title(title)?;
        let updated = self.connection.execute(
            "UPDATE conversations SET title = ?1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?2 AND workspace_id = ?3",
            params![title.trim(), conversation_id, workspace_id],
        )?;
        if updated == 0 {
            return Err(RetrievalError::InvalidInput(
                "conversation does not exist in this workspace",
            ));
        }
        Ok(())
    }

    pub fn delete_conversation(
        &mut self,
        workspace_id: &str,
        conversation_id: &str,
    ) -> Result<bool, RetrievalError> {
        Ok(self.connection.execute(
            "DELETE FROM conversations WHERE id = ?1 AND workspace_id = ?2",
            params![conversation_id, workspace_id],
        )? > 0)
    }

    pub fn conversation_messages(
        &self,
        workspace_id: &str,
        conversation_id: &str,
    ) -> Result<Vec<StoredMessage>, RetrievalError> {
        let mut statement = self.connection.prepare(
            "SELECT m.message_id, m.conversation_id, m.position, m.role, m.content,
                    m.status, m.citations_json, m.insufficient_evidence, m.error, m.created_at
             FROM messages AS m
             JOIN conversations AS c ON c.id = m.conversation_id
             WHERE c.workspace_id = ?1 AND c.id = ?2
             ORDER BY m.position",
        )?;
        let rows = statement.query_map(
            params![workspace_id, conversation_id],
            stored_message_from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn prepare_conversation_turn(
        &mut self,
        workspace_id: &str,
        conversation_id: &str,
        user_message_id: &str,
        assistant_message_id: &str,
        question: &str,
        edit_message_id: Option<&str>,
    ) -> Result<Vec<ConversationHistory>, RetrievalError> {
        if question.trim().is_empty() || question.chars().count() > 10_000 {
            return Err(RetrievalError::InvalidInput(
                "question must contain 1 to 10000 characters",
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let conversation_exists: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE id = ?1 AND workspace_id = ?2)",
            params![conversation_id, workspace_id],
            |row| row.get(0),
        )?;
        if !conversation_exists {
            return Err(RetrievalError::InvalidInput(
                "conversation does not exist in this workspace",
            ));
        }

        let position = if let Some(edit_message_id) = edit_message_id {
            let existing_position: Option<i64> = transaction
                .query_row(
                    "SELECT position FROM messages
                     WHERE message_id = ?1 AND conversation_id = ?2 AND role = 'user'",
                    params![edit_message_id, conversation_id],
                    |row| row.get(0),
                )
                .optional()?;
            let position = existing_position.ok_or(RetrievalError::InvalidInput(
                "message cannot be edited in this conversation",
            ))?;
            transaction.execute(
                "DELETE FROM messages WHERE conversation_id = ?1 AND position > ?2",
                params![conversation_id, position],
            )?;
            transaction.execute(
                "UPDATE messages SET content = ?1, status = 'complete', error = NULL
                 WHERE message_id = ?2",
                params![question.trim(), edit_message_id],
            )?;
            position
        } else {
            let position: i64 = transaction.query_row(
                "SELECT COALESCE(MAX(position) + 1, 0) FROM messages WHERE conversation_id = ?1",
                [conversation_id],
                |row| row.get(0),
            )?;
            let title: String = transaction.query_row(
                "SELECT title FROM conversations WHERE id = ?1",
                [conversation_id],
                |row| row.get(0),
            )?;
            if position == 0 && title == "New conversation" {
                transaction.execute(
                    "UPDATE conversations SET title = ?1 WHERE id = ?2",
                    params![automatic_title(question), conversation_id],
                )?;
            }
            transaction.execute(
                "INSERT INTO messages(message_id, conversation_id, position, role, content, status)
                 VALUES (?1, ?2, ?3, 'user', ?4, 'complete')",
                params![user_message_id, conversation_id, position, question.trim()],
            )?;
            position
        };

        let history = conversation_history_before(&transaction, conversation_id, position)?;
        transaction.execute(
            "INSERT INTO messages(
                 message_id, conversation_id, position, role, content, status
             ) VALUES (?1, ?2, ?3, 'assistant', '', 'streaming')",
            params![assistant_message_id, conversation_id, position + 1],
        )?;
        transaction.execute(
            "UPDATE conversations SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?1",
            [conversation_id],
        )?;
        transaction.commit()?;
        Ok(history)
    }

    pub fn update_assistant_message(
        &mut self,
        message_id: &str,
        content: &str,
        status: &str,
        citations_json: &str,
        insufficient_evidence: bool,
        error: Option<&str>,
    ) -> Result<(), RetrievalError> {
        if !matches!(
            status,
            "streaming" | "complete" | "cancelled" | "error" | "interrupted"
        ) || content.chars().count() > 1_000_000
            || citations_json.len() > 1_000_000
            || error.is_some_and(|value| value.chars().count() > 4_000)
        {
            return Err(RetrievalError::InvalidInput(
                "assistant message update is outside the supported limits",
            ));
        }
        let updated = self.connection.execute(
            "UPDATE messages SET content = ?1, status = ?2, citations_json = ?3,
                    insufficient_evidence = ?4, error = ?5
             WHERE message_id = ?6 AND role = 'assistant'",
            params![
                content,
                status,
                citations_json,
                insufficient_evidence,
                error,
                message_id
            ],
        )?;
        if updated == 0 {
            return Err(RetrievalError::InvalidInput(
                "assistant message does not exist",
            ));
        }
        self.connection.execute(
            "UPDATE conversations SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = (SELECT conversation_id FROM messages WHERE message_id = ?1)",
            [message_id],
        )?;
        Ok(())
    }

    pub fn recover_interrupted_messages(&mut self) -> Result<usize, RetrievalError> {
        Ok(self.connection.execute(
            "UPDATE messages SET status = 'interrupted',
                    error = 'Generation was interrupted when the application closed.'
             WHERE role = 'assistant' AND status = 'streaming'",
            [],
        )?)
    }

    pub fn conversation(
        &self,
        workspace_id: &str,
        id: &str,
    ) -> Result<ConversationSummary, RetrievalError> {
        self.connection
            .query_row(
                "SELECT c.id, c.workspace_id, c.title, c.created_at, c.updated_at,
                        (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = c.id)
                 FROM conversations c WHERE c.workspace_id = ?1 AND c.id = ?2",
                params![workspace_id, id],
                conversation_summary_from_row,
            )
            .optional()?
            .ok_or(RetrievalError::InvalidInput(
                "conversation does not exist in this workspace",
            ))
    }

    pub fn workspace(&self, id: &str) -> Result<Workspace, RetrievalError> {
        self.connection
            .query_row(
                "SELECT id, name, created_at FROM workspaces WHERE id = ?1",
                [id],
                |row| {
                    Ok(Workspace {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        created_at: row.get(2)?,
                    })
                },
            )
            .optional()?
            .ok_or(RetrievalError::InvalidInput("workspace does not exist"))
    }

    pub fn embedding_model_id(&self) -> Result<Option<String>, RetrievalError> {
        self.connection
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [MODEL_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn reindex_embeddings(
        &mut self,
        provider: &mut dyn EmbeddingProvider,
        batch_size: usize,
    ) -> Result<usize, RetrievalError> {
        if batch_size == 0 || provider.dimensions() == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding batch size and dimension must be greater than zero",
            ));
        }

        let transaction = self.connection.transaction()?;
        let mut last_rowid = 0_i64;
        let mut processed = 0_usize;
        loop {
            let batch = {
                let mut statement = transaction.prepare(
                    "SELECT rowid, chunk_id, content FROM chunks
                     WHERE rowid > ?1 ORDER BY rowid LIMIT ?2",
                )?;
                let rows = statement.query_map(params![last_rowid, batch_size as i64], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            if batch.is_empty() {
                break;
            }

            let texts: Vec<&str> = batch.iter().map(|(_, _, text)| text.as_str()).collect();
            let embeddings = provider.embed(&texts, InputKind::Passage)?;
            if embeddings.len() != batch.len() {
                return Err(RetrievalError::InvalidEmbeddingCount {
                    expected: batch.len(),
                    actual: embeddings.len(),
                });
            }
            {
                let mut statement =
                    transaction.prepare("UPDATE chunks SET embedding = ?1 WHERE chunk_id = ?2")?;
                for ((_, chunk_id, _), embedding) in batch.iter().zip(embeddings) {
                    let normalized = normalize_embedding(embedding, provider.dimensions())?;
                    statement.execute(params![encode_embedding(&normalized), chunk_id])?;
                }
            }
            last_rowid = batch.last().map_or(last_rowid, |(rowid, _, _)| *rowid);
            processed = processed.saturating_add(batch.len());
        }
        if processed == 0 {
            return Err(RetrievalError::InvalidInput(
                "cannot reindex embeddings because the local index is empty",
            ));
        }
        write_embedding_signature(&transaction, provider.model_id(), provider.dimensions())?;
        transaction.commit()?;
        Ok(processed)
    }

    pub fn preview_document(
        &self,
        document_id: &str,
        limit: usize,
    ) -> Result<Vec<DocumentChunkPreview>, RetrievalError> {
        if !document_id.starts_with("sha256:")
            || document_id.len() != 71
            || !document_id[7..]
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(RetrievalError::InvalidInput(
                "document ID must be a SHA-256 identifier",
            ));
        }
        if !(1..=64).contains(&limit) {
            return Err(RetrievalError::InvalidInput(
                "document preview limit must be between 1 and 64",
            ));
        }
        let mut statement = self.connection.prepare(
            "SELECT chunk_id, page_number, section_title, content
             FROM chunks
             WHERE document_id = ?1
             ORDER BY COALESCE(page_number, 0), start_offset, chunk_id
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![document_id, limit as i64], |row| {
            let text: String = row.get(3)?;
            Ok(DocumentChunkPreview {
                chunk_id: row.get(0)?,
                page_number: row.get::<_, Option<i64>>(1)?.map(|value| value as u32),
                section_title: row.get(2)?,
                text: text.chars().take(4_000).collect(),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn preview_document_in_workspace(
        &self,
        workspace_id: &str,
        document_id: &str,
        limit: usize,
    ) -> Result<Vec<DocumentChunkPreview>, RetrievalError> {
        let is_member: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspace_documents
             WHERE workspace_id = ?1 AND document_id = ?2)",
            params![workspace_id, document_id],
            |row| row.get(0),
        )?;
        if !is_member {
            return Err(RetrievalError::InvalidInput(
                "document does not exist in this workspace",
            ));
        }
        self.preview_document(document_id, limit)
    }

    pub fn delete_document(&mut self, document_id: &str) -> Result<bool, RetrievalError> {
        let transaction = self.connection.transaction()?;
        let deleted = delete_document_in_transaction(&transaction, document_id)?;
        let remaining: usize =
            transaction.query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))?;
        if remaining == 0 {
            transaction.execute(
                "DELETE FROM metadata WHERE key IN (?1, ?2)",
                params![MODEL_KEY, DIMENSIONS_KEY],
            )?;
        }
        transaction.commit()?;
        Ok(deleted)
    }

    fn ensure_compatible(&self, model_id: &str, dimensions: usize) -> Result<(), RetrievalError> {
        let stored_model = self
            .connection
            .query_row(
                "SELECT value FROM metadata WHERE key = ?1",
                [MODEL_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(stored_model) = stored_model else {
            return Ok(());
        };
        if stored_model != model_id {
            return Err(RetrievalError::IncompatibleEmbeddingModel {
                stored: stored_model,
                requested: model_id.to_owned(),
            });
        }
        let stored_dimensions: String = self.connection.query_row(
            "SELECT value FROM metadata WHERE key = ?1",
            [DIMENSIONS_KEY],
            |row| row.get(0),
        )?;
        let stored_dimensions = stored_dimensions
            .parse::<usize>()
            .map_err(|_| RetrievalError::InvalidInput("index has invalid embedding metadata"))?;
        if stored_dimensions != dimensions {
            return Err(RetrievalError::IncompatibleEmbeddingDimension {
                stored: stored_dimensions,
                requested: dimensions,
            });
        }
        Ok(())
    }

    fn semantic_candidates(
        &self,
        query: &[f32],
        limit: usize,
        filter: &SearchFilter,
    ) -> Result<Vec<(String, f32)>, RetrievalError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit = limit.min(i64::MAX as usize);
        // The embedding is selected first so a rejected row never allocates
        // identifiers; only one decoded vector is resident at any moment.
        let mut statement = self.connection.prepare(
            "SELECT c.embedding, c.chunk_id
             FROM chunks AS c
             JOIN documents AS d ON d.document_id = c.document_id
             WHERE (?1 IS NULL OR d.filename = ?1)
               AND (?2 IS NULL OR d.document_id = ?2)
               AND (?3 IS NULL OR c.page_number = ?3)
               AND (?4 IS NULL OR EXISTS (
                    SELECT 1 FROM workspace_documents wd
                    WHERE wd.document_id = d.document_id AND wd.workspace_id = ?4
               ))
             ORDER BY c.chunk_id",
        )?;
        let page_number = filter.page_number.map(i64::from);
        let mut rows = statement.query(params![
            filter.filename.as_deref(),
            filter.document_id.as_deref(),
            page_number,
            filter.workspace_id.as_deref(),
        ])?;
        let mut top = BinaryHeap::<Reverse<RankedId>>::with_capacity(limit);

        while let Some(row) = rows.next()? {
            let bytes = match row.get_ref(0)? {
                rusqlite::types::ValueRef::Blob(bytes) => bytes,
                _ => {
                    return Err(RetrievalError::InvalidInput(
                        "stored embedding is not a binary blob",
                    ));
                }
            };
            let similarity = dot_product_encoded(query, bytes)?;
            let admits = if top.len() < limit {
                true
            } else {
                let smallest = &top.peek().expect("candidate heap is not empty").0;
                match similarity.total_cmp(&smallest.score) {
                    Ordering::Greater => true,
                    Ordering::Less => false,
                    // Equal scores use the same identifier tie-break as the final
                    // ranking so the cut-off stays deterministic.
                    Ordering::Equal => match row.get_ref(1)? {
                        rusqlite::types::ValueRef::Text(bytes) => {
                            let chunk_id = std::str::from_utf8(bytes).map_err(|_| {
                                RetrievalError::InvalidInput(
                                    "stored chunk identifier is not valid UTF-8",
                                )
                            })?;
                            chunk_id < smallest.chunk_id.as_str()
                        }
                        _ => {
                            return Err(RetrievalError::InvalidInput(
                                "stored chunk identifier is not text",
                            ));
                        }
                    },
                }
            };
            if !admits {
                continue;
            }
            let chunk_id: String = row.get(1)?;
            if top.len() == limit {
                top.pop();
            }
            top.push(Reverse(RankedId {
                chunk_id,
                score: similarity,
            }));
        }
        let mut candidates: Vec<_> = top
            .into_iter()
            .map(|Reverse(item)| (item.chunk_id, item.score))
            .collect();
        candidates.sort_by(|left, right| {
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        Ok(candidates)
    }

    fn lexical_candidates(
        &self,
        query: &str,
        limit: usize,
        filter: &SearchFilter,
    ) -> Result<Vec<SearchResult>, RetrievalError> {
        let terms: Vec<_> = query
            .split(|character: char| !character.is_alphanumeric())
            .filter(|term| !term.is_empty())
            .map(|term| format!("\"{term}\""))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.min(i64::MAX as usize);
        let fts_query = terms.join(" OR ");
        let page_number = filter.page_number.map(i64::from);
        let mut statement = self.connection.prepare(
            "SELECT c.document_id, c.chunk_id, d.filename, c.page_number,
                    c.section_title, c.start_offset, c.end_offset, c.content
             FROM chunk_search
             JOIN chunks AS c ON c.chunk_id = chunk_search.chunk_id
             JOIN documents AS d ON d.document_id = c.document_id
             WHERE chunk_search MATCH ?1
               AND (?2 IS NULL OR d.filename = ?2)
               AND (?3 IS NULL OR d.document_id = ?3)
               AND (?4 IS NULL OR c.page_number = ?4)
               AND (?5 IS NULL OR EXISTS (
                    SELECT 1 FROM workspace_documents wd
                    WHERE wd.document_id = d.document_id AND wd.workspace_id = ?5
               ))
             ORDER BY bm25(chunk_search), c.chunk_id
             LIMIT ?6",
        )?;
        let rows = statement.query_map(
            params![
                fts_query,
                filter.filename.as_deref(),
                filter.document_id.as_deref(),
                page_number,
                filter.workspace_id.as_deref(),
                limit as i64,
            ],
            |row| {
                Ok(SearchResult {
                    document_id: row.get(0)?,
                    chunk_id: row.get(1)?,
                    filename: row.get(2)?,
                    page_number: row.get::<_, Option<i64>>(3)?.map(|value| value as u32),
                    section_title: row.get(4)?,
                    start_offset: row.get::<_, i64>(5)? as usize,
                    end_offset: row.get::<_, i64>(6)? as usize,
                    text: row.get(7)?,
                    score: 0.0,
                    semantic_rank: None,
                    lexical_rank: None,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Load every requested chunk row in a single statement.
    ///
    /// The semantic scan produces candidate identifiers only; this batch lookup
    /// replaces the per-candidate `SELECT` that dominated small top-k searches.
    fn load_search_results<'a>(
        &self,
        chunk_ids: impl ExactSizeIterator<Item = &'a str>,
    ) -> Result<HashMap<String, SearchResult>, RetrievalError> {
        let count = chunk_ids.len();
        if count == 0 {
            return Ok(HashMap::new());
        }
        let placeholders = (1..=count)
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let statement = format!(
            "SELECT c.document_id, c.chunk_id, d.filename, c.page_number,
                    c.section_title, c.start_offset, c.end_offset, c.content
             FROM chunks AS c
             JOIN documents AS d ON d.document_id = c.document_id
             WHERE c.chunk_id IN ({placeholders})"
        );
        let mut statement = self.connection.prepare(&statement)?;
        let rows = statement.query_map(rusqlite::params_from_iter(chunk_ids), |row| {
            Ok(SearchResult {
                document_id: row.get(0)?,
                chunk_id: row.get(1)?,
                filename: row.get(2)?,
                page_number: row.get::<_, Option<i64>>(3)?.map(|value| value as u32),
                section_title: row.get(4)?,
                start_offset: row.get::<_, i64>(5)? as usize,
                end_offset: row.get::<_, i64>(6)? as usize,
                text: row.get(7)?,
                score: 0.0,
                semantic_rank: None,
                lexical_rank: None,
            })
        })?;
        let mut loaded = HashMap::with_capacity(count);
        for row in rows {
            let result = row?;
            loaded.insert(result.chunk_id.clone(), result);
        }
        Ok(loaded)
    }
}

fn migrate_database(connection: &mut Connection) -> Result<(), RetrievalError> {
    let mut version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > DATABASE_SCHEMA_VERSION {
        return Err(RetrievalError::InvalidInput(
            "database schema version is newer than this application",
        ));
    }

    if version < 1 {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS metadata (
                 key TEXT PRIMARY KEY NOT NULL,
                 value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS documents (
                 document_id TEXT PRIMARY KEY NOT NULL,
                 filename TEXT NOT NULL,
                 file_type TEXT NOT NULL,
                 file_hash TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS chunks (
                 chunk_id TEXT PRIMARY KEY NOT NULL,
                 document_id TEXT NOT NULL REFERENCES documents(document_id) ON DELETE CASCADE,
                 page_number INTEGER,
                 section_title TEXT,
                 start_offset INTEGER NOT NULL,
                 end_offset INTEGER NOT NULL,
                 content TEXT NOT NULL,
                 embedding BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS chunks_document_id ON chunks(document_id);
             CREATE VIRTUAL TABLE IF NOT EXISTS chunk_search USING fts5(
                 chunk_id UNINDEXED,
                 content,
                 tokenize = 'unicode61 remove_diacritics 0'
             );
             PRAGMA user_version = 1;",
        )?;
        transaction.commit()?;
        version = 1;
    }

    if version < 2 {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(
            "CREATE TABLE workspaces (
                 id TEXT PRIMARY KEY NOT NULL,
                 name TEXT NOT NULL UNIQUE COLLATE NOCASE,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             INSERT INTO workspaces(id, name) VALUES ('default', 'Default');
             CREATE TABLE workspace_documents (
                 workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
                 document_id TEXT NOT NULL REFERENCES documents(document_id) ON DELETE CASCADE,
                 source_path TEXT,
                 file_size INTEGER NOT NULL DEFAULT 0 CHECK(file_size >= 0),
                 imported_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                 PRIMARY KEY(workspace_id, document_id)
             );
             CREATE INDEX workspace_documents_document_id
                 ON workspace_documents(document_id);
             INSERT INTO workspace_documents(workspace_id, document_id)
                 SELECT 'default', document_id FROM documents;
             PRAGMA user_version = 2;",
        )?;
        transaction.commit()?;
        version = 2;
    }

    if version < 3 {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(
            "CREATE TABLE conversations (
                 id TEXT PRIMARY KEY NOT NULL,
                 workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
                 title TEXT NOT NULL,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                 updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
             );
             CREATE INDEX conversations_workspace_updated
                 ON conversations(workspace_id, updated_at DESC, id);
             CREATE TABLE messages (
                 message_id TEXT PRIMARY KEY NOT NULL,
                 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                 position INTEGER NOT NULL CHECK(position >= 0),
                 role TEXT NOT NULL CHECK(role IN ('user', 'assistant')),
                 content TEXT NOT NULL,
                 status TEXT NOT NULL CHECK(
                     status IN ('complete', 'streaming', 'cancelled', 'error', 'interrupted')
                 ),
                 citations_json TEXT NOT NULL DEFAULT '[]',
                 insufficient_evidence INTEGER NOT NULL DEFAULT 0
                     CHECK(insufficient_evidence IN (0, 1)),
                 error TEXT,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                 UNIQUE(conversation_id, position)
             );
             CREATE INDEX messages_conversation_position
                 ON messages(conversation_id, position);
             PRAGMA user_version = 3;",
        )?;
        transaction.commit()?;
    }
    Ok(())
}

fn validate_workspace_name(name: &str) -> Result<(), RetrievalError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(RetrievalError::InvalidInput(
            "workspace name must contain 1 to 64 printable characters",
        ));
    }
    Ok(())
}

fn validate_conversation_title(title: &str) -> Result<(), RetrievalError> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 120 || title.chars().any(char::is_control) {
        return Err(RetrievalError::InvalidInput(
            "conversation title must contain 1 to 120 printable characters",
        ));
    }
    Ok(())
}

fn automatic_title(question: &str) -> String {
    let normalized = question.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title = normalized.chars().take(56).collect::<String>();
    if normalized.chars().count() > 56 {
        title.push('…');
    }
    title
}

fn associate_document(
    transaction: &Transaction<'_>,
    workspace_id: &str,
    document_id: &str,
    source_path: Option<&str>,
    file_size: u64,
) -> Result<(), RetrievalError> {
    let file_size = i64::try_from(file_size)
        .map_err(|_| RetrievalError::InvalidInput("document size exceeds SQLite range"))?;
    transaction.execute(
        "INSERT INTO workspace_documents(workspace_id, document_id, source_path, file_size)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(workspace_id, document_id) DO UPDATE SET
             source_path = excluded.source_path,
             file_size = excluded.file_size,
             imported_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')",
        params![workspace_id, document_id, source_path, file_size],
    )?;
    Ok(())
}

fn delete_orphaned_documents(transaction: &Transaction<'_>) -> Result<(), RetrievalError> {
    transaction.execute(
        "DELETE FROM chunk_search
         WHERE chunk_id IN (
             SELECT c.chunk_id FROM chunks c
             WHERE NOT EXISTS (
                 SELECT 1 FROM workspace_documents wd
                 WHERE wd.document_id = c.document_id
             )
         )",
        [],
    )?;
    transaction.execute(
        "DELETE FROM documents
         WHERE NOT EXISTS (
             SELECT 1 FROM workspace_documents wd
             WHERE wd.document_id = documents.document_id
         )",
        [],
    )?;
    let remaining: usize =
        transaction.query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))?;
    if remaining == 0 {
        transaction.execute(
            "DELETE FROM metadata WHERE key IN (?1, ?2)",
            params![MODEL_KEY, DIMENSIONS_KEY],
        )?;
    }
    Ok(())
}

fn conversation_summary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConversationSummary> {
    Ok(ConversationSummary {
        id: row.get(0)?,
        workspace_id: row.get(1)?,
        title: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        message_count: row.get(5)?,
    })
}

fn stored_message_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredMessage> {
    Ok(StoredMessage {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        position: row.get::<_, i64>(2)? as usize,
        role: row.get(3)?,
        content: row.get(4)?,
        status: row.get(5)?,
        citations_json: row.get(6)?,
        insufficient_evidence: row.get(7)?,
        error: row.get(8)?,
        created_at: row.get(9)?,
    })
}

fn conversation_history_before(
    transaction: &Transaction<'_>,
    conversation_id: &str,
    before_position: i64,
) -> Result<Vec<ConversationHistory>, RetrievalError> {
    let mut statement = transaction.prepare(
        "SELECT m.message_id, m.conversation_id, m.position, m.role, m.content,
                m.status, m.citations_json, m.insufficient_evidence, m.error, m.created_at
         FROM messages AS m
         WHERE m.conversation_id = ?1 AND m.position < ?2
         ORDER BY m.position DESC LIMIT 12",
    )?;
    let rows = statement.query_map(
        params![conversation_id, before_position],
        stored_message_from_row,
    )?;
    let mut messages = rows.collect::<Result<Vec<_>, _>>()?;
    messages.reverse();
    let mut history = Vec::new();
    let mut pending_question: Option<String> = None;
    for message in messages {
        match message.role.as_str() {
            "user" => pending_question = Some(message.content.chars().take(4_000).collect()),
            "assistant"
                if matches!(
                    message.status.as_str(),
                    "complete" | "cancelled" | "interrupted"
                ) =>
            {
                if let Some(question) = pending_question.take() {
                    history.push(ConversationHistory {
                        question,
                        answer: message.content.chars().take(4_000).collect(),
                    });
                }
            }
            "assistant" => pending_question = None,
            _ => {}
        }
    }
    if history.len() > 6 {
        history.drain(..history.len() - 6);
    }
    Ok(history)
}

fn write_embedding_signature(
    transaction: &Transaction<'_>,
    model_id: &str,
    dimensions: usize,
) -> Result<(), RetrievalError> {
    transaction.execute(
        "INSERT INTO metadata(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![MODEL_KEY, model_id],
    )?;
    transaction.execute(
        "INSERT INTO metadata(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![DIMENSIONS_KEY, dimensions.to_string()],
    )?;
    Ok(())
}

fn delete_document_in_transaction(
    transaction: &Transaction<'_>,
    document_id: &str,
) -> Result<bool, RetrievalError> {
    transaction.execute(
        "DELETE FROM chunk_search
         WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE document_id = ?1)",
        [document_id],
    )?;
    let deleted = transaction.execute(
        "DELETE FROM documents WHERE document_id = ?1",
        [document_id],
    )?;
    Ok(deleted > 0)
}

fn normalize_embedding(
    mut embedding: Vec<f32>,
    expected_dimensions: usize,
) -> Result<Vec<f32>, RetrievalError> {
    if embedding.len() != expected_dimensions {
        return Err(RetrievalError::InvalidEmbedding {
            expected: expected_dimensions,
            actual: embedding.len(),
        });
    }
    if embedding.iter().any(|value| !value.is_finite()) {
        return Err(RetrievalError::InvalidInput(
            "embedding contains a non-finite value",
        ));
    }
    let norm = embedding
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    if norm <= f32::EPSILON {
        return Err(RetrievalError::InvalidInput(
            "embedding vector must have a nonzero magnitude",
        ));
    }
    embedding.iter_mut().for_each(|value| *value /= norm);
    Ok(embedding)
}

fn encode_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(std::mem::size_of_val(embedding));
    for value in embedding {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Compute the dot product directly from the stored little-endian blob.
///
/// Decoding into a `Vec<f32>` per scanned chunk made the semantic scan allocate
/// once per chunk in the index. Reading the blob in place keeps the scan bounded
/// by a single vector of accumulator state.
fn dot_product_encoded(query: &[f32], bytes: &[u8]) -> Result<f32, RetrievalError> {
    let dimensions = query.len();
    let word_bytes = std::mem::size_of::<f32>();
    if bytes.len() != std::mem::size_of_val(query) {
        return Err(RetrievalError::InvalidEmbedding {
            expected: dimensions,
            actual: bytes.len() / word_bytes,
        });
    }
    let (words, remainder) = bytes.as_chunks::<4>();
    if !remainder.is_empty() {
        return Err(RetrievalError::InvalidEmbedding {
            expected: dimensions,
            actual: bytes.len() / word_bytes,
        });
    }
    let mut total = 0.0_f32;
    for (query, word) in query.iter().zip(words) {
        let stored = f32::from_le_bytes(*word);
        if !stored.is_finite() {
            return Err(RetrievalError::InvalidInput(
                "stored embedding contains a non-finite value",
            ));
        }
        total += query * stored;
    }
    Ok(total)
}

fn reciprocal_rank_score(
    semantic_rank: Option<usize>,
    lexical_rank: Option<usize>,
    constant: usize,
) -> f64 {
    let score = |rank: usize| 1.0 / (constant as f64 + rank as f64);
    semantic_rank.map_or(0.0, score) + lexical_rank.map_or(0.0, score)
}

struct RankedId {
    chunk_id: String,
    score: f32,
}

impl PartialEq for RankedId {
    fn eq(&self, other: &Self) -> bool {
        self.score.total_cmp(&other.score) == Ordering::Equal && self.chunk_id == other.chunk_id
    }
}

impl Eq for RankedId {}

impl PartialOrd for RankedId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RankedId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.chunk_id.cmp(&self.chunk_id))
    }
}
