use std::error::Error;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process;
use std::str::FromStr;

use futures_util::StreamExt;
use rust_rag_application::{AnswerEvent, ChatTurn, RagAnswer, RagOptions, answer_stream};
use rust_rag_ingestion::{IngestionConfig, ingest_file};
use rust_rag_providers::{
    GenerationSettings, LlmError, LlmProvider, ProviderConfig, ProviderKind, cancellation_token,
};
use rust_rag_retrieval::{
    FastEmbedProvider, IndexOutcome, IndexingOptions, LocalEmbeddingModel, SearchOptions, Store,
    download_model, embedding_models, model_is_downloaded,
};
use tokio::io::{AsyncBufReadExt, BufReader};

struct Settings {
    data_dir: PathBuf,
    cache_dir: Option<PathBuf>,
    embedding_model: LocalEmbeddingModel,
    batch_size: usize,
}

impl Settings {
    fn new() -> Result<Self, Box<dyn Error>> {
        let model = std::env::var("RUST_RAG_EMBEDDING_MODEL").map_or_else(
            |_| Ok(LocalEmbeddingModel::default()),
            |value| LocalEmbeddingModel::from_str(&value),
        )?;
        let data_dir = std::env::var_os("RUST_RAG_DATA_DIR")
            .map(PathBuf::from)
            .map_or_else(default_data_dir, Ok)?;
        let cache_dir = std::env::var_os("RUST_RAG_MODEL_CACHE_DIR").map(PathBuf::from);
        Ok(Self {
            data_dir,
            cache_dir,
            embedding_model: model,
            batch_size: 16,
        })
    }

    fn resolved_cache_dir(&self) -> PathBuf {
        self.cache_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join("models"))
    }

    fn database_path(&self) -> PathBuf {
        self.data_dir.join("index.sqlite3")
    }
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("error: {error}");
        process::exit(2);
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut settings = Settings::new()?;
    let mut position = 0;
    while let Some(option) = arguments.get(position).and_then(|value| value.to_str()) {
        match option {
            "--data-dir" => {
                settings.data_dir = PathBuf::from(required_os_argument(
                    &arguments,
                    position + 1,
                    "--data-dir requires a path",
                )?);
                position += 2;
            }
            "--cache-dir" => {
                settings.cache_dir = Some(PathBuf::from(required_os_argument(
                    &arguments,
                    position + 1,
                    "--cache-dir requires a path",
                )?));
                position += 2;
            }
            "--embedding-model" => {
                let model = required_text_argument(
                    &arguments,
                    position + 1,
                    "--embedding-model requires a supported model ID",
                )?;
                settings.embedding_model = LocalEmbeddingModel::from_str(model)?;
                position += 2;
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            _ => break,
        }
    }

    let Some(command) = arguments.get(position).and_then(|value| value.to_str()) else {
        print_help();
        return Err("a command is required".into());
    };
    position += 1;
    match command {
        "ingest" => ingest_command(&arguments[position..]),
        "models" => models_command(&arguments[position..], &settings).await,
        "index" => index_command(&arguments[position..], &settings),
        "search" => search_command(&arguments[position..], &settings),
        "documents" => documents_command(&arguments[position..], &settings),
        "providers" => providers_command(&arguments[position..]).await,
        "ask" => ask_command(&arguments[position..], &settings).await,
        "chat" => chat_command(&arguments[position..], &settings).await,
        other => {
            print_help();
            Err(format!("unknown command: {other}").into())
        }
    }
}

fn ingest_command(arguments: &[OsString]) -> Result<(), Box<dyn Error>> {
    let Some(path) = arguments.first() else {
        return Err("ingest requires a document path".into());
    };
    if arguments.len() != 1 {
        return Err("ingest accepts exactly one document path".into());
    }
    display_document(&ingest_file(
        PathBuf::from(path),
        &IngestionConfig::default(),
    )?);
    Ok(())
}

