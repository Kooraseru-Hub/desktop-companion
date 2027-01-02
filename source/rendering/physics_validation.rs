//! Read-only GPU physics validator pilot gate and deadline-budget scheduler (A6.2).
//!
//! Enforces the resource caps and hysteresis rules from `temp/physics-audit-gpu.md`:
//! - Initial optional pool: 8 MiB (hard experimental ceiling: 32 MiB)
//! - At most 1 outstanding batch on the render queue (zero mandatory sync fences)
//! - Budget cap: `min(0.5 ms p95, 25% of observed frame slack)`
//! - Reserve: `max(2.0 ms, 15% of frame interval)`
//! - Automatic fallback to CPU oracle (`companion_physics::validate_scene`) on any
//!   budget miss, capability gap, device loss, or generation mismatch.

#![allow(dead_code)]

pub(crate) const INITIAL_POOL_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_POOL_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_OUTSTANDING_BATCHES: u32 = 1;
pub(crate) const MAX_JOB_BUDGET_MS: f32 = 0.5;
pub(crate) const MAX_SLACK_SHARE: f32 = 0.25;
pub(crate) const MIN_RESERVE_MS: f32 = 2.0;
pub(crate) const RESERVE_INTERVAL_SHARE: f32 = 0.15;
pub(crate) const HYSTERESIS_DISABLE_STREAK: u32 = 3;
pub(crate) const HYSTERESIS_REENABLE_STREAK: u32 = 12;
pub(crate) const PARITY_DEPTH_TOLERANCE_MM: f32 = 0.1;

/// Generation-tagged read-only validation batch shared between CPU oracle and GPU pilot.
#[derive(Clone, Debug)]
pub(crate) struct ValidationBatch {
    pub(crate) generation: u64,
    pub(crate) tick: u64,
    pub(crate) capsules: Vec<companion_physics::ColliderCapsule>,
}

/// Completed generation-tagged validation batch output.
#[derive(Clone, Debug)]
pub(crate) struct ValidationBatchResult {
    pub(crate) generation: u64,
    pub(crate) tick: u64,
    pub(crate) report: companion_physics::ValidationReport,
}

pub(crate) fn run_cpu_oracle_batch(batch: &ValidationBatch) -> ValidationBatchResult {
    ValidationBatchResult {
        generation: batch.generation,
        tick: batch.tick,
        report: companion_physics::validate_scene(&batch.capsules),
    }
}

/// Drops speculative/async results whose generation no longer matches the active scene.
pub(crate) fn accept_batch_result(
    active_generation: u64,
    result: ValidationBatchResult,
) -> Option<ValidationBatchResult> {
    (result.generation == active_generation).then_some(result)
}

