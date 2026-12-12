use std::num::NonZeroU32;
use std::path::Path;
use std::sync::OnceLock;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel, params::LlamaModelParams};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

use super::{CancellationToken, EngineBackend, GenerationRequest, LlmError, OutputDecoder, Work};

pub(super) struct CpuBackend;

// llama.cpp initializes its backend once per process. Request, model and context
// state are owned by the individual engines.
fn backend() -> Result<&'static LlamaBackend, LlmError> {
    static BACKEND: OnceLock<Result<LlamaBackend, llama_cpp_2::LlamaCppError>> = OnceLock::new();
    BACKEND
        .get_or_init(|| {
            let mut backend = LlamaBackend::init()?;
            backend.void_logs();
            Ok(backend)
        })
        .as_ref()
        .map_err(|_| LlmError::NativeUnavailable)
}

impl EngineBackend for CpuBackend {
    type Model = LlamaModel;

    fn load(&self, path: &Path, cancellation: &CancellationToken) -> Result<LlamaModel, LlmError> {
        let cancellation = cancellation.clone();
        let params = LlamaModelParams::default()
            .with_n_gpu_layers(0)
            .with_progress_callback(move |_| !cancellation.is_cancelled());
        LlamaModel::load_from_file(backend()?, path, &params).map_err(|_| LlmError::InvalidModel)
    }

    fn generate(&self, model: &LlamaModel, work: &Work) -> Result<(), LlmError> {
        let settings = &work.request.settings;
        let tokens = chat_tokens(model, &work.request, work.config.thinking)?;
        let capacity = settings.context_window.min(model.n_ctx_train() as usize);
        if tokens.is_empty() || tokens.len().saturating_add(settings.max_output_tokens) > capacity {
            return Err(LlmError::Configuration("prompt and output exceed the native model context; reduce retrieval or output limits".into()));
        }
        const BATCH: usize = 128;
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(capacity as u32))
            .with_n_batch(BATCH as u32)
            .with_n_ubatch(BATCH as u32)
            .with_n_threads(work.config.threads)
            .with_n_threads_batch(work.config.threads)
            .with_offload_kqv(false)
            .with_op_offload(false);
        let mut context = model
            .new_context(backend()?, params)
            .map_err(|_| LlmError::NativeOutOfMemory)?;
        let mut batch = LlamaBatch::new(BATCH, 1);
        let mut position = 0;
        for chunk in tokens.chunks(BATCH) {
            work.check_cancel()?;
            batch.clear();
            for &token in chunk {
                position += 1;
                batch
                    .add(token, position - 1, &[0], position as usize == tokens.len())
                    .map_err(|_| LlmError::NativeUnavailable)?;
            }
            context
                .decode(&mut batch)
                .map_err(|_| LlmError::NativeDecode)?;
        }
        let mut sampler = if settings.temperature == 0.0 {
            LlamaSampler::greedy()
        } else {
            LlamaSampler::chain_simple([
                LlamaSampler::top_k(20),
                LlamaSampler::top_p(if work.config.thinking { 0.95 } else { 0.8 }, 1),
                LlamaSampler::temp(settings.temperature),
                LlamaSampler::dist(u32::MAX),
            ])
        };
        let vocab = model.vocab();
        let mut decoder = OutputDecoder::default();
        for index in 0..settings.max_output_tokens {
            work.check_cancel()?;
            let token = sampler.sample(&context, -1);
            sampler.accept(token);
            if vocab.is_eog(token) {
                break;
            }
            let piece = vocab.token_to_piece(token, true, None);
            work.write(decoder.push(&piece))?;
            if index + 1 == settings.max_output_tokens {
                break;
            }
            batch.clear();
            batch
                .add(token, position, &[0], true)
                .map_err(|_| LlmError::NativeUnavailable)?;
            position += 1;
            context
                .decode(&mut batch)
                .map_err(|_| LlmError::NativeDecode)?;
        }
        work.write(decoder.finish())
    }
}

fn chat_tokens(
    model: &LlamaModel,
    request: &GenerationRequest,
    thinking: bool,
) -> Result<Vec<LlamaToken>, LlmError> {
    let template = model
        .chat_template(None)
        .map_err(|_| LlmError::UnsupportedChatTemplate)?;
    let vocab = model.vocab();
    let arch = model
        .meta_val_str("general.architecture")
        .unwrap_or_default();
    let template_text = template
        .to_str()
        .map_err(|_| LlmError::UnsupportedChatTemplate)?;
    if matches!(arch.as_str(), "qwen3" | "qwen3moe") && template_text.contains("<|im_start|>") {
        let hybrid = template_text.contains("enable_thinking");
        let suffix = qwen_suffix(hybrid, thinking)?;
        // Parse special tokens only in the trusted ChatML delimiters.
        let mut tokens = vocab.tokenize(b"<|im_start|>system\n", true, true);
        tokens.extend(vocab.tokenize(request.system_prompt.trim().as_bytes(), false, false));
        tokens.extend(vocab.tokenize(b"<|im_end|>\n<|im_start|>user\n", false, true));
        tokens.extend(vocab.tokenize(request.user_prompt.as_bytes(), false, false));
        tokens.extend(vocab.tokenize(b"<|im_end|>\n<|im_start|>assistant\n", false, true));
        tokens.extend(vocab.tokenize(suffix.as_bytes(), false, true));
        return Ok(tokens);
    }
    if thinking {
        return Err(LlmError::UnsupportedChatTemplate);
    }
    let messages = [
        LlamaChatMessage::new("system".to_owned(), request.system_prompt.clone()),
        LlamaChatMessage::new("user".to_owned(), request.user_prompt.clone()),
    ]
    .into_iter()
    .collect::<Result<Vec<_>, _>>()
    .map_err(|_| LlmError::UnsupportedChatTemplate)?;
    let text = model
        .apply_chat_template(&template, &messages, true)
        .map_err(|_| LlmError::UnsupportedChatTemplate)?;
    Ok(vocab.tokenize(text.as_bytes(), true, true))
}

pub(super) fn qwen_suffix(hybrid: bool, thinking: bool) -> Result<&'static str, LlmError> {
    match (hybrid, thinking) {
        (true, false) => Ok("<think>\n\n</think>\n\n"),
        (false, true) => Err(LlmError::UnsupportedChatTemplate),
        _ => Ok(""),
    }
}