async fn models_command(arguments: &[OsString], settings: &Settings) -> Result<(), Box<dyn Error>> {
    match arguments.first().and_then(|value| value.to_str()) {
        Some("list") if arguments.len() == 1 => {
            let cache_dir = settings.resolved_cache_dir();
            println!("Model cache: {}", cache_dir.display());
            for model in embedding_models()? {
                let id = LocalEmbeddingModel::from_str(model.id)?;
                let selected = if id == settings.embedding_model {
                    " [selected]"
                } else {
                    ""
                };
                let recommended = if model.recommended {
                    " [recommended]"
                } else {
                    ""
                };
                let status = if model_is_downloaded(id, &cache_dir)? {
                    "downloaded"
                } else {
                    "not downloaded"
                };
                println!(
                    "{}{}{} — {} dimensions — {} — {}",
                    model.id, selected, recommended, model.dimensions, status, model.description
                );
            }
            Ok(())
        }
        Some("download") if arguments.len() <= 2 => {
            let model = if arguments.len() == 2 {
                LocalEmbeddingModel::from_str(required_text_argument(
                    arguments,
                    1,
                    "model ID must be UTF-8",
                )?)?
            } else {
                settings.embedding_model
            };
            let cache_dir = settings.resolved_cache_dir();
            println!("Downloading {} to {}", model.id(), cache_dir.display());
            tokio::task::spawn_blocking(move || download_model(model, &cache_dir)).await??;
            println!("Model {} is ready for offline use.", model.id());
            Ok(())
        }
        _ => {
            print_help();
            Err("use `models list` or `models download [MODEL]`".into())
        }
    }
}

fn index_command(arguments: &[OsString], settings: &Settings) -> Result<(), Box<dyn Error>> {
    let Some(path) = arguments.first() else {
        return Err("index requires a document path".into());
    };
    let mut options = IndexingOptions::default();
    let mut position = 1;
    while position < arguments.len() {
        match required_text_argument(arguments, position, "index option must be UTF-8")? {
            "--reindex" => {
                options.reindex = true;
                position += 1;
            }
            "--batch-size" => {
                let value = required_text_argument(
                    arguments,
                    position + 1,
                    "--batch-size requires a positive integer",
                )?;
                options.batch_size = parse_positive_usize(value, "batch size")?;
                position += 2;
            }
            option => return Err(format!("unknown index option: {option}").into()),
        }
    }
    let document = ingest_file(PathBuf::from(path), &IngestionConfig::default())?;
    let mut provider = FastEmbedProvider::open(
        settings.embedding_model,
        &settings.resolved_cache_dir(),
        options.batch_size,
    )?;
    let mut store = Store::open(settings.database_path())?;
    match store.index_document(&document, &mut provider, options)? {
        IndexOutcome::Indexed { chunks } => {
            println!(
                "Indexed {} ({} chunks).",
                document.metadata.filename, chunks
            )
        }
        IndexOutcome::AlreadyIndexed { chunks } => println!(
            "{} is already indexed ({} chunks); use --reindex to replace it.",
            document.metadata.filename, chunks
        ),
        IndexOutcome::Reindexed { chunks } => {
            println!(
                "Reindexed {} ({} chunks).",
                document.metadata.filename, chunks
            )
        }
    }
    Ok(())
}

