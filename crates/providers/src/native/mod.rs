//! In-process, offline GGUF generation. Each engine owns its worker and cache.
mod llama;
mod output;
#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, TryLockError, mpsc};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use tokio::sync::mpsc as async_mpsc;

#[cfg(test)]
use crate::GenerationSettings;
use crate::{
    CancellationToken, GenerationRequest, GenerationStream, LlmError, LlmProvider,
    ModelAvailability,
};
use output::OutputDecoder;

/// Native provider identifier used in persisted settings.
pub const NATIVE_PROVIDER_ID: &str = "native";
pub const DEFAULT_CONTEXT_WINDOW: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeStage {
    Loading,
    Generating,
}

/// Settings specific to a local model. Context, output and sampling limits
/// are supplied on each generation request via the standard provider API.
#[derive(Clone, Debug)]
pub struct NativeModelConfig {
    path: PathBuf,
    threads: i32,
    thinking: bool,
    memory_budget: Option<u64>,
}

impl NativeModelConfig {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, LlmError> {
        let path = path.into();
        Self::validate_path(&path)?;
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4));
        Ok(Self {
            path,
            threads: threads as i32,
            thinking: false,
            memory_budget: None,
        })
    }

    /// Validate a local, absolute GGUF path without touching the filesystem.
    pub fn validate_path(path: &Path) -> Result<(), LlmError> {
        validate_local_path(path)?;
        if path
            .extension()
            .is_some_and(|value| value.eq_ignore_ascii_case("gguf"))
        {
            Ok(())
        } else {
            Err(LlmError::Configuration(
                "select a file with a .gguf extension".into(),
            ))
        }
    }

    pub fn with_threads(mut self, threads: usize) -> Result<Self, LlmError> {
        if !(1..=256).contains(&threads) {
            return Err(LlmError::Configuration(
                "native CPU threads must be between 1 and 256".into(),
            ));
        }
        self.threads = threads as i32;
        Ok(self)
    }

    #[must_use]
    pub fn with_thinking(mut self, thinking: bool) -> Self {
        self.thinking = thinking;
        self
    }

    /// Optional preflight ceiling for weights and estimated working memory.
    #[must_use]
    pub fn with_memory_budget(mut self, bytes: u64) -> Self {
        self.memory_budget = Some(bytes);
        self
    }
}

/// A native runtime with an isolated model cache and one blocking worker.
/// Cloning shares that engine. Construct another engine for isolated use.
#[derive(Clone)]
pub struct NativeEngine {
    worker: mpsc::SyncSender<Work>,
}

/// Hosts may share a gate across isolated engines to serialize model loads.
#[derive(Clone, Default)]
pub struct NativeLoadGate(Arc<Mutex<()>>);

impl NativeEngine {
    pub fn new(idle_timeout: Duration) -> Result<Self, LlmError> {
        Self::with_load_gate(idle_timeout, NativeLoadGate::default())
    }

    pub fn with_load_gate(idle_timeout: Duration, gate: NativeLoadGate) -> Result<Self, LlmError> {
        Self::spawn(llama::CpuBackend, idle_timeout, gate)
    }

    fn spawn<B: EngineBackend>(
        backend: B,
        idle_timeout: Duration,
        gate: NativeLoadGate,
    ) -> Result<Self, LlmError> {
        if idle_timeout.is_zero() {
            return Err(LlmError::Configuration(
                "native model idle timeout must be positive".into(),
            ));
        }
        let (worker, queue) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("rust-rag-inference".to_owned())
            .spawn(move || run_worker(backend, queue, idle_timeout, gate))
            .map_err(|_| LlmError::NativeUnavailable)?;
        Ok(Self { worker })
    }

    pub fn provider(&self, config: NativeModelConfig) -> NativeProvider {
        NativeProvider {
            engine: self.clone(),
            model: config
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            config,
            status: None,
        }
    }
}

/// Implements the same streaming interface used by remote and Ollama providers.
pub struct NativeProvider {
    engine: NativeEngine,
    config: NativeModelConfig,
    model: String,
    status: Option<Arc<dyn Fn(NativeStage) + Send + Sync>>,
}

impl NativeProvider {
    /// Observe phase transitions on the blocking worker. The callback should return promptly.
    #[must_use]
    pub fn with_status(mut self, observer: impl Fn(NativeStage) + Send + Sync + 'static) -> Self {
        self.status = Some(Arc::new(observer));
        self
    }
}

#[async_trait]
impl LlmProvider for NativeProvider {
    fn id(&self) -> &'static str {
        NATIVE_PROVIDER_ID
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn endpoint_is_remote(&self) -> bool {
        false
    }

    async fn check_availability(&self) -> Result<ModelAvailability, LlmError> {
        let path = self.config.path.clone();
        tokio::task::spawn_blocking(move || inspect_model(&path))
            .await
            .map_err(|_| LlmError::NativeUnavailable)??;
        Ok(ModelAvailability {
            provider: self.id(),
            model: self.model.clone(),
            available: true,
        })
    }

