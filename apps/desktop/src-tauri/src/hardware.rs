//! Cross-platform hardware detection and hardware-aware model recommendations.
//!
//! All detection is best effort and read-only: platform probes never install or
//! download anything, never request administrator permissions, and never fall
//! back to guessed values. Anything that cannot be read reliably stays `None`
//! (or `Unknown`) so callers can tell "not available" apart from "zero".

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};

/// Bytes in one gibibyte.
const GIB: u64 = 1024 * 1024 * 1024;

/// Runtime/framework overhead reserved on top of weights and context memory.
const RUNTIME_OVERHEAD_BYTES: u64 = 768 * 1024 * 1024;

/// Estimated peak memory reserved per embedded batch item (48 MiB).
const EMBEDDING_BYTES_PER_ITEM: u64 = 48 * 1024 * 1024;

/// Upper bound for a recommended embedding batch size.
pub const MAX_EMBEDDING_BATCH_SIZE: usize = 32;

/// Lower bound for a validated custom context window.
const MIN_CONTEXT_TOKENS: usize = 512;

/// Upper bound for a validated custom context window.
const MAX_CONTEXT_TOKENS: usize = 32_768;

/// Upper bound for a validated custom embedding batch size.
const MAX_CUSTOM_EMBEDDING_BATCH_SIZE: usize = 64;

/// Upper bound for a validated custom GPU layer count.
const MAX_CUSTOM_GPU_LAYERS: u32 = 256;

/// GPU vendor, resolved from platform APIs or hardware identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Unknown,
}

/// A single detected or partially detected GPU.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub vendor: GpuVendor,
    /// Human readable model name when the platform exposes it.
    pub name: Option<String>,
    /// Dedicated VRAM in bytes; `None` whenever it is unknown or unreliable.
    pub vram_bytes: Option<u64>,
    /// True when the GPU shares system memory (for example Apple Silicon).
    pub unified_memory: bool,
    /// Read-only probe that produced this entry.
    pub source: String,
}

/// CPU information.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub architecture: String,
    pub brand: Option<String>,
    pub logical_cores: Option<usize>,
    pub physical_cores: Option<usize>,
}

/// System memory information.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
}

/// Storage information for the volume that holds the application data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
}

/// Detected hardware snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub cpu: CpuInfo,
    pub memory: MemoryInfo,
    pub disk: DiskInfo,
    pub gpus: Vec<GpuInfo>,
    /// Non-fatal probe messages; never contain credentials or user paths.
    pub detection_notes: Vec<String>,
}

/// How a quantized model can be mapped onto the detected hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelFit {
    /// Weights and context fit inside detected VRAM.
    Gpu,
    /// Only part of the model fits in VRAM; the remainder needs system memory.
    Hybrid,
    /// The model fits in usable system memory without GPU acceleration.
    CpuOnly,
    /// Detected resources are below the estimate for this model.
    Insufficient,
    /// Memory information is missing, so no estimate is possible.
    Unknown,
}

/// Inference path the detected hardware can realistically use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccelerationMode {
    Cpu,
    Gpu,
    Hybrid,
    /// A GPU exists but VRAM could not be read, so acceleration is unproven.
    Unknown,
}

/// Named performance profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PerformanceProfile {
    Economy,
    Balanced,
    Performance,
    Custom,
}

/// Whether the runtime should offload layers to a detected GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuOffloadPolicy {
    Auto,
    Disabled,
    Maximum,
}

/// Optional overrides used with [`PerformanceProfile::Custom`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomPerformanceTuning {
    pub context_tokens: Option<usize>,
    pub embedding_batch_size: Option<usize>,
    pub gpu_layers: Option<u32>,
}

impl CustomPerformanceTuning {
    /// Reject out-of-range IPC input instead of silently clamping it.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(context) = self.context_tokens
            && !(MIN_CONTEXT_TOKENS..=MAX_CONTEXT_TOKENS).contains(&context)
        {
            return Err(format!(
                "custom context window must be between {MIN_CONTEXT_TOKENS} and {MAX_CONTEXT_TOKENS} tokens"
            ));
        }
        if let Some(batch) = self.embedding_batch_size
            && !(1..=MAX_CUSTOM_EMBEDDING_BATCH_SIZE).contains(&batch)
        {
            return Err(format!(
                "custom embedding batch size must be between 1 and {MAX_CUSTOM_EMBEDDING_BATCH_SIZE}"
            ));
        }
        if let Some(layers) = self.gpu_layers
            && layers > MAX_CUSTOM_GPU_LAYERS
        {
            return Err(format!(
                "custom GPU layer count must not exceed {MAX_CUSTOM_GPU_LAYERS}"
            ));
        }
        Ok(())
    }
}

/// Resolved tuning values for a [`PerformanceProfile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceTuning {
    pub profile: PerformanceProfile,
    pub context_tokens: usize,
    pub embedding_batch_size: usize,
    /// Share of system memory kept free for the OS and other applications.
    pub memory_reserve_percent: u8,
    pub gpu_offload: GpuOffloadPolicy,
    /// Explicit GPU layer override; `None` derives the count from the budget.
    pub gpu_layers: Option<u32>,
}

