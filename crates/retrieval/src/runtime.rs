//! Reusable, hardware-bounded embedding model lifecycle.
//!
//! Loading an ONNX embedding model costs seconds and hundreds of megabytes, so
//! the desktop application keeps one provider per process instead of rebuilding
//! it for every search, chat turn, or import. This module provides that reuse
//! with three guarantees:
//!
//! * single-flight initialization: concurrent callers never load the model twice,
//! * serialized inference: one embedding operation uses the model at a time,
//! * bounded lifetime: an idle model is dropped and can be released explicitly.
//!
//! The cache never downloads model weights; callers pass an existing cache
//! directory and a model that was already downloaded by an explicit request.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::RetrievalError;
use crate::embedding::FastEmbedProvider;
use crate::models::LocalEmbeddingModel;

/// Idle time after which an unused embedding model is released.
pub const DEFAULT_IDLE_RELEASE: Duration = Duration::from_secs(10 * 60);

struct CachedModel<T> {
    key: String,
    value: T,
    last_used: Instant,
    uses: u64,
}

/// A single-entry model cache with single-flight initialization.
pub(crate) struct ModelSlot<T> {
    cached: Mutex<Option<CachedModel<T>>>,
    initializations: AtomicU64,
    idle_release_after: Duration,
}

/// Exclusive, scoped access to the cached model.
///
/// Holding a lease keeps the model resident and serializes inference; the idle
/// timestamp and use count are recorded when the lease is dropped. A held lease
/// blocks [`ModelSlot::release`], so callers must not keep one longer than the
/// work that needs the model.
pub(crate) struct ModelLease<'a, T> {
    slot: MutexGuard<'a, Option<CachedModel<T>>>,
}

impl<T> ModelLease<'_, T> {
    pub(crate) fn model(&mut self) -> &mut T {
        &mut self
            .slot
            .as_mut()
            .expect("leased model must be cached")
            .value
    }
}

impl<T> Drop for ModelLease<'_, T> {
    fn drop(&mut self) {
        if let Some(cached) = self.slot.as_mut() {
            cached.last_used = Instant::now();
            cached.uses = cached.uses.saturating_add(1);
        }
    }
}

impl<T> ModelSlot<T> {
    pub(crate) fn new(idle_release_after: Duration) -> Self {
        Self {
            cached: Mutex::new(None),
            initializations: AtomicU64::new(0),
            idle_release_after,
        }
    }

    /// Load the model when needed and hand out exclusive access to it.
    ///
    /// The lock is held for the whole lease, so initialization is single-flight
    /// and the model is used by one caller at a time.
    pub(crate) fn acquire<E>(
        &self,
        key: &str,
        initialize: impl FnOnce() -> Result<T, E>,
    ) -> Result<ModelLease<'_, T>, E> {
        let mut slot = self
            .cached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let reusable = slot.as_ref().is_some_and(|cached| {
            cached.key == key && cached.last_used.elapsed() < self.idle_release_after
        });
        if !reusable {
            // Dropping the previous entry here releases its memory before the
            // replacement is loaded, so two models are never resident together.
            *slot = None;
            // Only a successful load counts as an initialization; a failed
            // attempt leaves the cache empty and retryable.
            let value = initialize()?;
            self.initializations.fetch_add(1, Ordering::Relaxed);
            *slot = Some(CachedModel {
                key: key.to_owned(),
                value,
                last_used: Instant::now(),
                uses: 0,
            });
        }
        Ok(ModelLease { slot })
    }

    /// Load, reuse, or replace the cached model and run one operation on it.
    pub(crate) fn run<R, E>(
        &self,
        key: &str,
        initialize: impl FnOnce() -> Result<T, E>,
        operation: impl FnOnce(&mut T) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut lease = self.acquire(key, initialize)?;
        let result = operation(lease.model());
        drop(lease);
        result
    }

    /// Drop the cached model and return whether anything was released.
    pub(crate) fn release(&self) -> bool {
        let mut slot = self
            .cached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.take().is_some()
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.cached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    pub(crate) fn initializations(&self) -> u64 {
        self.initializations.load(Ordering::Relaxed)
    }

    pub(crate) fn uses(&self) -> u64 {
        self.cached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map_or(0, |cached| cached.uses)
    }
}

