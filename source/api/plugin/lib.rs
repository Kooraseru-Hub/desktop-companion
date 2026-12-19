//! Versionless, data-only decoder API. The host owns registration, input access and activation.
//! Decoding a curve buffer does not establish that a skeletal evaluator can play it.
use anyhow::{Result, ensure};
use serde::Serialize;

pub mod motion;

/// Declarative spring-chain preset exported by a trusted built-in plugin.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct SecondaryMotionPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub stiffness: f32,
    pub damping: f32,
    pub gravity_power: f32,
    pub gravity_direction: [f32; 3],
}

/// Bounded content decoder; implementing it does not grant filesystem or process access.
pub trait AnimationDecoder: Send + Sync {
    /// Decodes supplied bytes without obtaining ambient host execution authority.
    ///
    /// # Errors
    /// Rejects unsupported content, malformed input or work exceeding the supplied budgets.
    fn decode(&self, bytes: &[u8], limits: DecodeLimits) -> Result<MotionBuffer>;
}

/// Host-supplied allocation and traversal budgets applied before accepting decoded content.
#[derive(Clone, Copy)]
pub struct DecodeLimits {
    pub bytes: usize,
    pub channels: usize,
    pub keys: usize,
    pub document_nodes: usize,
    pub depth: usize,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            bytes: 16 * 1024 * 1024,
            channels: 512,
            keys: 200_000,
            document_nodes: 2_000_000,
            depth: 32,
        }
    }
}

/// Additional evaluator capability required to turn decoded channels into a skeletal pose.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationRequirement {
    HumanoidMuscles,
    HumanoidGoals,
    RootMotion,
    TransformBinding,
}

/// Decoded animation channels and source timing; it contains no executable engine objects.
#[derive(Debug, Serialize)]
pub struct MotionBuffer {
    pub name: String,
    pub start: f32,
    pub stop: f32,
    pub looping: bool,
    /// Close normalized pose channels by distributing the endpoint difference
    /// over a cycle. This does not alter authored keys or root-motion streams.
    pub loop_pose: bool,
    pub requirements: Vec<EvaluationRequirement>,
    pub channels: Vec<Channel>,
}

/// Source binding and ordered scalar keys, retaining interpolation and wrapping metadata.
#[derive(Debug, Serialize)]
pub struct Channel {
    pub path: String,
    pub target: String,
    pub property: String,
    pub flags: u32,
    pub source_wrap: [i32; 2],
    pub keys: Vec<Keyframe>,
}

/// Finite scalar slope or an authored discontinuous step between keys.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tangent {
    Slope(f32),
    Step,
}

/// Time/value sample with incoming and outgoing interpolation controls.
#[derive(Debug, Serialize)]
pub struct Keyframe {
    pub time: f32,
    pub value: f32,
    pub incoming: Tangent,
    pub outgoing: Tangent,
    pub incoming_weight: Option<f32>,
    pub outgoing_weight: Option<f32>,
}

impl MotionBuffer {
    /// Checks timing, binding uniqueness and aggregate channel/key budgets.
    ///
    /// # Errors
    /// Rejects unusable timing, oversized bindings, duplicate channels or invalid keys.
    pub fn validate(&self, limits: DecodeLimits) -> Result<()> {
        ensure!(
            self.name.len() <= 4096
                && self.start.is_finite()
                && self.start >= 0.0
                && self.stop.is_finite()
                && self.stop > self.start,
            "invalid decoded motion metadata"
        );
        ensure!(
            !self.channels.is_empty() && self.channels.len() <= limits.channels,
            "invalid decoded channel count"
        );
        let mut identities = std::collections::HashSet::new();
        let mut count = 0usize;
        for channel in &self.channels {
            ensure!(
                channel.path.len() <= 4096
                    && channel.target.len() <= 4096
                    && channel.property.len() <= 4096,
                "decoded binding exceeds budget"
            );
            ensure!(
                identities.insert((&channel.path, &channel.target, &channel.property)),
                "duplicate decoded binding"
            );
            count = count
                .checked_add(channel.keys.len())
                .ok_or_else(|| anyhow::anyhow!("key count overflow"))?;
            ensure!(count <= limits.keys, "decoded keys exceed budget");
            channel.validate()?;
        }
        Ok(())
    }

    /// Returns the declared source interval in seconds; validate the buffer before playback.
    pub fn duration(&self) -> f32 {
        self.stop - self.start
    }

    /// A host clock selects wrapping. No Unity state, scripts, files or engine handles cross this API.
    pub fn sample_clamped(&self, elapsed: f32) -> Result<Vec<f32>> {
        ensure!(elapsed.is_finite(), "sample time must be finite");
        ensure!(
            self.start.is_finite() && self.stop.is_finite() && self.duration() > 0.0,
            "invalid motion range"
        );
        let time = if self.looping {
            elapsed.rem_euclid(self.duration()) + self.start
        } else {
            (elapsed + self.start).clamp(self.start, self.stop)
        };
        self.channels
            .iter()
            .map(|channel| channel.sample_clamped(time))
            .collect()
    }
}