fn search_command(arguments: &[OsString], settings: &Settings) -> Result<(), Box<dyn Error>> {
    let mut words = Vec::new();
    let mut options = SearchOptions::default();
    let mut position = 0;
    while position < arguments.len() {
        let current =
            required_text_argument(arguments, position, "search arguments must be UTF-8")?;
        match current {
            "--top-k" => {
                let value = required_text_argument(
                    arguments,
                    position + 1,
                    "--top-k requires a positive integer",
                )?;
                options.top_k = parse_positive_usize(value, "top-k")?;
                position += 2;
            }
            "--filename" => {
                options.filter.filename = Some(
                    required_text_argument(arguments, position + 1, "--filename requires a value")?
                        .to_owned(),
                );
                position += 2;
            }
            "--document-id" => {
                options.filter.document_id = Some(
                    required_text_argument(
                        arguments,
                        position + 1,
                        "--document-id requires a value",
                    )?
                    .to_owned(),
                );
                position += 2;
            }
            "--page" => {
                let page = required_text_argument(
                    arguments,
                    position + 1,
                    "--page requires a positive integer",
                )?;
                options.filter.page_number = Some(
                    u32::try_from(parse_positive_usize(page, "page number")?)
                        .map_err(|_| "page number is too large")?,
                );
                position += 2;
            }
            value if value.starts_with("--") => {
                return Err(format!("unknown search option: {value}").into());
            }
            value => {
                words.push(value);
                position += 1;
            }
        }
    }
    let query = words.join(" ");
    if query.trim().is_empty() {
        return Err("search requires a query".into());
    }
    let mut provider = FastEmbedProvider::open(
        settings.embedding_model,
        &settings.resolved_cache_dir(),
        settings.batch_size,
    )?;
    let store = Store::open(settings.database_path())?;
    let results = store.search(&query, &mut provider, &options)?;
    if results.is_empty() {
        println!("No matching chunks found.");
    }
    for (index, result) in results.iter().enumerate() {
        println!(
            "{}. {}{} — {} (score {:.6}; semantic rank {}; lexical rank {})",
            index + 1,
            result.filename,
            result
                .page_number
                .map_or_else(String::new, |page| format!(", page {page}")),
            result
                .section_title
                .as_deref()
                .unwrap_or("section unavailable"),
            result.score,
            result
                .semantic_rank
                .map_or_else(|| "—".to_owned(), |rank| rank.to_string()),
            result
                .lexical_rank
                .map_or_else(|| "—".to_owned(), |rank| rank.to_string()),
        );
        println!("   Document: {}", result.document_id);
        println!("   Chunk: {}", result.chunk_id);
        println!("   Excerpt: {}", result.text);
    }
    Ok(())
}

fn documents_command(arguments: &[OsString], settings: &Settings) -> Result<(), Box<dyn Error>> {
    match arguments.first().and_then(|value| value.to_str()) {
        Some("list") if arguments.len() == 1 => {
            let store = Store::open(settings.database_path())?;
            let documents = store.list_documents()?;
            if documents.is_empty() {
                println!("No indexed documents.");
            }
            for document in documents {
                println!(
                    "{} — {} ({}, {} chunks; {})",
                    document.document_id,
                    document.filename,
                    document.file_type,
                    document.chunk_count,
                    document.file_hash
                );
            }
            Ok(())
        }
        Some("delete") if arguments.len() == 2 => {
            let document_id = required_text_argument(arguments, 1, "document ID must be UTF-8")?;
            let mut store = Store::open(settings.database_path())?;
            if store.delete_document(document_id)? {
                println!("Deleted indexed document {document_id}.");
            } else {
                println!("Document {document_id} was not found in the local index.");
            }
            Ok(())
        }
        _ => {
            print_help();
            Err("use `documents list` or `documents delete <DOCUMENT_ID>`".into())
        }
    }
}

struct AskOptions {
    provider: ProviderKind,
    model: Option<String>,
    retrieval: SearchOptions,
    context_tokens: usize,
    generation: GenerationSettings,
    json: bool,
}