impl PerformanceProfile {
    /// Stable identifier used when persisting the profile in settings.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Economy => "economy",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::Custom => "custom",
        }
    }

    /// Parse a profile name coming from IPC or settings.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "economy" => Ok(Self::Economy),
            "balanced" => Ok(Self::Balanced),
            "performance" => Ok(Self::Performance),
            "custom" => Ok(Self::Custom),
            _ => Err(
                "performance profile must be economy, balanced, performance, or custom".to_owned(),
            ),
        }
    }

    /// Resolve tuning values, applying validated custom overrides.
    pub fn tuning(
        self,
        custom: Option<CustomPerformanceTuning>,
    ) -> Result<PerformanceTuning, String> {
        let tuning = match self {
            Self::Economy => PerformanceTuning {
                profile: Self::Economy,
                context_tokens: 2_048,
                embedding_batch_size: 4,
                memory_reserve_percent: 35,
                gpu_offload: GpuOffloadPolicy::Auto,
                gpu_layers: None,
            },
            Self::Balanced => PerformanceTuning {
                profile: Self::Balanced,
                context_tokens: 4_096,
                embedding_batch_size: 8,
                memory_reserve_percent: 25,
                gpu_offload: GpuOffloadPolicy::Auto,
                gpu_layers: None,
            },
            Self::Performance => PerformanceTuning {
                profile: Self::Performance,
                context_tokens: 8_192,
                embedding_batch_size: 16,
                memory_reserve_percent: 15,
                gpu_offload: GpuOffloadPolicy::Maximum,
                gpu_layers: None,
            },
            Self::Custom => {
                let custom = custom.unwrap_or_default();
                custom.validate()?;
                PerformanceTuning {
                    profile: Self::Custom,
                    context_tokens: custom.context_tokens.unwrap_or(4_096),
                    embedding_batch_size: custom.embedding_batch_size.unwrap_or(8),
                    memory_reserve_percent: 25,
                    gpu_offload: GpuOffloadPolicy::Auto,
                    gpu_layers: custom.gpu_layers,
                }
            }
        };
        Ok(tuning)
    }
}

/// A quantized generation model the application can recommend.
#[derive(Clone, Copy, Debug)]
struct ModelCatalogEntry {
    id: &'static str,
    display_name: &'static str,
    parameter_size: &'static str,
    quantization: &'static str,
    layer_count: u32,
    /// Approximate quantized weight size (Q4_K_M).
    weight_bytes: u64,
    /// Approximate KV cache growth per 1 000 context tokens.
    kv_cache_bytes_per_1k_tokens: u64,
    /// Practical minimum total memory reported by the model library.
    minimum_total_memory_bytes: u64,
}

const MODEL_CATALOG: [ModelCatalogEntry; 3] = [
    ModelCatalogEntry {
        id: "qwen3:1.7b",
        display_name: "Qwen3 1.7B",
        parameter_size: "1.7B",
        quantization: "Q4_K_M",
        layer_count: 28,
        weight_bytes: 1_400_000_000,
        kv_cache_bytes_per_1k_tokens: 96 * 1024 * 1024,
        minimum_total_memory_bytes: 4 * GIB,
    },
    ModelCatalogEntry {
        id: "qwen3:4b",
        display_name: "Qwen3 4B",
        parameter_size: "4B",
        quantization: "Q4_K_M",
        layer_count: 36,
        weight_bytes: 2_600_000_000,
        kv_cache_bytes_per_1k_tokens: 128 * 1024 * 1024,
        minimum_total_memory_bytes: 8 * GIB,
    },
    ModelCatalogEntry {
        id: "qwen3:8b",
        display_name: "Qwen3 8B",
        parameter_size: "8B",
        quantization: "Q4_K_M",
        layer_count: 36,
        weight_bytes: 5_200_000_000,
        kv_cache_bytes_per_1k_tokens: 144 * 1024 * 1024,
        minimum_total_memory_bytes: 16 * GIB,
    },
];

/// Per-model recommendation derived from the detected hardware.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRecommendation {
    pub id: String,
    pub display_name: String,
    pub parameter_size: String,
    pub quantization: String,
    pub estimated_weight_bytes: u64,
    pub estimated_context_bytes: u64,
    pub estimated_total_bytes: u64,
    pub minimum_total_memory_bytes: u64,
    pub fit: ModelFit,
    /// Suggested GPU layers; only present when VRAM capacity is known.
    pub estimated_gpu_layers: Option<u32>,
    pub recommended: bool,
    pub reasons: Vec<String>,
}

/// Hardware snapshot plus profile-driven recommendations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareRecommendations {
    pub hardware: HardwareProfile,
    pub tuning: PerformanceTuning,
    pub acceleration: AccelerationMode,
    /// True when a GPU was detected together with usable capacity information.
    pub gpu_acceleration_available: bool,
    /// Always false: detection cannot promise working GPU acceleration.
    pub gpu_acceleration_guaranteed: bool,
    pub usable_memory_bytes: Option<u64>,
    pub usable_vram_bytes: Option<u64>,
    pub unified_memory: bool,
    pub recommended_embedding_batch_size: usize,
    pub models: Vec<ModelRecommendation>,
    pub recommended_model_id: Option<String>,
    pub notes: Vec<String>,
}

/// Memory budget derived from a hardware profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemoryBudget {
    usable_memory_bytes: Option<u64>,
    usable_vram_bytes: Option<u64>,
    unified_memory: bool,
}