impl Channel {
    /// Checks ordered, finite keys and supported interpolation weights.
    ///
    /// # Errors
    /// Rejects empty curves, unordered times, non-finite values or invalid weights.
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.keys.is_empty(), "curve has no keys");
        ensure!(
            self.keys.windows(2).all(|w| w[1].time > w[0].time),
            "curve times must strictly increase"
        );
        for key in &self.keys {
            ensure!(
                key.time.is_finite() && key.time >= 0.0 && key.value.is_finite(),
                "invalid curve key"
            );
            for tangent in [key.incoming, key.outgoing] {
                if let Tangent::Slope(value) = tangent {
                    ensure!(value.is_finite(), "invalid tangent");
                }
            }
            for weight in [key.incoming_weight, key.outgoing_weight]
                .into_iter()
                .flatten()
            {
                ensure!(
                    weight.is_finite() && (0.0..=1.0).contains(&weight),
                    "invalid curve weight"
                );
            }
        }
        Ok(())
    }

    /// Unity's unweighted tangents form a Hermite curve. Weighted tangents form a time/value Bezier.
    pub fn sample_clamped(&self, seconds: f32) -> Result<f32> {
        ensure!(seconds.is_finite(), "sample time must be finite");
        let first = self
            .keys
            .first()
            .ok_or_else(|| anyhow::anyhow!("curve has no keys"))?;
        let last = self.keys.last().unwrap();
        // This primitive explicitly clamps to key bounds. Source-specific infinity modes
        // are retained in source_wrap for the owning evaluator, never guessed here.
        let seconds = seconds.clamp(first.time, last.time);
        let index = self
            .keys
            .partition_point(|key| key.time <= seconds)
            .saturating_sub(1);
        let a = &self.keys[index];
        let b = &self.keys[(index + 1).min(self.keys.len() - 1)];
        if seconds >= last.time {
            return Ok(last.value);
        }
        if seconds <= first.time {
            return Ok(first.value);
        }
        let (Tangent::Slope(outgoing), Tangent::Slope(incoming)) = (a.outgoing, b.incoming) else {
            return Ok(a.value);
        };
        let dt = b.time - a.time;
        let t = ((seconds - a.time) / dt).clamp(0.0, 1.0);
        let value = if a.outgoing_weight.is_some() || b.incoming_weight.is_some() {
            let outgoing_weight = a.outgoing_weight.unwrap_or(1.0 / 3.0);
            let incoming_weight = b.incoming_weight.unwrap_or(1.0 / 3.0);
            // Time control points stay in [0,1], making the time cubic monotonic.
            let mut low = 0.0;
            let mut high = 1.0;
            for _ in 0..32 {
                let middle = (low + high) * 0.5;
                if bezier(0.0, outgoing_weight, 1.0 - incoming_weight, 1.0, middle) < t {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            bezier(
                a.value,
                a.value + outgoing * dt * outgoing_weight,
                b.value - incoming * dt * incoming_weight,
                b.value,
                (low + high) * 0.5,
            )
        } else {
            let t2 = t * t;
            let t3 = t2 * t;
            a.value * (2.0 * t3 - 3.0 * t2 + 1.0)
                + outgoing * dt * (t3 - 2.0 * t2 + t)
                + b.value * (-2.0 * t3 + 3.0 * t2)
                + incoming * dt * (t3 - t2)
        };
        ensure!(value.is_finite(), "curve evaluation overflowed");
        Ok(value)
    }
}

fn bezier(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let u = 1.0 - t;
    a * u * u * u + 3.0 * b * u * u * t + 3.0 * c * u * t * t + d * t * t * t
}

#[cfg(test)]
mod tests {
    use super::*;
    fn curve() -> Channel {
        Channel {
            path: String::new(),
            target: "test.scalar".into(),
            property: "value".into(),
            flags: 0,
            source_wrap: [2, 2],
            keys: vec![
                Keyframe {
                    time: 0.0,
                    value: 0.0,
                    incoming: Tangent::Slope(1.0),
                    outgoing: Tangent::Slope(1.0),
                    incoming_weight: None,
                    outgoing_weight: None,
                },
                Keyframe {
                    time: 1.0,
                    value: 1.0,
                    incoming: Tangent::Slope(1.0),
                    outgoing: Tangent::Slope(1.0),
                    incoming_weight: None,
                    outgoing_weight: None,
                },
            ],
        }
    }
    #[test]
    fn host_rejects_invalid_provider_results() {
        let mut buffer = MotionBuffer {
            name: "test".into(),
            start: 0.0,
            stop: 1.0,
            looping: false,
            loop_pose: false,
            requirements: vec![],
            channels: vec![curve()],
        };
        assert!(buffer.validate(DecodeLimits::default()).is_ok());
        buffer.channels.push(curve());
        assert!(buffer.validate(DecodeLimits::default()).is_err());
        buffer.channels.pop();
        buffer.stop = 0.0;
        assert!(buffer.validate(DecodeLimits::default()).is_err());
        assert!(buffer.sample_clamped(0.0).is_err());
    }

    #[test]
    fn tangents_weights_and_steps_are_evaluated() -> Result<()> {
        let mut channel = curve();
        channel.validate()?;
        assert!((channel.sample_clamped(0.25)? - 0.25).abs() < 0.00001);
        channel.keys[0].outgoing_weight = Some(0.8);
        channel.keys[1].incoming_weight = Some(0.1);
        channel.keys[0].outgoing = Tangent::Slope(0.0);
        channel.keys[1].incoming = Tangent::Slope(0.0);
        // At Bezier parameter .5, time is .7625 while value is .5. This detects ignoring weights.
        assert!((channel.sample_clamped(0.7625)? - 0.5).abs() < 0.00001);
        channel.keys[0].outgoing = Tangent::Step;
        assert_eq!(channel.sample_clamped(0.5)?, 0.0);
        assert_eq!(channel.sample_clamped(1.0)?, 1.0);
        assert!(channel.sample_clamped(f32::NAN).is_err());
        Ok(())
    }
}