impl AskOptions {
    fn parse(arguments: &[OsString]) -> Result<(Self, Vec<String>), Box<dyn Error>> {
        let provider = std::env::var("RUST_RAG_LLM_PROVIDER").map_or_else(
            |_| Ok(ProviderKind::Ollama),
            |value| ProviderKind::from_str(&value),
        )?;
        let mut options = Self {
            provider,
            model: None,
            retrieval: SearchOptions::default(),
            context_tokens: 4_096,
            generation: GenerationSettings::default(),
            json: false,
        };
        let mut words = Vec::new();
        let mut position = 0;
        while position < arguments.len() {
            let current =
                required_text_argument(arguments, position, "command arguments must be UTF-8")?;
            match current {
                "--provider" => {
                    options.provider = ProviderKind::from_str(required_text_argument(
                        arguments,
                        position + 1,
                        "--provider requires an ID",
                    )?)?;
                    position += 2;
                }
                "--model" => {
                    options.model = Some(
                        required_text_argument(
                            arguments,
                            position + 1,
                            "--model requires a provider model name",
                        )?
                        .to_owned(),
                    );
                    position += 2;
                }
                "--top-k" => {
                    options.retrieval.top_k = parse_positive_usize(
                        required_text_argument(
                            arguments,
                            position + 1,
                            "--top-k requires a positive integer",
                        )?,
                        "top-k",
                    )?;
                    position += 2;
                }
                "--context-tokens" => {
                    options.context_tokens = parse_positive_usize(
                        required_text_argument(
                            arguments,
                            position + 1,
                            "--context-tokens requires a positive integer",
                        )?,
                        "context token budget",
                    )?;
                    position += 2;
                }
                "--context-window" => {
                    options.generation.context_window = parse_positive_usize(
                        required_text_argument(
                            arguments,
                            position + 1,
                            "--context-window requires a positive integer",
                        )?,
                        "context window",
                    )?;
                    position += 2;
                }
                "--max-tokens" => {
                    options.generation.max_output_tokens = parse_positive_usize(
                        required_text_argument(
                            arguments,
                            position + 1,
                            "--max-tokens requires a positive integer",
                        )?,
                        "maximum output tokens",
                    )?;
                    position += 2;
                }
                "--temperature" => {
                    let temperature = required_text_argument(
                        arguments,
                        position + 1,
                        "--temperature requires a number between 0 and 2",
                    )?
                    .parse::<f32>()?;
                    options.generation.temperature = temperature;
                    options.generation.validate()?;
                    position += 2;
                }
                "--json" => {
                    options.json = true;
                    position += 1;
                }
                value if value.starts_with("--") => {
                    return Err(format!("unknown ask option: {value}").into());
                }
                value => {
                    words.push(value.to_owned());
                    position += 1;
                }
            }
        }
        Ok((options, words))
    }

    fn rag_options(&self) -> RagOptions {
        RagOptions {
            retrieval: self.retrieval.clone(),
            context_token_budget: self.context_tokens,
            generation: self.generation.clone(),
        }
    }
}

async fn providers_command(arguments: &[OsString]) -> Result<(), Box<dyn Error>> {
    let Some(action) = arguments.first().and_then(|value| value.to_str()) else {
        return Err("use `providers list` or `providers check`".into());
    };
    match action {
        "list" if arguments.len() == 1 => {
            for kind in ProviderKind::ALL
                .into_iter()
                .filter(|kind| *kind != ProviderKind::Native)
            {
                let mode = if kind.is_local() { "local" } else { "remote" };
                let status = if ProviderConfig::is_configured(kind) {
                    "configured"
                } else {
                    "not configured"
                };
                println!("{} ({mode}; {status})", kind.id());
            }
            Ok(())
        }
        "check" => {
            let (options, _) = AskOptions::parse(&arguments[1..])?;
            let config = ProviderConfig::from_env(options.provider, options.model.as_deref())?;
            let provider = config.create_provider()?;
            if provider.endpoint_is_remote() {
                eprintln!(
                    "Privacy notice: {} contacts a remote endpoint for model availability.",
                    provider.id()
                );
            }
            let availability = provider.check_availability().await?;
            println!(
                "{} model '{}' is {}.",
                availability.provider,
                availability.model,
                if availability.available {
                    "available"
                } else {
                    "not available"
                }
            );
            if !availability.available {
                return Err("configured provider model is not available".into());
            }
            Ok(())
        }
        _ => {
            Err("use `providers list` or `providers check [--provider ID] [--model MODEL]`".into())
        }
    }
}