impl MemoryBudget {
    fn detect(profile: &HardwareProfile, tuning: PerformanceTuning) -> Self {
        let memory_source = profile
            .memory
            .available_bytes
            .filter(|bytes| *bytes > 0)
            .or(profile.memory.total_bytes.filter(|bytes| *bytes > 0));
        let usable_memory_bytes = memory_source.map(|bytes| {
            let reserve = u64::from(tuning.memory_reserve_percent).min(80);
            bytes.saturating_sub(bytes.saturating_mul(reserve) / 100)
        });

        let unified_memory = profile.gpus.iter().any(|gpu| gpu.unified_memory);
        let dedicated_vram = profile
            .gpus
            .iter()
            .filter(|gpu| !gpu.unified_memory)
            .filter_map(|gpu| gpu.vram_bytes)
            .max();
        let usable_vram_bytes = match tuning.gpu_offload {
            GpuOffloadPolicy::Disabled => None,
            GpuOffloadPolicy::Auto | GpuOffloadPolicy::Maximum => {
                dedicated_vram.map(|bytes| bytes.saturating_sub(bytes / 10))
            }
        };

        Self {
            usable_memory_bytes,
            usable_vram_bytes,
            unified_memory: unified_memory && tuning.gpu_offload != GpuOffloadPolicy::Disabled,
        }
    }
}

/// Estimated context and total memory needed to serve one model.
fn estimate_model_memory(entry: &ModelCatalogEntry, context_tokens: usize) -> (u64, u64) {
    let context_bytes = entry
        .kv_cache_bytes_per_1k_tokens
        .saturating_mul(context_tokens as u64)
        / 1_000;
    let total = entry
        .weight_bytes
        .saturating_add(context_bytes)
        .saturating_add(RUNTIME_OVERHEAD_BYTES);
    (context_bytes, total)
}

/// Fraction of a model that can be offloaded given the VRAM budget.
fn gpu_layer_count(
    entry: &ModelCatalogEntry,
    estimated_total: u64,
    budget: MemoryBudget,
) -> Option<u32> {
    if entry.layer_count == 0 {
        return None;
    }
    let capacity = match (budget.usable_vram_bytes, budget.unified_memory) {
        (Some(vram), _) => vram,
        (None, true) => budget.usable_memory_bytes?,
        (None, false) => return None,
    };
    if estimated_total == 0 {
        return None;
    }
    let fitted =
        (u128::from(capacity) * u128::from(entry.layer_count)) / u128::from(estimated_total);
    Some(
        u32::try_from(fitted)
            .unwrap_or(entry.layer_count)
            .min(entry.layer_count),
    )
}

/// Classify how a model maps onto the detected hardware.
fn classify_fit(entry: &ModelCatalogEntry, estimated_total: u64, budget: MemoryBudget) -> ModelFit {
    let ram = budget.usable_memory_bytes;
    let unified = budget.unified_memory;
    if budget.usable_vram_bytes.is_none() && ram.is_none() {
        return ModelFit::Unknown;
    }

    if unified {
        let Some(ram) = ram else {
            return ModelFit::Unknown;
        };
        return if estimated_total <= ram {
            ModelFit::Gpu
        } else {
            ModelFit::Insufficient
        };
    }

    if let Some(vram) = budget.usable_vram_bytes {
        if estimated_total <= vram {
            return ModelFit::Gpu;
        }
        let minimum_offload = entry.weight_bytes / 4;
        let remainder = estimated_total.saturating_sub(vram);
        if vram >= minimum_offload && ram.is_some_and(|ram| remainder <= ram) {
            return ModelFit::Hybrid;
        }
    }

    match ram {
        Some(ram) if estimated_total <= ram => ModelFit::CpuOnly,
        Some(_) => ModelFit::Insufficient,
        None => ModelFit::Unknown,
    }
}

/// Rank used to pick the most useful fitting model.
fn fit_priority(fit: ModelFit) -> u8 {
    match fit {
        ModelFit::Gpu => 3,
        ModelFit::Hybrid => 2,
        ModelFit::CpuOnly => 1,
        ModelFit::Insufficient | ModelFit::Unknown => 0,
    }
}

/// Recommend an embedding batch size from the profile preset and memory budget.
fn embedding_batch_size(tuning: PerformanceTuning, budget: MemoryBudget) -> usize {
    match budget.usable_memory_bytes {
        Some(usable) => {
            let memory_bound = usize::try_from(usable / EMBEDDING_BYTES_PER_ITEM)
                .unwrap_or(MAX_EMBEDDING_BATCH_SIZE)
                .max(1);
            tuning
                .embedding_batch_size
                .clamp(1, memory_bound.min(MAX_EMBEDDING_BATCH_SIZE))
        }
        // Without a memory reading stay conservative instead of assuming headroom.
        None => tuning.embedding_batch_size.clamp(1, 4),
    }
}

