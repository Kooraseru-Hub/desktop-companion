//! Clip selection and timing for a single managed companion.

use crate::{
    app::{
        animation::{Clip, Playback, canonical::Motion},
        content::providers,
        preferences::Store,
    },
    management::{BUNDLED_IDLE, BUNDLED_WALK, Playlist},
};
use std::{
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

struct Cycle {
    clips: Vec<Arc<Clip>>,
    weights: Vec<u16>,
    random: u64,
}

impl Cycle {
    fn load(
        list: &Playlist,
        store: &Store,
        bundled: (&str, fn() -> Clip),
        warnings: &mut Vec<String>,
    ) -> Self {
        let (mut clips, mut weights): (Vec<_>, Vec<_>) = list
            .clips
            .iter()
            .enumerate()
            .filter_map(|(index, path)| {
                let clip = if path == bundled.0 {
                    canonical_bundle(bundled)
                } else {
                    match providers::motion_asset(Path::new(path), store) {
                        Ok(clip) => clip,
                        Err(error) => {
                            let name = Path::new(path).file_name().unwrap_or(path.as_ref());
                            warnings.push(format!("{}: {error:#}", name.to_string_lossy()));
                            return None;
                        }
                    }
                };
                let weight = list.weights.get(index).copied().unwrap_or(1).clamp(1, 100);
                Some((Arc::new(clip), weight))
            })
            .unzip();
        if clips.is_empty() {
            clips.push(Arc::new(canonical_bundle(bundled)));
            weights.push(1);
        }
        let random = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |time| (time.as_nanos() as u64).max(1));
        Self {
            clips,
            weights,
            random,
        }
    }

    fn draw(&mut self, upper: u64) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % upper
    }

    fn next(&mut self) -> Arc<Clip> {
        let total = self.weights.iter().map(|&weight| u64::from(weight)).sum();
        let mut roll = self.draw(total);
        for (clip, &weight) in self.clips.iter().zip(&self.weights) {
            if roll < u64::from(weight) {
                return Arc::clone(clip);
            }
            roll -= u64::from(weight);
        }
        unreachable!("weighted roll is below the total");
    }
}

pub(super) struct PlaybackLists {
    idle: Cycle,
    walk: Cycle,
    idle_clip: Arc<Clip>,
    idle_time: f32,
    was_walking: bool,
    dance_clip: Option<(String, Arc<Clip>)>,
    pub(super) warning: Option<String>,
    idle_warnings: Vec<String>,
    walk_warnings: Vec<String>,
}

impl PlaybackLists {
    pub(super) fn new(idle: &Playlist, walk: &Playlist, store: &Store) -> Self {
        let mut idle_warnings = Vec::new();
        let mut walk_warnings = Vec::new();
        let mut idle = Cycle::load(
            idle,
            store,
            (BUNDLED_IDLE, bundled_idle),
            &mut idle_warnings,
        );
        let walk = Cycle::load(
            walk,
            store,
            (BUNDLED_WALK, Playback::bundled_walk),
            &mut walk_warnings,
        );
        let idle_clip = idle.next();
        let mut lists = Self {
            idle,
            walk,
            idle_clip,
            idle_time: 0.0,
            was_walking: false,
            dance_clip: None,
            warning: None,
            idle_warnings,
            walk_warnings,
        };
        lists.update_warning();
        lists
    }

    pub(super) fn replace(
        &mut self,
        idle: Option<&Playlist>,
        walk: Option<&Playlist>,
        store: &Store,
    ) {
        if let Some(idle) = idle {
            self.idle_warnings.clear();
            self.idle = Cycle::load(
                idle,
                store,
                (BUNDLED_IDLE, bundled_idle),
                &mut self.idle_warnings,
            );
        }
        if let Some(walk) = walk {
            self.walk_warnings.clear();
            self.walk = Cycle::load(
                walk,
                store,
                (BUNDLED_WALK, Playback::bundled_walk),
                &mut self.walk_warnings,
            );
        }
        self.update_warning();
    }

    fn update_warning(&mut self) {
        self.warning = self
            .idle_warnings
            .iter()
            .chain(&self.walk_warnings)
            .next()
            .map(|warning| format!("Skipped animation {warning}"));
    }

    pub(super) fn advance(
        &mut self,
        playback: &mut Playback,
        dt: f32,
        walking: bool,
        moving_pose: bool,
    ) {
        if walking && !self.was_walking {
            playback.managed_walk = Some(self.walk.next());
        }
        self.was_walking = walking;
        if !moving_pose {
            self.idle_time += dt.clamp(0.0, 0.1);
            if self.idle_time >= self.idle_clip.duration {
                self.idle_time -= self.idle_clip.duration;
                self.idle_clip = self.idle.next();
                self.idle_time %= self.idle_clip.duration;
            }
        }
        playback.managed_idle = Some((Arc::clone(&self.idle_clip), self.idle_time));
    }

    pub(super) fn play_dance(
        &mut self,
        playback: &mut Playback,
        clip_path: &str,
        time: f32,
        store: &Store,
    ) -> bool {
        let loaded = if let Some((cached_path, clip)) = &self.dance_clip
            && cached_path == clip_path
        {
            Some(Arc::clone(clip))
        } else if let Ok(clip) = providers::motion_asset(Path::new(clip_path), store) {
            let arc = Arc::new(clip);
            self.dance_clip = Some((clip_path.to_owned(), Arc::clone(&arc)));
            Some(arc)
        } else {
            None
        };
        let Some(clip) = loaded else {
            return false;
        };
        let clamped = time.clamp(0.0, clip.duration);
        playback.managed_idle = Some((Arc::clone(&clip), clamped));
        time < clip.duration
    }
}

fn canonical_bundle((name, load): (&str, fn() -> Clip)) -> Clip {
    Motion::compile(name.into(), &load(), None)
        .expect("bundled clip fits the canonical format")
        .into_clip()
}

fn bundled_idle() -> Clip {
    Clip::bundled_idle().expect("embedded idle animation")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weighted_selection_favors_the_heavier_clip() {
        let mut cycle = Cycle {
            clips: (0..2).map(|_| Arc::new(bundled_idle())).collect(),
            weights: vec![1, 4],
            random: 19,
        };
        let heavy = Arc::clone(&cycle.clips[1]);
        let draws = (0..1000)
            .filter(|_| Arc::ptr_eq(&cycle.next(), &heavy))
            .count();
        assert!((750..850).contains(&draws));
    }

    #[test]
    fn missing_clip_falls_back_and_idle_pauses_while_moving() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let missing = Playlist {
            clips: vec!["missing-companion-fixture.vrma".into()],
            ..Playlist::default()
        };
        let mut lists = PlaybackLists::new(&missing, &Playlist::default(), &store);
        assert!(
            lists
                .warning
                .as_deref()
                .unwrap()
                .contains("missing-companion-fixture")
        );
        let mut playback = Playback::new(Some(bundled_idle()), false);
        lists.advance(&mut playback, 0.05, false, false);
        let initial_time = lists.idle_time;
        lists.advance(&mut playback, 0.05, true, true);
        let walking = playback.managed_walk.clone().unwrap();
        lists.advance(&mut playback, 0.05, true, true);
        assert_eq!(lists.idle_time, initial_time);
        assert!(Arc::ptr_eq(
            &walking,
            playback.managed_walk.as_ref().unwrap()
        ));
        lists.idle_time = lists.idle_clip.duration - 0.01;
        lists.advance(&mut playback, 0.05, false, false);
        assert!(lists.idle_time > 0.0 && lists.idle_time < 0.05);
    }
}