async fn ask_command(arguments: &[OsString], settings: &Settings) -> Result<(), Box<dyn Error>> {
    let (options, words) = AskOptions::parse(arguments)?;
    let question = words.join(" ");
    if question.trim().is_empty() {
        return Err("ask requires a question".into());
    }
    let QaContext {
        provider,
        mut embedding_provider,
        store,
    } = open_qa(settings, &options)?;
    let answer = generate_answer(
        &store,
        &mut embedding_provider,
        provider.as_ref(),
        &options,
        &question,
        &[],
    )
    .await?;
    if options.json {
        serde_json::to_writer(std::io::stdout(), &answer)?;
        println!();
    }
    Ok(())
}

async fn chat_command(arguments: &[OsString], settings: &Settings) -> Result<(), Box<dyn Error>> {
    let (options, words) = AskOptions::parse(arguments)?;
    if !words.is_empty() {
        return Err("chat takes questions interactively; do not pass a question".into());
    }
    let QaContext {
        provider,
        mut embedding_provider,
        store,
    } = open_qa(settings, &options)?;
    let stdin = tokio::io::stdin();
    let mut input = BufReader::new(stdin);
    let mut history = Vec::<ChatTurn>::new();
    loop {
        print!("You> ");
        std::io::stdout().flush()?;
        let mut question = String::new();
        if input.read_line(&mut question).await? == 0 {
            break;
        }
        let question = question.trim();
        if question.is_empty() {
            continue;
        }
        if matches!(question, "/exit" | "/quit") {
            break;
        }
        let answer = generate_answer(
            &store,
            &mut embedding_provider,
            provider.as_ref(),
            &options,
            question,
            &history,
        )
        .await?;
        history.push(ChatTurn {
            question: question.to_owned(),
            answer: answer.answer.clone(),
        });
        if history.len() > 8 {
            history.remove(0);
        }
        if options.json {
            serde_json::to_writer(std::io::stdout(), &answer)?;
            println!();
        }
    }
    Ok(())
}

struct QaContext {
    provider: Box<dyn LlmProvider>,
    embedding_provider: FastEmbedProvider,
    store: Store,
}

fn open_qa(settings: &Settings, options: &AskOptions) -> Result<QaContext, Box<dyn Error>> {
    let provider_config = ProviderConfig::from_env(options.provider, options.model.as_deref())?;
    let provider = provider_config.create_provider()?;
    if provider.endpoint_is_remote() {
        eprintln!(
            "Privacy notice: the selected remote endpoint will receive your question and retrieved document excerpts."
        );
    }
    let embedding_provider = FastEmbedProvider::open(
        settings.embedding_model,
        &settings.resolved_cache_dir(),
        settings.batch_size,
    )?;
    let store = Store::open(settings.database_path())?;
    Ok(QaContext {
        provider,
        embedding_provider,
        store,
    })
}

async fn generate_answer(
    store: &Store,
    embedding_provider: &mut FastEmbedProvider,
    provider: &dyn LlmProvider,
    options: &AskOptions,
    question: &str,
    history: &[ChatTurn],
) -> Result<RagAnswer, Box<dyn Error>> {
    let cancellation = cancellation_token();
    let rag_options = options.rag_options();
    let answer_start = answer_stream(
        store,
        embedding_provider,
        provider,
        question,
        history,
        &rag_options,
        cancellation.clone(),
    );
    tokio::pin!(answer_start);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let mut stream = tokio::select! {
        result = &mut answer_start => result?,
        signal = &mut interrupt => {
            signal?;
            cancellation.cancel();
            return Err(LlmError::Cancelled.into());
        }
    };
    let mut completed = None;
    if !options.json {
        print!("Assistant> ");
        std::io::stdout().flush()?;
    }
    loop {
        tokio::select! {
            result = stream.next() => {
                let Some(event) = result else {
                    break;
                };
                match event? {
                    AnswerEvent::Text(text) if !options.json => {
                        print!("{text}");
                        std::io::stdout().flush()?;
                    }
                    AnswerEvent::Text(_) => {}
                    AnswerEvent::Completed(answer) => completed = Some(answer),
                }
            }
            signal = &mut interrupt => {
                signal?;
                cancellation.cancel();
                return Err(LlmError::Cancelled.into());
            }
        }
    }
    let answer = completed.ok_or("answer stream ended without a final result")?;
    if !options.json {
        println!();
        if answer.insufficient_evidence {
            println!("Evidence: insufficient");
        }
        for citation in &answer.citations {
            println!(
                "Citation [{}]: {}{} — chunk {}",
                citation.source_id,
                citation.filename,
                citation
                    .page_number
                    .map_or_else(String::new, |page| format!(", page {page}")),
                citation.chunk_id
            );
            println!("  Excerpt: {}", citation.excerpt);
        }
    }
    Ok(answer)
}