/// Build hardware-aware recommendations for a detected profile.
pub fn recommend(
    hardware: &HardwareProfile,
    profile: PerformanceProfile,
    custom: Option<CustomPerformanceTuning>,
) -> Result<HardwareRecommendations, String> {
    let tuning = profile.tuning(custom)?;
    let budget = MemoryBudget::detect(hardware, tuning);
    let mut notes = hardware.detection_notes.clone();

    if budget.usable_memory_bytes.is_none() {
        notes.push("system memory could not be read; model fit stays unknown".to_owned());
    }
    if hardware.gpus.is_empty() {
        notes.push("no GPU was detected; recommendations assume CPU inference".to_owned());
    } else if budget.usable_vram_bytes.is_none() && !budget.unified_memory {
        notes.push(
            "GPU video memory could not be read reliably; acceleration is not assumed".to_owned(),
        );
    }
    if budget.unified_memory {
        notes.push(
            "GPU memory is shared with the system; offload depends on the runtime backend"
                .to_owned(),
        );
    }

    let mut models = Vec::with_capacity(MODEL_CATALOG.len());
    for entry in MODEL_CATALOG.iter() {
        let (context_bytes, total_bytes) = estimate_model_memory(entry, tuning.context_tokens);
        let fit = classify_fit(entry, total_bytes, budget);
        let mut reasons = Vec::with_capacity(3);
        reasons.push(format!(
            "needs about {} GiB including {} tokens of context",
            total_bytes / GIB,
            tuning.context_tokens
        ));
        match fit {
            ModelFit::Gpu => reasons.push("fits in detected GPU memory".to_owned()),
            ModelFit::Hybrid => reasons.push("partially fits in GPU memory".to_owned()),
            ModelFit::CpuOnly => reasons.push("fits in usable system memory".to_owned()),
            ModelFit::Insufficient => reasons.push("exceeds detected usable memory".to_owned()),
            ModelFit::Unknown => reasons.push("memory information is unavailable".to_owned()),
        }
        if let Some(total) = hardware.memory.total_bytes
            && total < entry.minimum_total_memory_bytes
        {
            reasons.push(format!(
                "below the {} GiB guidance from the model library",
                entry.minimum_total_memory_bytes / GIB
            ));
        }
        let estimated_gpu_layers = match fit {
            ModelFit::Gpu | ModelFit::Hybrid => tuning
                .gpu_layers
                .or_else(|| gpu_layer_count(entry, total_bytes, budget)),
            ModelFit::CpuOnly | ModelFit::Insufficient | ModelFit::Unknown => None,
        };
        models.push(ModelRecommendation {
            id: entry.id.to_owned(),
            display_name: entry.display_name.to_owned(),
            parameter_size: entry.parameter_size.to_owned(),
            quantization: entry.quantization.to_owned(),
            estimated_weight_bytes: entry.weight_bytes,
            estimated_context_bytes: context_bytes,
            estimated_total_bytes: total_bytes,
            minimum_total_memory_bytes: entry.minimum_total_memory_bytes,
            fit,
            estimated_gpu_layers,
            recommended: false,
            reasons,
        });
    }

    // Pick the largest model with the strongest fit (GPU > hybrid > CPU only).
    let best = models
        .iter()
        .enumerate()
        .filter(|(_, model)| fit_priority(model.fit) > 0)
        .max_by_key(|(_, model)| (fit_priority(model.fit), model.estimated_weight_bytes))
        .map(|(index, _)| index);
    let recommended_model_id = best.map(|index| {
        models[index].recommended = true;
        models[index].id.clone()
    });

    let acceleration = if models.iter().any(|model| model.fit == ModelFit::Gpu) {
        AccelerationMode::Gpu
    } else if models.iter().any(|model| model.fit == ModelFit::Hybrid) {
        AccelerationMode::Hybrid
    } else if !hardware.gpus.is_empty() && budget.usable_vram_bytes.is_none() {
        AccelerationMode::Unknown
    } else {
        AccelerationMode::Cpu
    };

    let gpu_acceleration_available = !matches!(
        acceleration,
        AccelerationMode::Cpu | AccelerationMode::Unknown
    );

    Ok(HardwareRecommendations {
        hardware: hardware.clone(),
        tuning,
        acceleration,
        gpu_acceleration_available,
        gpu_acceleration_guaranteed: false,
        usable_memory_bytes: budget.usable_memory_bytes,
        usable_vram_bytes: budget.usable_vram_bytes,
        unified_memory: budget.unified_memory,
        recommended_embedding_batch_size: embedding_batch_size(tuning, budget),
        models,
        recommended_model_id,
        notes,
    })
}

/// Embedding batch size applied when hardware detection yields no usable value.
///
/// This matches the indexer's own default so a failed probe never changes
/// behaviour.
pub const DEFAULT_EMBEDDING_BATCH_SIZE: usize = 16;

/// Resolve the memory-budgeted embedding batch size for a detected profile.
pub fn embedding_batch_size_for(
    hardware: &HardwareProfile,
    profile: PerformanceProfile,
) -> Result<usize, String> {
    let recommendations = recommend(hardware, profile, None)?;
    Ok(recommendations
        .recommended_embedding_batch_size
        .clamp(1, MAX_EMBEDDING_BATCH_SIZE))
}

/// Detect hardware once and resolve the batch size for a saved profile.
///
/// Custom overrides are honoured for the custom profile. Any detection or
/// validation failure falls back to [`DEFAULT_EMBEDDING_BATCH_SIZE`] so a bad
/// probe never blocks embedding work.
pub fn embedding_batch_size_for_profile(
    data_dir: &Path,
    profile: PerformanceProfile,
    custom: Option<CustomPerformanceTuning>,
) -> usize {
    let hardware = detect(data_dir);
    let resolved = match custom {
        None => embedding_batch_size_for(&hardware, profile),
        Some(custom) => recommend(&hardware, profile, Some(custom))
            .map(|recommendations| recommendations.recommended_embedding_batch_size),
    };
    resolved
        .map(|batch_size| batch_size.clamp(1, MAX_EMBEDDING_BATCH_SIZE))
        .unwrap_or(DEFAULT_EMBEDDING_BATCH_SIZE)
}

