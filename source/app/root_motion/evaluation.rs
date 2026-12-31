use super::analysis::Analysis;
use bevy::math::{Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Rigid {
    pub(super) rotation: Quat,
    pub(super) translation: Vec3,
}

impl Rigid {
    pub(super) fn at(rotation: Quat, from: Vec3, to: Vec3) -> Self {
        Self {
            rotation,
            translation: to - rotation * from,
        }
    }
    pub(super) fn point(self, point: Vec3) -> Vec3 {
        self.rotation * point + self.translation
    }
    pub(super) fn then_local(self, local: Self) -> Self {
        Self {
            rotation: (self.rotation * local.rotation).normalize(),
            translation: self.point(local.translation),
        }
    }
    pub(super) fn inverse(self) -> Self {
        let rotation = self.rotation.inverse();
        Self {
            rotation,
            translation: rotation * -self.translation,
        }
    }
}

#[derive(Debug)]
pub(crate) struct RootCurve {
    pub(super) analysis: Arc<Analysis>,
    pub(super) segments: Vec<(u32, Rigid)>,
    pub(super) fixed_orientation: bool,
}

impl RootCurve {
    fn index(&self, frame: u32) -> usize {
        self.segments
            .partition_point(|(boundary, _)| *boundary <= frame)
    }

    pub(crate) fn has_remaining_jump(&self, from: f32, to: f32) -> bool {
        let times = &self.analysis.times;
        let start = times.partition_point(|t| *t <= from);
        let end = times.partition_point(|t| *t <= to);
        (start.max(1)..end).any(|index| {
            if self.index((index - 1) as u32) == self.index(index as u32) {
                return false;
            }
            let before = self.transform(index - 1);
            let after = self.transform(index);
            let displacement = before
                .point(self.analysis.hips[index - 1])
                .distance(after.point(self.analysis.hips[index]));
            let turn = (before.rotation * self.analysis.headings[index - 1])
                .angle_between(after.rotation * self.analysis.headings[index]);
            displacement > 0.34 || (!self.fixed_orientation && turn > 0.7)
        })
    }

    pub(super) fn transform(&self, frame: usize) -> Rigid {
        let index = self.index(frame as u32);
        self.segments
            .get(index.wrapping_sub(1))
            .map_or(Rigid::default(), |(_, transform)| *transform)
    }

    /// Evaluate corrected endpoints, then interpolate. Applying a step after
    /// resampling would retain a frame of the original teleport as a slide.
    pub(crate) fn sample<T>(
        &self,
        seconds: f32,
        mut endpoint: impl FnMut(f32, Quat, Vec3) -> T,
        interpolate: impl FnOnce(T, T, f32) -> T,
    ) -> T {
        let times = &self.analysis.times;
        let index = times.partition_point(|t| *t <= seconds).saturating_sub(1);
        let right = (index + 1).min(times.len() - 1);
        let mut value = |index| {
            let transform = self.transform(index);
            let heading = if self.fixed_orientation {
                self.analysis.headings[0] * self.analysis.headings[index].inverse()
            } else {
                transform.rotation
            };
            endpoint(
                times[index],
                heading,
                transform.point(self.analysis.hips[index]) - self.analysis.hips[index],
            )
        };
        let a = value(index);
        if right == index {
            a
        } else {
            let blend = ((seconds - times[index]) / (times[right] - times[index])).clamp(0.0, 1.0);
            interpolate(a, value(right), blend)
        }
    }
}