fn required_os_argument<'a>(
    arguments: &'a [OsString],
    position: usize,
    message: &'static str,
) -> Result<&'a std::ffi::OsStr, Box<dyn Error>> {
    arguments
        .get(position)
        .map(OsString::as_os_str)
        .ok_or_else(|| message.into())
}

fn required_text_argument<'a>(
    arguments: &'a [OsString],
    position: usize,
    message: &'static str,
) -> Result<&'a str, Box<dyn Error>> {
    arguments
        .get(position)
        .and_then(|value| value.to_str())
        .ok_or_else(|| message.into())
}

fn parse_positive_usize(value: &str, name: &'static str) -> Result<usize, Box<dyn Error>> {
    let parsed = value.parse::<usize>()?;
    if parsed == 0 {
        return Err(format!("{name} must be greater than zero").into());
    }
    Ok(parsed)
}

fn default_data_dir() -> Result<PathBuf, Box<dyn Error>> {
    if cfg!(target_os = "windows")
        && let Some(path) = std::env::var_os("LOCALAPPDATA")
    {
        return Ok(PathBuf::from(path).join("rust-rag"));
    }
    if cfg!(target_os = "macos")
        && let Some(path) = std::env::var_os("HOME")
    {
        return Ok(PathBuf::from(path)
            .join("Library")
            .join("Application Support")
            .join("rust-rag"));
    }
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(path).join("rust-rag"));
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("rust-rag")
        })
        .ok_or_else(|| "could not determine the application data directory; use --data-dir".into())
}

fn print_help() {
    println!(
        "Usage: rust-rag [--data-dir DIR] [--cache-dir DIR] [--embedding-model MODEL] <COMMAND>"
    );
    println!("Commands:");
    println!("  ingest <FILE>");
    println!("  models list");
    println!("  models download [MODEL]");
    println!("  index <FILE> [--reindex] [--batch-size N]");
    println!("  search <QUERY> [--top-k N] [--filename NAME] [--document-id ID] [--page N]");
    println!("  documents list");
    println!("  documents delete <DOCUMENT_ID>");
    println!("  providers list");
    println!("  providers check [--provider ID] [--model MODEL]");
    println!(
        "  ask <QUESTION> [--provider ID] [--model MODEL] [--top-k N] [--context-tokens N] [--context-window N] [--max-tokens N] [--temperature T] [--json]"
    );
    println!("  chat [ASK OPTIONS]");
    println!("Models: multilingual-e5-small (default), bge-m3");
}

fn display_document(document: &rust_rag_ingestion::Document) {
    println!("Document: {}", document.metadata.filename);
    println!("ID: {}", document.metadata.id);
    println!("File type: {}", document.metadata.file_type);
    println!("SHA-256: {}", document.metadata.file_hash);
    println!("Chunks: {}", document.chunks.len());

    for chunk in &document.chunks {
        println!();
        println!("Chunk: {}", chunk.id);
        println!("Tokens: {}", chunk.token_count);
        println!(
            "Page: {}",
            chunk
                .source
                .page_number
                .map_or_else(|| "not available".to_owned(), |page| page.to_string())
        );
        println!(
            "Section: {}",
            chunk
                .source
                .section_title
                .as_deref()
                .unwrap_or("not available")
        );
        println!(
            "UTF-8 byte offsets: {}..{}",
            chunk.source.start_offset, chunk.source.end_offset
        );
        println!("Text:\n{}", chunk.text);
    }
}