/// Total and available space of the volume that holds `data_dir`.
pub fn data_volume_space(data_dir: &Path) -> (Option<u64>, Option<u64>) {
    let disks = Disks::new_with_refreshed_list();
    let disk = disks
        .list()
        .iter()
        .filter(|disk| data_dir.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().components().count());
    match disk {
        Some(disk) => (
            Some(disk.total_space()).filter(|bytes| *bytes > 0),
            Some(disk.available_space()).filter(|bytes| *bytes > 0),
        ),
        None => (None, None),
    }
}

fn detect_cpu(system: &System) -> CpuInfo {
    let brand = system
        .cpus()
        .first()
        .map(|cpu| cpu.brand().trim().to_owned())
        .filter(|brand| !brand.is_empty());
    let logical_cores = std::thread::available_parallelism()
        .map(usize::from)
        .ok()
        .or_else(|| Some(system.cpus().len()).filter(|count| *count > 0));
    CpuInfo {
        architecture: System::cpu_arch(),
        brand,
        logical_cores,
        physical_cores: System::physical_core_count().filter(|count| *count > 0),
    }
}

fn detect_memory(system: &System) -> MemoryInfo {
    MemoryInfo {
        total_bytes: Some(system.total_memory()).filter(|bytes| *bytes > 0),
        available_bytes: Some(system.available_memory()).filter(|bytes| *bytes > 0),
    }
}

pub(crate) fn native_cpu_limits(
    profile: PerformanceProfile,
    custom: Option<CustomPerformanceTuning>,
    threads: Option<usize>,
) -> Result<(usize, Option<u64>), String> {
    let mut system = System::new();
    system.refresh_memory();
    let cpu = detect_cpu(&system);
    let logical = cpu.logical_cores.unwrap_or(1);
    let physical = cpu.physical_cores.unwrap_or(logical).min(logical);
    let automatic = match profile {
        PerformanceProfile::Economy => physical.div_ceil(2),
        PerformanceProfile::Performance => logical,
        PerformanceProfile::Balanced | PerformanceProfile::Custom => physical,
    };
    let reserve = u64::from(profile.tuning(custom)?.memory_reserve_percent);
    let memory = detect_memory(&system);
    let budget = memory
        .total_bytes
        .map(|total| total.saturating_sub(total / 100 * reserve));
    Ok((
        threads.unwrap_or(automatic).min(logical).clamp(1, 256),
        budget,
    ))
}

/// Record a non-fatal probe message exactly once.
fn push_probe_note(notes: &mut Vec<String>, message: &str) {
    if !notes.iter().any(|note| note == message) {
        notes.push(message.to_owned());
    }
}

/// Read a single trimmed value from a sysfs-style file.
#[cfg(target_os = "linux")]
fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Map a Linux PCI vendor identifier to a GPU vendor.
#[cfg(target_os = "linux")]
fn vendor_from_pci_id(vendor: &str) -> GpuVendor {
    match vendor.trim().to_ascii_lowercase().as_str() {
        "0x10de" => GpuVendor::Nvidia,
        "0x1002" => GpuVendor::Amd,
        "0x8086" => GpuVendor::Intel,
        _ => GpuVendor::Unknown,
    }
}

/// Parse one `nvidia-smi --query-gpu=name,memory.total` CSV row.
#[cfg(target_os = "linux")]
fn parse_nvidia_smi_row(row: &str) -> Option<GpuInfo> {
    let (name, memory) = row.split_once(',')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let vram_bytes = memory
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|mib| *mib > 0)
        .map(|mib| mib.saturating_mul(1024 * 1024));
    Some(GpuInfo {
        vendor: GpuVendor::Nvidia,
        name: Some(name.to_owned()),
        vram_bytes,
        unified_memory: false,
        source: "nvidia-smi".to_owned(),
    })
}

#[cfg(target_os = "linux")]
fn detect_gpus(notes: &mut Vec<String>) -> Vec<GpuInfo> {
    let mut gpus = Vec::new();
    match Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        Ok(output) if output.status.success() => {
            gpus.extend(
                String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .filter_map(parse_nvidia_smi_row),
            );
        }
        Ok(_) => push_probe_note(notes, "nvidia-smi is present but returned no GPU data"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => push_probe_note(notes, "nvidia-smi could not be executed"),
    }

    // AMD (amdgpu) and Intel expose PCI identity and VRAM through sysfs.
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let card = entry.file_name().to_string_lossy().to_string();
            if !card.starts_with("card") || card.contains('-') {
                continue;
            }
            let device = entry.path().join("device");
            let Some(vendor_id) = read_trimmed(&device.join("vendor")) else {
                continue;
            };
            let vendor = vendor_from_pci_id(&vendor_id);
            if vendor == GpuVendor::Unknown {
                continue;
            }
            if vendor == GpuVendor::Nvidia && !gpus.is_empty() {
                // nvidia-smi already reported this GPU together with its VRAM.
                continue;
            }
            let name = read_trimmed(&device.join("product_name"));
            let vram_bytes = read_trimmed(&device.join("mem_info_vram_total"))
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|bytes| *bytes > 0);
            gpus.push(GpuInfo {
                vendor,
                name,
                unified_memory: vendor == GpuVendor::Intel && vram_bytes.is_none(),
                vram_bytes,
                source: "sysfs".to_owned(),
            });
        }
    }
    if gpus.is_empty() {
        push_probe_note(notes, "no supported GPU probe reported a device");
    }
    gpus
}