/// Verifies GPU validator output parity against the CPU oracle baseline.
pub(crate) fn verify_batch_parity(
    cpu: &ValidationBatchResult,
    candidate: &ValidationBatchResult,
) -> bool {
    if cpu.generation != candidate.generation
        || cpu.tick != candidate.tick
        || cpu.report.contacts.len() != candidate.report.contacts.len()
    {
        return false;
    }
    cpu.report
        .contacts
        .iter()
        .zip(&candidate.report.contacts)
        .all(|(a, b)| {
            (a.penetration_mm - b.penetration_mm).abs() <= PARITY_DEPTH_TOLERANCE_MM
                && a.first_actor == b.first_actor
                && a.second_actor == b.second_actor
                && a.first_node == b.first_node
                && a.second_node == b.second_node
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GpuValidatorState {
    Disabled,
    Eligible,
    ThrottledFallback,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GpuValidatorFrameInput {
    pub(crate) compute_supported: bool,
    pub(crate) frame_interval_ms: f32,
    pub(crate) observed_slack_ms: f32,
    pub(crate) last_job_ms: f32,
    pub(crate) requested_bytes: usize,
    pub(crate) outstanding_batches: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct GpuValidatorGate {
    enabled_by_policy: bool,
    pool_bytes: usize,
    state: GpuValidatorState,
    over_budget_streak: u32,
    healthy_streak: u32,
}

impl Default for GpuValidatorGate {
    fn default() -> Self {
        Self {
            // Read-only GPU validator pilot remains off until paired RTX + low-tier gates pass.
            enabled_by_policy: false,
            pool_bytes: INITIAL_POOL_BYTES,
            state: GpuValidatorState::Disabled,
            over_budget_streak: 0,
            healthy_streak: 0,
        }
    }
}

impl GpuValidatorGate {
    pub(crate) fn new(enabled_by_policy: bool, pool_bytes: usize) -> Self {
        Self {
            enabled_by_policy,
            pool_bytes: pool_bytes.clamp(INITIAL_POOL_BYTES, MAX_POOL_BYTES),
            state: if enabled_by_policy {
                GpuValidatorState::Eligible
            } else {
                GpuValidatorState::Disabled
            },
            over_budget_streak: 0,
            healthy_streak: 0,
        }
    }

    pub(crate) fn state(&self) -> GpuValidatorState {
        self.state
    }

    pub(crate) fn pool_bytes(&self) -> usize {
        self.pool_bytes
    }

    /// Returns true if a generation-tagged read-only validation batch may be queued
    /// without violating frame reserve, slack share, outstanding limit, or pool caps.
    pub(crate) fn allow_dispatch(&mut self, input: GpuValidatorFrameInput) -> bool {
        if !self.enabled_by_policy || !input.compute_supported {
            self.state = GpuValidatorState::Disabled;
            return false;
        }
        if input.outstanding_batches >= MAX_OUTSTANDING_BATCHES
            || input.requested_bytes > self.pool_bytes
            || !input.frame_interval_ms.is_finite()
            || !input.observed_slack_ms.is_finite()
        {
            return false;
        }
        let reserve_ms = MIN_RESERVE_MS.max(input.frame_interval_ms * RESERVE_INTERVAL_SHARE);
        let available_slack = (input.observed_slack_ms - reserve_ms).max(0.0);
        let budget_ms = MAX_JOB_BUDGET_MS.min(available_slack * MAX_SLACK_SHARE);
        let over_budget = input.last_job_ms > budget_ms || available_slack <= 0.0;

        if over_budget {
            self.over_budget_streak = self.over_budget_streak.saturating_add(1);
            self.healthy_streak = 0;
            if self.over_budget_streak >= HYSTERESIS_DISABLE_STREAK {
                self.state = GpuValidatorState::ThrottledFallback;
            }
            return false;
        }

        self.over_budget_streak = 0;
        self.healthy_streak = self.healthy_streak.saturating_add(1);
        if self.state == GpuValidatorState::ThrottledFallback
            && self.healthy_streak >= HYSTERESIS_REENABLE_STREAK
        {
            self.state = GpuValidatorState::Eligible;
        }
        self.state == GpuValidatorState::Eligible
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_gate_is_disabled_and_hysteresis_falls_back_to_cpu() {
        let mut default_gate = GpuValidatorGate::default();
        assert_eq!(default_gate.state(), GpuValidatorState::Disabled);
        assert!(!default_gate.allow_dispatch(GpuValidatorFrameInput {
            compute_supported: true,
            frame_interval_ms: 16.6,
            observed_slack_ms: 10.0,
            last_job_ms: 0.2,
            requested_bytes: 1024,
            outstanding_batches: 0,
        }));

        let mut gate = GpuValidatorGate::new(true, MAX_POOL_BYTES * 4);
        assert_eq!(gate.pool_bytes(), MAX_POOL_BYTES);
        let overloaded = GpuValidatorFrameInput {
            compute_supported: true,
            frame_interval_ms: 16.6,
            observed_slack_ms: 1.5, // below 2.49 ms reserve
            last_job_ms: 0.4,
            requested_bytes: 4096,
            outstanding_batches: 0,
        };
        for _ in 0..HYSTERESIS_DISABLE_STREAK {
            assert!(!gate.allow_dispatch(overloaded));
        }
        assert_eq!(gate.state(), GpuValidatorState::ThrottledFallback);
    }

    #[test]
    fn batch_parity_and_generation_discard_work_against_cpu_oracle() {
        use bevy::math::Vec3;
        use companion_physics::{ActorId, ColliderCapsule};

        let batch = ValidationBatch {
            generation: 7,
            tick: 120,
            capsules: vec![
                ColliderCapsule {
                    actor: ActorId("a".into()),
                    node: "hips".into(),
                    group: None,
                    start: Vec3::ZERO,
                    end: Vec3::Y,
                    radius: 0.1,
                    allowed_overlap: false,
                },
                ColliderCapsule {
                    actor: ActorId("b".into()),
                    node: "hips".into(),
                    group: None,
                    start: Vec3::new(0.15, 0.0, 0.0),
                    end: Vec3::new(0.15, 1.0, 0.0),
                    radius: 0.1,
                    allowed_overlap: false,
                },
            ],
        };
        let cpu = run_cpu_oracle_batch(&batch);
        assert_eq!(cpu.report.contacts.len(), 1);
        assert!(verify_batch_parity(&cpu, &cpu));

        let mut drifted = cpu.clone();
        drifted.report.contacts[0].penetration_mm += PARITY_DEPTH_TOLERANCE_MM * 2.0;
        assert!(!verify_batch_parity(&cpu, &drifted));

        assert!(accept_batch_result(7, cpu.clone()).is_some());
        assert!(accept_batch_result(8, cpu).is_none());
    }
}