/// Exclusive access to the runtime's resident provider.
///
/// See [`EmbeddingRuntime::acquire`]. Dropping the lease records the use and
/// lets other embedding operations proceed.
pub struct EmbeddingLease<'a> {
    lease: ModelLease<'a, FastEmbedProvider>,
}

impl EmbeddingLease<'_> {
    pub fn provider(&mut self) -> &mut FastEmbedProvider {
        self.lease.model()
    }
}

/// Process-wide reusable embedding provider.
pub struct EmbeddingRuntime {
    slot: ModelSlot<FastEmbedProvider>,
}

impl Default for EmbeddingRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl EmbeddingRuntime {
    pub fn new() -> Self {
        Self::with_idle_release(DEFAULT_IDLE_RELEASE)
    }

    /// Build a runtime that releases its model after `idle_release_after`
    /// without use. A zero duration releases the model after every operation.
    pub fn with_idle_release(idle_release_after: Duration) -> Self {
        Self {
            slot: ModelSlot::new(idle_release_after),
        }
    }

    /// Run `operation` with a loaded provider, reusing the previous model when
    /// it is the same model and has not been idle for too long.
    ///
    /// `batch_size` is applied to the cached provider without reloading it, so
    /// a profile change re-tunes batching instead of re-initializing the model.
    pub fn run<R>(
        &self,
        model: LocalEmbeddingModel,
        cache_dir: &Path,
        batch_size: usize,
        operation: impl FnOnce(&mut FastEmbedProvider) -> Result<R, RetrievalError>,
    ) -> Result<R, RetrievalError> {
        if batch_size == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding batch size must be greater than zero",
            ));
        }
        self.slot.run(
            &model.storage_id(),
            || FastEmbedProvider::open(model, cache_dir, batch_size),
            |provider| {
                provider.set_batch_size(batch_size)?;
                operation(provider)
            },
        )
    }

    /// Take exclusive access to the cached provider for an operation that needs
    /// the model while awaiting other work, such as a retrieval step inside an
    /// async chat turn.
    ///
    /// The lease must be dropped as soon as the embedding work is finished:
    /// while it is held, other embedding operations and [`Self::release`] wait.
    pub fn acquire(
        &self,
        model: LocalEmbeddingModel,
        cache_dir: &Path,
        batch_size: usize,
    ) -> Result<EmbeddingLease<'_>, RetrievalError> {
        if batch_size == 0 {
            return Err(RetrievalError::InvalidInput(
                "embedding batch size must be greater than zero",
            ));
        }
        let mut lease = self.slot.acquire(&model.storage_id(), || {
            FastEmbedProvider::open(model, cache_dir, batch_size)
        })?;
        lease.model().set_batch_size(batch_size)?;
        Ok(EmbeddingLease { lease })
    }

    /// Release the resident model; the next call loads it again.
    ///
    /// Blocks while another thread holds a lease, so the released model is never
    /// the one currently in use.
    pub fn release(&self) -> bool {
        self.slot.release()
    }

    pub fn is_loaded(&self) -> bool {
        self.slot.is_loaded()
    }

    /// Number of model initializations performed by this runtime.
    pub fn initialization_count(&self) -> u64 {
        self.slot.initializations()
    }

    /// Number of operations served by the current cached model.
    pub fn cached_uses(&self) -> u64 {
        self.slot.uses()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn reused_model_is_not_initialized_again() {
        let slot = ModelSlot::new(DEFAULT_IDLE_RELEASE);
        let loads = AtomicU32::new(0);
        for expected in 1..=3 {
            let value = slot
                .run(
                    "model-a",
                    || {
                        loads.fetch_add(1, Ordering::Relaxed);
                        Ok::<_, ()>(String::from("loaded"))
                    },
                    |model| Ok::<_, ()>(model.clone()),
                )
                .expect("operation should succeed");
            assert_eq!(value, "loaded");
            assert_eq!(loads.load(Ordering::Relaxed), 1);
            assert_eq!(slot.uses(), expected);
        }
        assert_eq!(slot.initializations(), 1);
        assert!(slot.is_loaded());
    }

    #[test]
    fn a_different_model_replaces_the_cached_one() {
        let slot = ModelSlot::new(DEFAULT_IDLE_RELEASE);
        let loads = AtomicU32::new(0);
        let load = || {
            loads.fetch_add(1, Ordering::Relaxed);
            Ok::<_, ()>(Vec::<u8>::new())
        };
        slot.run("model-a", load, |_| Ok::<_, ()>(())).unwrap();
        slot.run("model-b", load, |_| Ok::<_, ()>(())).unwrap();
        slot.run("model-b", load, |_| Ok::<_, ()>(())).unwrap();
        assert_eq!(loads.load(Ordering::Relaxed), 2);
        assert_eq!(slot.initializations(), 2);
        assert_eq!(slot.uses(), 2);
    }

    #[test]
    fn zero_idle_timeout_releases_the_model_after_each_use() {
        let slot = ModelSlot::new(Duration::ZERO);
        let loads = AtomicU32::new(0);
        let load = || {
            loads.fetch_add(1, Ordering::Relaxed);
            Ok::<_, ()>(())
        };
        slot.run("model-a", load, |_| Ok::<_, ()>(())).unwrap();
        slot.run("model-a", load, |_| Ok::<_, ()>(())).unwrap();
        assert_eq!(loads.load(Ordering::Relaxed), 2);
        assert_eq!(slot.uses(), 1);
    }

    #[test]
    fn failed_initialization_does_not_add_a_cached_model() {
        let slot = ModelSlot::new(DEFAULT_IDLE_RELEASE);
        let result = slot.run(
            "model-a",
            || Err::<(), &str>("missing model files"),
            |_| Ok::<_, &str>(()),
        );
        assert_eq!(result, Err("missing model files"));
        assert!(!slot.is_loaded());
    }

    #[test]
    fn release_drops_the_cached_model() {
        let slot = ModelSlot::new(DEFAULT_IDLE_RELEASE);
        slot.run("model-a", || Ok::<_, ()>(()), |_| Ok::<_, ()>(()))
            .unwrap();
        assert!(slot.release());
        assert!(!slot.is_loaded());
        assert!(!slot.release());
    }

    #[test]
    fn concurrent_callers_initialize_the_model_once() {
        let slot = ModelSlot::new(DEFAULT_IDLE_RELEASE);
        let loads = AtomicU32::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let value = slot
                        .run(
                            "model-a",
                            || {
                                loads.fetch_add(1, Ordering::Relaxed);
                                std::thread::sleep(Duration::from_millis(20));
                                Ok::<_, ()>(7_u32)
                            },
                            |model| Ok::<_, ()>(*model + 1),
                        )
                        .expect("concurrent operation should succeed");
                    assert_eq!(value, 8);
                });
            }
        });
        assert_eq!(loads.load(Ordering::Relaxed), 1);
        assert_eq!(slot.initializations(), 1);
        assert_eq!(slot.uses(), 8);
    }

    #[test]
    fn lease_keeps_the_model_resident_and_records_the_use_on_drop() {
        let slot = ModelSlot::new(DEFAULT_IDLE_RELEASE);
        let loads = AtomicU32::new(0);
        {
            let mut lease = slot
                .acquire("model-a", || {
                    loads.fetch_add(1, Ordering::Relaxed);
                    Ok::<_, ()>(5_u32)
                })
                .expect("lease should be granted");
            *lease.model() += 1;
        }
        assert_eq!(slot.uses(), 1);
        let value = slot
            .run(
                "model-a",
                || {
                    loads.fetch_add(1, Ordering::Relaxed);
                    Ok::<_, ()>(0_u32)
                },
                |model| Ok::<_, ()>(*model),
            )
            .expect("same model should be reused");
        assert_eq!(value, 6);
        assert_eq!(loads.load(Ordering::Relaxed), 1);
        assert_eq!(slot.initializations(), 1);
        assert_eq!(slot.uses(), 2);
    }

    #[test]
    fn embedding_runtime_rejects_zero_batch_size_before_loading() {
        let runtime = EmbeddingRuntime::new();
        let result = runtime.run(
            LocalEmbeddingModel::MultilingualE5Small,
            std::path::Path::new("/nonexistent"),
            0,
            |_| Ok(()),
        );
        assert!(matches!(result, Err(RetrievalError::InvalidInput(_))));
        assert_eq!(runtime.initialization_count(), 0);
    }
}