#[cfg(target_os = "macos")]
fn detect_gpus(notes: &mut Vec<String>) -> Vec<GpuInfo> {
    if std::env::consts::ARCH != "aarch64" {
        push_probe_note(notes, "GPU detection is limited to Apple Silicon on macOS");
        return Vec::new();
    }
    let name = Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|name| !name.is_empty());
    // Apple Silicon shares memory between CPU and GPU, so dedicated VRAM is
    // unknown and must stay unknown.
    vec![GpuInfo {
        vendor: GpuVendor::Apple,
        name,
        vram_bytes: None,
        unified_memory: true,
        source: "sysctl".to_owned(),
    }]
}

#[cfg(target_os = "windows")]
fn detect_gpus(notes: &mut Vec<String>) -> Vec<GpuInfo> {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object Name,AdapterRAM | ConvertTo-Json -Compress",
        ])
        .output();
    let Ok(output) = output else {
        push_probe_note(notes, "Windows video controller query failed");
        return Vec::new();
    };
    if !output.status.success() {
        push_probe_note(notes, "Windows video controller query returned an error");
        return Vec::new();
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        push_probe_note(notes, "Windows video controller output was not valid JSON");
        return Vec::new();
    };
    let entries = match value {
        serde_json::Value::Array(entries) => entries,
        entry @ serde_json::Value::Object(_) => vec![entry],
        _ => Vec::new(),
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let name = entry
                .get("Name")
                .and_then(|name| name.as_str())?
                .trim()
                .to_owned();
            if name.is_empty() {
                return None;
            }
            let lowercase = name.to_ascii_lowercase();
            let vendor = if lowercase.contains("nvidia") || lowercase.contains("geforce") {
                GpuVendor::Nvidia
            } else if lowercase.contains("amd") || lowercase.contains("radeon") {
                GpuVendor::Amd
            } else if lowercase.contains("intel") {
                GpuVendor::Intel
            } else if lowercase.contains("apple") {
                GpuVendor::Apple
            } else {
                GpuVendor::Unknown
            };
            // Win32_VideoController.AdapterRAM is a 32-bit field, so cards above
            // roughly 3 GiB report wrapped values; keep only plausible readings.
            let vram_bytes = entry
                .get("AdapterRAM")
                .and_then(|ram| ram.as_u64())
                .filter(|ram| *ram >= 64 * 1024 * 1024 && *ram < 3 * GIB);
            Some(GpuInfo {
                vendor,
                name: Some(name),
                vram_bytes,
                unified_memory: false,
                source: "wmi".to_owned(),
            })
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn detect_gpus(notes: &mut Vec<String>) -> Vec<GpuInfo> {
    push_probe_note(notes, "GPU detection is not implemented on this platform");
    Vec::new()
}

/// Detect the current hardware without elevated permissions.
pub fn detect(data_dir: &Path) -> HardwareProfile {
    let mut system = System::new();
    system.refresh_memory();
    system.refresh_cpu_all();

    let mut detection_notes = Vec::new();
    let cpu = detect_cpu(&system);
    let memory = detect_memory(&system);
    let (disk_total, disk_available) = data_volume_space(data_dir);
    if disk_available.is_none() {
        push_probe_note(
            &mut detection_notes,
            "available disk space could not be determined for the data directory",
        );
    }
    let gpus = detect_gpus(&mut detection_notes);

    HardwareProfile {
        cpu,
        memory,
        disk: DiskInfo {
            total_bytes: disk_total,
            available_bytes: disk_available,
        },
        gpus,
        detection_notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(vendor: GpuVendor, vram_bytes: Option<u64>, unified: bool) -> GpuInfo {
        GpuInfo {
            vendor,
            name: Some("mock gpu".to_owned()),
            vram_bytes,
            unified_memory: unified,
            source: "mock".to_owned(),
        }
    }

    fn mock_profile(
        total_bytes: Option<u64>,
        available_bytes: Option<u64>,
        gpus: Vec<GpuInfo>,
    ) -> HardwareProfile {
        HardwareProfile {
            cpu: CpuInfo {
                architecture: "x86_64".to_owned(),
                brand: Some("Mock CPU".to_owned()),
                logical_cores: Some(8),
                physical_cores: Some(4),
            },
            memory: MemoryInfo {
                total_bytes,
                available_bytes,
            },
            disk: DiskInfo {
                total_bytes: Some(512 * GIB),
                available_bytes: Some(256 * GIB),
            },
            gpus,
            detection_notes: Vec::new(),
        }
    }

    fn model<'a>(result: &'a HardwareRecommendations, id: &str) -> &'a ModelRecommendation {
        result
            .models
            .iter()
            .find(|model| model.id == id)
            .expect("model should be catalogued")
    }

    #[test]
    fn cpu_only_profile_stays_on_cpu() {
        let profile = mock_profile(Some(16 * GIB), Some(16 * GIB), Vec::new());
        let result = recommend(&profile, PerformanceProfile::Balanced, None).unwrap();

        assert_eq!(result.acceleration, AccelerationMode::Cpu);
        assert!(!result.gpu_acceleration_available);
        assert!(!result.gpu_acceleration_guaranteed);
        assert_eq!(result.usable_memory_bytes, Some(12 * GIB));
        assert_eq!(result.usable_vram_bytes, None);
        assert_eq!(result.models.len(), 3);
        assert!(
            result
                .models
                .iter()
                .all(|model| model.fit == ModelFit::CpuOnly)
        );
        assert!(
            result
                .models
                .iter()
                .all(|model| model.estimated_gpu_layers.is_none())
        );
        assert_eq!(result.recommended_model_id.as_deref(), Some("qwen3:8b"));
        assert!(
            result
                .notes
                .iter()
                .any(|note| note.contains("no GPU was detected"))
        );
    }

    #[test]
    fn discrete_gpu_selects_the_largest_gpu_fit() {
        let profile = mock_profile(
            Some(32 * GIB),
            Some(32 * GIB),
            vec![gpu(GpuVendor::Nvidia, Some(12 * GIB), false)],
        );
        let result = recommend(&profile, PerformanceProfile::Balanced, None).unwrap();

        assert_eq!(result.acceleration, AccelerationMode::Gpu);
        assert_eq!(result.usable_vram_bytes, Some(12 * GIB - 12 * GIB / 10));
        assert_eq!(model(&result, "qwen3:8b").fit, ModelFit::Gpu);
        assert_eq!(result.recommended_model_id.as_deref(), Some("qwen3:8b"));
        assert_eq!(model(&result, "qwen3:8b").estimated_gpu_layers, Some(36));
        assert!(!result.gpu_acceleration_guaranteed);
    }

    #[test]
    fn small_vram_prefers_the_fully_offloaded_model_and_marks_hybrid() {
        let profile = mock_profile(
            Some(16 * GIB),
            Some(16 * GIB),
            vec![gpu(GpuVendor::Amd, Some(4 * GIB), false)],
        );
        let result = recommend(&profile, PerformanceProfile::Balanced, None).unwrap();

        assert_eq!(result.acceleration, AccelerationMode::Gpu);
        assert_eq!(model(&result, "qwen3:1.7b").fit, ModelFit::Gpu);
        assert_eq!(model(&result, "qwen3:4b").fit, ModelFit::Hybrid);
        assert_eq!(model(&result, "qwen3:8b").fit, ModelFit::Hybrid);
        assert_eq!(result.recommended_model_id.as_deref(), Some("qwen3:1.7b"));
        let hybrid_layers = model(&result, "qwen3:8b").estimated_gpu_layers.unwrap();
        assert!(hybrid_layers > 0 && hybrid_layers < 36);
    }

    #[test]
    fn unified_memory_is_not_added_to_system_memory() {
        let profile = mock_profile(
            Some(16 * GIB),
            Some(16 * GIB),
            vec![gpu(GpuVendor::Apple, None, true)],
        );
        let result = recommend(&profile, PerformanceProfile::Balanced, None).unwrap();

        assert!(result.unified_memory);
        assert_eq!(result.usable_memory_bytes, Some(12 * GIB));
        assert_eq!(result.usable_vram_bytes, None);
        assert_eq!(result.acceleration, AccelerationMode::Gpu);
        assert_eq!(model(&result, "qwen3:8b").fit, ModelFit::Gpu);
        assert_eq!(model(&result, "qwen3:8b").estimated_gpu_layers, Some(36));
        assert!(!result.gpu_acceleration_guaranteed);
        assert!(
            result
                .notes
                .iter()
                .any(|note| note.contains("shared with the system"))
        );
    }

    #[test]
    fn unknown_hardware_stays_unknown() {
        let profile = mock_profile(None, None, vec![gpu(GpuVendor::Intel, None, false)]);
        let result = recommend(&profile, PerformanceProfile::Balanced, None).unwrap();

        assert_eq!(result.usable_memory_bytes, None);
        assert_eq!(result.usable_vram_bytes, None);
        assert!(
            result
                .models
                .iter()
                .all(|model| model.fit == ModelFit::Unknown)
        );
        assert!(
            result
                .models
                .iter()
                .all(|model| model.estimated_gpu_layers.is_none() && !model.recommended)
        );
        assert_eq!(result.recommended_model_id, None);
        // A GPU without VRAM information must not be reported as accelerated.
        assert_eq!(result.acceleration, AccelerationMode::Unknown);
        assert!(!result.gpu_acceleration_available);
        assert_eq!(result.recommended_embedding_batch_size, 4);
    }

    #[test]
    fn performance_profiles_scale_context_and_embedding_batch() {
        let profile = mock_profile(Some(24 * GIB), Some(24 * GIB), Vec::new());

        let economy = recommend(&profile, PerformanceProfile::Economy, None).unwrap();
        let balanced = recommend(&profile, PerformanceProfile::Balanced, None).unwrap();
        let performance = recommend(&profile, PerformanceProfile::Performance, None).unwrap();

        assert_eq!(economy.tuning.context_tokens, 2_048);
        assert_eq!(balanced.tuning.context_tokens, 4_096);
        assert_eq!(performance.tuning.context_tokens, 8_192);
        assert!(economy.tuning.embedding_batch_size < balanced.tuning.embedding_batch_size);
        assert!(balanced.tuning.embedding_batch_size < performance.tuning.embedding_batch_size);
        assert!(economy.tuning.memory_reserve_percent > balanced.tuning.memory_reserve_percent);
        assert!(balanced.tuning.memory_reserve_percent > performance.tuning.memory_reserve_percent);
        // A larger context window raises the memory estimate for every model.
        let economy_estimate = model(&economy, "qwen3:4b").estimated_context_bytes;
        let performance_estimate = model(&performance, "qwen3:4b").estimated_context_bytes;
        assert!(performance_estimate > economy_estimate);
    }

    #[test]
    fn custom_profile_applies_overrides_and_rejects_invalid_values() {
        let profile = mock_profile(Some(16 * GIB), Some(16 * GIB), Vec::new());
        let custom = CustomPerformanceTuning {
            context_tokens: Some(2_048),
            embedding_batch_size: Some(2),
            gpu_layers: Some(12),
        };
        let result = recommend(&profile, PerformanceProfile::Custom, Some(custom)).unwrap();
        assert_eq!(result.tuning.profile, PerformanceProfile::Custom);
        assert_eq!(result.tuning.context_tokens, 2_048);
        assert_eq!(result.tuning.embedding_batch_size, 2);
        assert_eq!(result.tuning.gpu_layers, Some(12));

        let defaults = recommend(&profile, PerformanceProfile::Custom, None).unwrap();
        assert_eq!(defaults.tuning.context_tokens, 4_096);
        assert_eq!(defaults.tuning.embedding_batch_size, 8);

        for invalid in [
            CustomPerformanceTuning {
                context_tokens: Some(128),
                ..Default::default()
            },
            CustomPerformanceTuning {
                embedding_batch_size: Some(0),
                ..Default::default()
            },
            CustomPerformanceTuning {
                gpu_layers: Some(MAX_CUSTOM_GPU_LAYERS + 1),
                ..Default::default()
            },
        ] {
            assert!(invalid.validate().is_err());
            assert!(recommend(&profile, PerformanceProfile::Custom, Some(invalid)).is_err());
        }
        assert!(PerformanceProfile::parse("Performance").is_ok());
        assert!(PerformanceProfile::parse("turbo").is_err());
    }

    #[test]
    fn embedding_batch_size_is_bounded_by_the_memory_budget() {
        let tight = mock_profile(Some(512 * 1024 * 1024), Some(512 * 1024 * 1024), Vec::new());
        let result = recommend(&tight, PerformanceProfile::Performance, None).unwrap();
        let usable = result.usable_memory_bytes.unwrap();
        assert_eq!(
            result.recommended_embedding_batch_size,
            usize::try_from(usable / EMBEDDING_BYTES_PER_ITEM).unwrap()
        );
        assert!(result.recommended_embedding_batch_size < 16);

        let roomy = mock_profile(Some(64 * GIB), Some(64 * GIB), Vec::new());
        let result = recommend(&roomy, PerformanceProfile::Performance, None).unwrap();
        assert_eq!(result.recommended_embedding_batch_size, 16);
    }

    #[test]
    fn disabling_gpu_offload_forces_cpu_estimates() {
        let profile = mock_profile(
            Some(32 * GIB),
            Some(32 * GIB),
            vec![gpu(GpuVendor::Nvidia, Some(12 * GIB), false)],
        );
        let tuning = PerformanceTuning {
            profile: PerformanceProfile::Balanced,
            context_tokens: 4_096,
            embedding_batch_size: 8,
            memory_reserve_percent: 25,
            gpu_offload: GpuOffloadPolicy::Disabled,
            gpu_layers: None,
        };
        let budget = MemoryBudget::detect(&profile, tuning);
        assert_eq!(budget.usable_vram_bytes, None);
        assert!(!budget.unified_memory);
        for entry in MODEL_CATALOG.iter() {
            let (_, total) = estimate_model_memory(entry, tuning.context_tokens);
            assert_eq!(classify_fit(entry, total, budget), ModelFit::CpuOnly);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn nvidia_smi_rows_are_parsed_conservatively() {
        let parsed = parse_nvidia_smi_row("NVIDIA GeForce RTX 3060, 12288").unwrap();
        assert_eq!(parsed.vendor, GpuVendor::Nvidia);
        assert_eq!(parsed.name.as_deref(), Some("NVIDIA GeForce RTX 3060"));
        assert_eq!(parsed.vram_bytes, Some(12_884_901_888));
        assert!(!parsed.unified_memory);

        let unknown_vram = parse_nvidia_smi_row("NVIDIA A100, [N/A]").unwrap();
        assert_eq!(unknown_vram.vram_bytes, None);

        assert!(parse_nvidia_smi_row("").is_none());
        assert!(parse_nvidia_smi_row("only-a-name").is_none());

        assert_eq!(vendor_from_pci_id("0x1002"), GpuVendor::Amd);
        assert_eq!(vendor_from_pci_id("0x8086"), GpuVendor::Intel);
        assert_eq!(vendor_from_pci_id("0x10de"), GpuVendor::Nvidia);
        assert_eq!(vendor_from_pci_id("0x1234"), GpuVendor::Unknown);
    }
}