    async fn generate_stream(
        &self,
        request: GenerationRequest,
        cancellation: CancellationToken,
    ) -> Result<GenerationStream, LlmError> {
        request.settings.validate()?;
        if request.settings.context_window > 65_536
            || request.settings.max_output_tokens >= request.settings.context_window
        {
            return Err(LlmError::Configuration(
                "native output must fit in a context window of at most 65536 tokens".into(),
            ));
        }
        if cancellation.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let cancel = cancellation.child_token();
        let guard = cancel.clone().drop_guard();
        let (output, mut receiver) = async_mpsc::channel(16);
        let work = Work {
            config: self.config.clone(),
            request,
            cancel: cancel.clone(),
            output,
            status: self.status.clone(),
        };
        self.engine
            .worker
            .try_send(work)
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => LlmError::NativeBusy,
                mpsc::TrySendError::Disconnected(_) => LlmError::NativeUnavailable,
            })?;
        Ok(Box::pin(async_stream::stream! {
            let _guard = guard;
            loop {
                let item = tokio::select! {
                    biased;
                    () = cancel.cancelled() => Some(Err(LlmError::Cancelled)),
                    item = receiver.recv() => item,
                };
                match item {
                    Some(Ok(Some(text))) => yield Ok(text),
                    Some(Ok(None)) => break,
                    Some(Err(error)) => { yield Err(error); break; }
                    None => { yield Err(LlmError::NativeUnavailable); break; }
                }
            }
        }))
    }
}

type WorkerOutput = Result<Option<String>, LlmError>;

struct Work {
    config: NativeModelConfig,
    request: GenerationRequest,
    cancel: CancellationToken,
    output: async_mpsc::Sender<WorkerOutput>,
    status: Option<Arc<dyn Fn(NativeStage) + Send + Sync>>,
}

impl Work {
    fn check_cancel(&self) -> Result<(), LlmError> {
        if self.cancel.is_cancelled() || self.output.is_closed() {
            Err(LlmError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn write(&self, text: String) -> Result<(), LlmError> {
        self.check_cancel()?;
        if !text.is_empty() {
            self.send(Ok(Some(text)))?;
        }
        Ok(())
    }

    fn send(&self, mut value: WorkerOutput) -> Result<(), LlmError> {
        loop {
            self.check_cancel()?;
            match self.output.try_send(value) {
                Ok(()) => return Ok(()),
                Err(async_mpsc::error::TrySendError::Closed(_)) => return Err(LlmError::Cancelled),
                Err(async_mpsc::error::TrySendError::Full(pending)) => {
                    value = pending;
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }

    fn report(&self, stage: NativeStage) {
        if let Some(observer) = &self.status {
            observer(stage);
        }
    }
}

// The cache lifecycle and provider API are independent of the CPU implementation.
trait EngineBackend: Send + 'static {
    type Model;
    fn load(&self, path: &Path, cancellation: &CancellationToken) -> Result<Self::Model, LlmError>;
    fn generate(&self, model: &Self::Model, work: &Work) -> Result<(), LlmError>;
}

#[derive(Eq, PartialEq)]
struct ModelFile {
    path: PathBuf,
    bytes: u64,
    modified: Option<SystemTime>,
}

fn validate_local_path(path: &Path) -> Result<(), LlmError> {
    let text = path.as_os_str().to_string_lossy();
    #[cfg(windows)]
    let local_prefix = matches!(
        path.components().next(),
        Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
    );
    #[cfg(not(windows))]
    let local_prefix = !text.starts_with("//");
    if path.is_absolute() && local_prefix && !text.contains("://") && !text.contains('\0') {
        Ok(())
    } else {
        Err(LlmError::Configuration(
            "select an absolute local GGUF file path".into(),
        ))
    }
}

fn inspect_model(path: &Path) -> Result<ModelFile, LlmError> {
    NativeModelConfig::validate_path(path)?;
    let path = fs::canonicalize(path).map_err(|_| LlmError::InvalidModel)?;
    validate_local_path(&path)?;
    let metadata = fs::metadata(&path).map_err(|_| LlmError::InvalidModel)?;
    if !metadata.is_file() || metadata.len() < 24 {
        return Err(LlmError::InvalidModel);
    }
    let mut file = File::open(&path).map_err(|_| LlmError::InvalidModel)?;
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic)
        .map_err(|_| LlmError::InvalidModel)?;
    if &magic != b"GGUF" {
        return Err(LlmError::InvalidModel);
    }
    Ok(ModelFile {
        path,
        bytes: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

fn run_worker<B: EngineBackend>(
    backend: B,
    queue: mpsc::Receiver<Work>,
    idle_timeout: Duration,
    gate: NativeLoadGate,
) {
    let mut cached = None;
    loop {
        let work = match if cached.is_some() {
            queue.recv_timeout(idle_timeout)
        } else {
            queue
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } {
            Ok(work) => work,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                cached = None;
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let result = execute(&backend, &work, &mut cached, &gate).map(|()| None);
        let _ = work.send(result);
    }
}

fn execute<B: EngineBackend>(
    backend: &B,
    work: &Work,
    cached: &mut Option<(ModelFile, B::Model)>,
    gate: &NativeLoadGate,
) -> Result<(), LlmError> {
    work.check_cancel()?;
    let file = inspect_model(&work.config.path)?;
    if let Some(budget) = work.config.memory_budget {
        // The KV cache is model-dependent. This is an early admission estimate.
        let estimate = file
            .bytes
            .saturating_add(256 * 1024 * 1024)
            .saturating_add(work.request.settings.context_window as u64 * 128 * 1024);
        if estimate > budget {
            return Err(LlmError::NativeOutOfMemory);
        }
    }
    if cached.as_ref().is_none_or(|(current, _)| current != &file) {
        drop(cached.take());
        work.report(NativeStage::Loading);
        let _load = loop {
            work.check_cancel()?;
            match gate.0.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(_)) => return Err(LlmError::NativeUnavailable),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let loaded = backend.load(&file.path, &work.cancel);
        work.check_cancel()?;
        *cached = Some((file, loaded?));
    }
    work.check_cancel()?;
    work.report(NativeStage::Generating);
    let (_, model) = cached.as_ref().ok_or(LlmError::NativeUnavailable)?;
    backend.generate(model, work)
}
