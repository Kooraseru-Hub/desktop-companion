//! Bounded CPU lookahead prediction cache and read-only validation carrier.
//!
//! Speculative entries are strictly generation-tagged and capped to 150-300 ms
//! and 16 MiB per performance. Any asset/settings generation mismatch or
//! discontinuity event discards speculative entries without disturbing
//! committed state or leaking future data.

use companion_physics::{ActorId, ColliderCapsule, ValidationReport, validate_scene};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};

pub(crate) const MIN_LOOKAHEAD_SECONDS: f32 = 0.15;
pub(crate) const MAX_LOOKAHEAD_SECONDS: f32 = 0.30;
pub(crate) const DEFAULT_LOOKAHEAD_SECONDS: f32 = 0.20;
pub(crate) const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
#[allow(dead_code)]
pub(crate) const MAX_REFINEMENTS_PER_ISLAND: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PredictionGeneration {
    pub(crate) asset_generation: u64,
    pub(crate) settings_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PredictionKey {
    pub(crate) actor_id: ActorId,
    pub(crate) tick: u64,
    pub(crate) generation: PredictionGeneration,
}

#[derive(Clone, Debug)]
pub(crate) struct PredictionFrame {
    pub(crate) key: PredictionKey,
    pub(crate) payload_bytes: usize,
    pub(crate) validation: ValidationReport,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PredictionStats {
    pub(crate) buffered_frames: usize,
    pub(crate) bytes_used: usize,
    pub(crate) hits: u64,
    pub(crate) misses: u64,
    pub(crate) generation_discards: u64,
    pub(crate) evictions: u64,
}

#[derive(Debug)]
pub(crate) struct BoundedPredictionCache {
    lookahead_seconds: f32,
    max_bytes: usize,
    active_generation: PredictionGeneration,
    entries: VecDeque<PredictionFrame>,
    stats: PredictionStats,
}

impl BoundedPredictionCache {
    pub(crate) fn new(
        lookahead_seconds: f32,
        max_bytes: usize,
        generation: PredictionGeneration,
    ) -> Self {
        let clamped_lookahead = if lookahead_seconds.is_finite() {
            lookahead_seconds.clamp(MIN_LOOKAHEAD_SECONDS, MAX_LOOKAHEAD_SECONDS)
        } else {
            DEFAULT_LOOKAHEAD_SECONDS
        };
        Self {
            lookahead_seconds: clamped_lookahead,
            max_bytes: max_bytes.min(MAX_CACHE_BYTES),
            active_generation: generation,
            entries: VecDeque::new(),
            stats: PredictionStats::default(),
        }
    }

    pub(crate) fn lookahead_ticks(&self, step_hz: f32) -> u64 {
        if !step_hz.is_finite() || step_hz <= 0.0 {
            return 0;
        }
        (self.lookahead_seconds * step_hz).round().max(1.0) as u64
    }

    pub(crate) fn stats(&self) -> PredictionStats {
        self.stats
    }

    /// Discards all speculative frames when generation changes, returning how many were dropped.
    pub(crate) fn sync_generation(&mut self, generation: PredictionGeneration) -> usize {
        if generation == self.active_generation {
            return 0;
        }
        let dropped = self.entries.len();
        self.active_generation = generation;
        self.entries.clear();
        self.stats.buffered_frames = 0;
        self.stats.bytes_used = 0;
        self.stats.generation_discards += dropped as u64;
        dropped
    }

    /// Discards speculative frames on seek, relocate or reset events.
    pub(crate) fn invalidate_all(&mut self) {
        self.entries.clear();
        self.stats.buffered_frames = 0;
        self.stats.bytes_used = 0;
    }

    /// Inserts a speculative frame if its generation matches and it fits within `max_bytes`.
    pub(crate) fn push(&mut self, frame: PredictionFrame) -> bool {
        if frame.key.generation != self.active_generation {
            self.stats.generation_discards += 1;
            return false;
        }
        if frame.payload_bytes > self.max_bytes {
            return false;
        }
        while self.stats.bytes_used + frame.payload_bytes > self.max_bytes {
            if let Some(evicted) = self.entries.pop_front() {
                self.stats.bytes_used = self.stats.bytes_used.saturating_sub(evicted.payload_bytes);
                self.stats.evictions += 1;
            } else {
                break;
            }
        }
        self.stats.bytes_used += frame.payload_bytes;
        self.entries.push_back(frame);
        self.stats.buffered_frames = self.entries.len();
        true
    }

    /// Takes a matching speculative frame for `(actor_id, tick, generation)`.
    pub(crate) fn take(&mut self, key: &PredictionKey) -> Option<PredictionFrame> {
        if key.generation != self.active_generation {
            self.stats.misses += 1;
            self.stats.generation_discards += 1;
            return None;
        }
        let pos = self.entries.iter().position(|entry| &entry.key == key);
        if let Some(index) = pos {
            let frame = self.entries.remove(index)?;
            self.stats.bytes_used = self.stats.bytes_used.saturating_sub(frame.payload_bytes);
            self.stats.buffered_frames = self.entries.len();
            self.stats.hits += 1;
            Some(frame)
        } else {
            self.stats.misses += 1;
            None
        }
    }
}

#[derive(Debug)]
pub(crate) struct PredictionJob {
    pub(crate) key: PredictionKey,
    pub(crate) capsules: Vec<ColliderCapsule>,
}

/// Non-blocking single-thread prediction worker backed by a bounded queue.
/// Never blocks the render thread; stale generations are filtered at completion.
pub(crate) struct PredictionWorker {
    tx: SyncSender<PredictionJob>,
    rx: Receiver<PredictionFrame>,
    _handle: JoinHandle<()>,
}

impl PredictionWorker {
    pub(crate) fn spawn(queue_depth: usize) -> Self {
        let cap = queue_depth.clamp(1, 32);
        let (job_tx, job_rx) = mpsc::sync_channel::<PredictionJob>(cap);
        let (res_tx, res_rx) = mpsc::sync_channel::<PredictionFrame>(cap);
        let handle = thread::Builder::new()
            .name("dc-physics-predict".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let report = validate_scene(&job.capsules);
                    let payload_bytes = report.contacts.len()
                        * std::mem::size_of::<companion_physics::ContactReport>();
                    let _ = res_tx.send(PredictionFrame {
                        key: job.key,
                        payload_bytes,
                        validation: report,
                    });
                }
            })
            .expect("spawn prediction worker thread");
        Self {
            tx: job_tx,
            rx: res_rx,
            _handle: handle,
        }
    }

    /// Submits a speculative job without blocking; returns false when the queue is full.
    pub(crate) fn try_submit(&self, job: PredictionJob) -> bool {
        match self.tx.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Drains completed speculative frames into `cache`, discarding stale generations.
    pub(crate) fn drain_into(&self, cache: &mut BoundedPredictionCache) -> usize {
        let mut accepted = 0usize;
        while let Ok(frame) = self.rx.try_recv() {
            if cache.push(frame) {
                accepted += 1;
            }
        }
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::Vec3;

    const GEN1: PredictionGeneration = PredictionGeneration {
        asset_generation: 1,
        settings_generation: 1,
    };
    const GEN2: PredictionGeneration = PredictionGeneration {
        asset_generation: 2,
        settings_generation: 1,
    };

    #[test]
    fn clamps_lookahead_and_enforces_memory_cap() {
        let mut cache = BoundedPredictionCache::new(10.0, 256, GEN1);
        assert_eq!(cache.lookahead_ticks(60.0), 18); // 0.30s * 60 Hz

        let empty_report = validate_scene(&[]);
        for tick in 0..4 {
            assert!(cache.push(PredictionFrame {
                key: PredictionKey {
                    actor_id: ActorId("actor-1".into()),
                    tick,
                    generation: GEN1,
                },
                payload_bytes: 100,
                validation: empty_report.clone(),
            }));
        }
        assert!(cache.stats().bytes_used <= 256);
        assert_eq!(cache.stats().buffered_frames, 2);
        assert_eq!(cache.stats().evictions, 2);
    }

    #[test]
    fn generation_mismatch_discards_speculative_frames_without_future_leakage() {
        let mut cache = BoundedPredictionCache::new(0.20, MAX_CACHE_BYTES, GEN1);
        let collider = ColliderCapsule {
            actor: ActorId("actor-1".into()),
            node: "head".into(),
            group: Some("body".into()),
            start: Vec3::ZERO,
            end: Vec3::Y,
            radius: 0.1,
            allowed_overlap: false,
        };
        let report = validate_scene(&[collider]);
        assert!(cache.push(PredictionFrame {
            key: PredictionKey {
                actor_id: ActorId("actor-1".into()),
                tick: 5,
                generation: GEN1,
            },
            payload_bytes: 64,
            validation: report,
        }));
        assert!(
            cache
                .take(&PredictionKey {
                    actor_id: ActorId("actor-1".into()),
                    tick: 5,
                    generation: GEN2,
                })
                .is_none()
        );
        assert_eq!(cache.sync_generation(GEN2), 1);
        assert_eq!(cache.stats().buffered_frames, 0);
        assert_eq!(cache.stats().bytes_used, 0);
    }

    #[test]
    fn prediction_worker_runs_off_thread_and_filters_stale_generations() {
        let worker = PredictionWorker::spawn(4);
        let mut cache = BoundedPredictionCache::new(0.20, MAX_CACHE_BYTES, GEN1);
        assert!(worker.try_submit(PredictionJob {
            key: PredictionKey {
                actor_id: ActorId("actor-1".into()),
                tick: 1,
                generation: GEN1,
            },
            capsules: vec![],
        }));
        assert!(worker.try_submit(PredictionJob {
            key: PredictionKey {
                actor_id: ActorId("actor-1".into()),
                tick: 2,
                generation: GEN2,
            },
            capsules: vec![],
        }));
        // Wait briefly for the worker thread to finish both trivial jobs.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while cache.stats().buffered_frames == 0 && std::time::Instant::now() < deadline {
            worker.drain_into(&mut cache);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Drain any remaining result too.
        std::thread::sleep(std::time::Duration::from_millis(20));
        worker.drain_into(&mut cache);
        assert_eq!(cache.stats().buffered_frames, 1);
        assert!(cache.stats().generation_discards >= 1);
    }
}
