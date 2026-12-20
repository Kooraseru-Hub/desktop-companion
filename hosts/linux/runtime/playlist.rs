//! Clip selection and timing for a single managed companion.

use crate::{
    app::{
        animation::{Clip, Playback, canonical::Motion},
        content::{motions, providers},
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
    taskbar: Cycle,
    window_lay: Cycle,
    snap_key: Option<Option<String>>,
    idle_clip: Arc<Clip>,
    idle_time: f32,
    taskbar_time: f32,
    taskbar_clip: Arc<Clip>,
    drag_clip: Option<Arc<Clip>>,
    drag_time: f32,
    drag_warning: Option<String>,
    was_walking: bool,
    dance_clip: Option<(String, Arc<Clip>)>,
    dance_facial: Option<Arc<Clip>>,
    pub(super) warning: Option<String>,
    idle_warnings: Vec<String>,
    walk_warnings: Vec<String>,
    taskbar_warnings: Vec<String>,
}

impl PlaybackLists {
    pub(super) fn new(idle: &Playlist, walk: &Playlist, taskbar: &Playlist, store: &Store) -> Self {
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
        let mut taskbar_warnings = Vec::new();
        let floor_list = if taskbar.clips.is_empty() { mate_seating(false) } else { taskbar.clone() };
        let mut taskbar = Cycle::load(&floor_list, store, (BUNDLED_IDLE, bundled_idle), &mut taskbar_warnings);
        let window_lay = Cycle::load(&mate_seating(true), store, (BUNDLED_IDLE, bundled_idle), &mut taskbar_warnings);
        let taskbar_clip = taskbar.next();
        let drag_path = motions::root()
            .ok()
            .map(|root| root.join("MateEngine/PET_MISC/PET_DRAGGING.vrma"));
        let (drag_clip, drag_warning) = match drag_path {
            Some(path) if path.is_file() => match providers::motion_asset(&path, store) {
                Ok(clip) => (Some(Arc::new(repair_drag_export(clip))), None),
                Err(error) => (None, Some(format!("PET_DRAGGING.vrma: {error:#}"))),
            },
            Some(_) => (None, Some("PET_DRAGGING.vrma is not present in the MateEngine library".into())),
            None => (None, Some("Could not locate the animation library".into())),
        };
        if let Some(warning) = &drag_warning {
            eprintln!("Drag animation unavailable: {warning}");
        }
        let idle_clip = idle.next();
        let mut lists = Self {
            idle,
            walk,
            taskbar,
            window_lay,
            snap_key: None,
            idle_clip,
            idle_time: 0.0,
            taskbar_time: 0.0,
            taskbar_clip,
            drag_clip,
            drag_time: 0.0,
            drag_warning,
            was_walking: false,
            dance_clip: None,
            dance_facial: None,
            warning: None,
            idle_warnings,
            walk_warnings,
            taskbar_warnings,
        };
        lists.update_warning();
        lists
    }

    pub(super) fn replace(
        &mut self,
        idle: Option<&Playlist>,
        walk: Option<&Playlist>,
        taskbar: Option<&Playlist>,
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
        if let Some(taskbar) = taskbar {
            let mut warnings = Vec::new();
            let list = if taskbar.clips.is_empty() { mate_seating(false) } else { taskbar.clone() };
            self.taskbar = Cycle::load(&list, store, (BUNDLED_IDLE, bundled_idle), &mut warnings);
            self.taskbar_time = 0.0;
            self.taskbar_clip = self.taskbar.next();
            self.taskbar_warnings = warnings;
        }
        self.update_warning();
    }

    pub(super) fn reset_drag(&mut self) {
        self.drag_time = 0.0;
    }

    pub(super) fn clear_snap(&mut self) {
        self.snap_key = None;
    }

    pub(super) fn drag_pose(&mut self, dt: f32) -> Option<(Arc<Clip>, f32)> {
        let clip = Arc::clone(self.drag_clip.as_ref()?);
        self.drag_time = (self.drag_time + dt.clamp(0.0, 0.1)).rem_euclid(clip.duration.max(0.001));
        Some((clip, self.drag_time))
    }

    fn update_warning(&mut self) {
        self.warning = self
            .idle_warnings
            .iter()
            .chain(&self.walk_warnings)
            .chain(&self.taskbar_warnings)
            .chain(self.drag_warning.iter())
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
        playback.facial_overlay = None;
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

    pub(super) fn advance_taskbar(&mut self, playback: &mut Playback, dt: f32, window: Option<&str>) {
        playback.facial_overlay = None;
        if self.snap_key.as_ref().map(|key| key.as_deref()) != Some(window) {
            self.snap_key = Some(window.map(str::to_owned));
            self.taskbar_clip = if window.is_some() { self.window_lay.next() } else { self.taskbar.next() };
            self.taskbar_time = 0.0;
        }
        playback.managed_walk = None;
        playback.managed_idle = Some((Arc::clone(&self.taskbar_clip), self.taskbar_time));
        self.taskbar_time = (self.taskbar_time + dt.clamp(0.0, 0.1))
            .rem_euclid(self.taskbar_clip.duration.max(0.001));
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
            self.dance_facial = crate::app::content::motions::facial_companion(Path::new(clip_path)).and_then(|path| {
                match providers::motion_asset(&path, store) {
                    Ok(facial) => {
                        eprintln!("Using facial companion: {}", path.display());
                        Some(Arc::new(facial))
                    }
                    Err(error) => {
                        eprintln!("Could not load facial companion {}: {error:#}", path.display());
                        None
                    }
                }
            });
            self.dance_clip = Some((clip_path.to_owned(), Arc::clone(&arc)));
            Some(arc)
        } else {
            self.dance_facial = None;
            None
        };
        let Some(clip) = loaded else {
            playback.facial_overlay = None;
            return false;
        };
        let clamped = time.clamp(0.0, clip.duration);
        playback.managed_idle = Some((Arc::clone(&clip), clamped));
        playback.facial_overlay = self.dance_facial.as_ref().map(|facial| {
            (Arc::clone(facial), time.clamp(0.0, facial.duration))
        });
        time < clip.duration
    }

    pub(super) fn clear_dance(&mut self) {
        self.dance_clip = None;
        self.dance_facial = None;
    }
}

fn mate_seating(window: bool) -> Playlist {
    fn visit(root: &Path, window: bool, clips: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(root) else { return; };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue; };
            if kind.is_dir() {
                visit(&path, window, clips);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("vrma"))
                && let Some(name) = path.file_stem().and_then(|stem| stem.to_str())
            {
                let name = name.to_ascii_uppercase();
                if (window && name.contains("LAY")) || (!window && name.contains("SIT")) {
                    clips.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }

    let mut clips = Vec::new();
    if let Ok(root) = motions::root() {
        let mate = root.join("MateEngine");
        visit(&mate.join("PET_SITTING"), window, &mut clips);
        if !window {
            visit(&mate.join("PET_IDLE/ME_02/HUSBANDO"), false, &mut clips);
        }
    }
    clips.sort();
    Playlist { weights: vec![1; clips.len()], clips }
}

fn repair_drag_export(clip: Clip) -> Clip {
    use crate::app::clip::PoseValue;
    use bevy::math::Quat;
    use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;

    let first_rotation = |bone| clip.tracks.iter().find_map(|track| {
        if track.bone == bone && let PoseValue::Rotation(rotation) = track.sample(0.0) {
            Some(rotation)
        } else {
            None
        }
    });
    let (Some(left), Some(right)) = (first_rotation(Bone::LeftLowerLeg), first_rotation(Bone::RightLowerLeg)) else {
        return clip;
    };
    // This MateEngine VRMA export has a baked left-shin offset. The original
    // Unity clip gives both knees the same stretch curve. Match its neutral
    // bend using the intact side, preserving the exported left track's motion.
    let exported_left = Quat::from_xyzw(0.441843, -0.465461, 0.515785, 0.567527).normalize();
    if (clip.duration - 12.783334).abs() > 0.001 || left.dot(exported_left).abs() < 0.99999 {
        return clip;
    }
    let [x, y, z, w] = right.to_array();
    let correction = Quat::from_xyzw(x, -y, -z, w) * left.inverse();
    let Ok(mut motion) = Motion::compile("PET_DRAGGING".into(), &clip, None) else { return clip; };
    motion.offset_joint_rotation(Bone::LeftLowerLeg, correction);
    motion.into_clip()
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
    #[ignore = "requires CODEX_REAL_DANCE and an isolated DESKTOP_COMPANION_DATA directory"]
    fn real_dance_loads_facial_companion_and_clears_it_after_dance() {
        let path = std::env::var("CODEX_REAL_DANCE").expect("set CODEX_REAL_DANCE");
        let store = Store::open(&std::env::temp_dir().join("codex-facial-probe/store.sqlite")).unwrap();
        let mut lists = PlaybackLists::new(&Playlist::default(), &Playlist::default(), &Playlist::default(), &store);
        let mut playback = Playback::new(None, false);
        assert!(lists.play_dance(&mut playback, &path, 44.7, &store));
        let (facial, time) = playback.facial_overlay.as_ref().expect("facial sibling must load");
        let mouth = facial.morph_tracks.iter().find(|track| track.name == "あ").expect("mouth track");
        assert!(mouth.sample(*time) > 0.3, "expected an authored mouth movement");
        assert!(!facial.authored_face_bones.is_empty(), "expected authored eye tracks");
        lists.clear_dance();
        lists.advance(&mut playback, 0.0, false, false);
        assert!(playback.facial_overlay.is_none());
    }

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
    #[ignore = "requires a GPU, CODEX_VISUAL_MODEL, and the local MateEngine animation library"]
    fn mate_drag_renders_with_zero_ik_and_corrected_shin() {
        use crate::app::{animation::debug_snapshot, clip::PoseValue, rendering::{Renderer, native_model}};
        use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;

        let file = std::env::var("CODEX_VISUAL_MODEL").unwrap();
        let model = native_model::inspect(Path::new(&file)).unwrap();
        let file = motions::root().unwrap().join("MateEngine/PET_MISC/PET_DRAGGING.vrma");
        let original = Clip::from_bytes(&std::fs::read(file).unwrap()).unwrap();
        let corrected = repair_drag_export(Clip::from_bytes(&std::fs::read(
            motions::root().unwrap().join("MateEngine/PET_MISC/PET_DRAGGING.vrma"),
        ).unwrap()).unwrap());
        let rotation = |clip: &Clip, bone, time| clip.tracks.iter().find_map(|track| {
            if track.bone == bone && let PoseValue::Rotation(q) = track.sample(time) { Some(q) } else { None }
        }).unwrap();
        assert!(rotation(&original, Bone::LeftLowerLeg, 0.0).angle_between(bevy::math::Quat::IDENTITY) > 1.8);
        assert!(rotation(&corrected, Bone::LeftLowerLeg, 0.0).angle_between(bevy::math::Quat::IDENTITY) < 0.25);
        for bone in [Bone::Spine, Bone::LeftUpperArm, Bone::RightLowerLeg] {
            assert!(rotation(&original, bone, 0.0).angle_between(rotation(&corrected, bone, 0.0)).abs() < 0.002);
        }
        let mut renderer = Renderer::with_lighting(model, None, true, None, crate::management::LightingTechnology::Auto).unwrap();
        {
            let mut playback = renderer.app.world_mut().resource_mut::<Playback>();
            playback.dragging = true;
            playback.debug_ik = true;
            playback.managed_idle = Some((Arc::new(corrected), 0.0));
        }
        renderer.request_capture();
        let started = std::time::Instant::now();
        let image = loop {
            renderer.update(0.25).unwrap();
            if let Some(image) = renderer.take_capture() { break image.unwrap(); }
            assert!(started.elapsed().as_secs() < 45, "drag capture timed out");
            std::thread::sleep(std::time::Duration::from_millis(4));
        };
        assert!(image.pixels().any(|pixel| pixel[3] > 200), "avatar must be visible");
        let world = renderer.app.world_mut();
        let hips = world.query::<(bevy::prelude::Entity, &Bone)>().iter(world)
            .find(|(_, bone)| **bone == Bone::Hips).unwrap().0;
        let debug = debug_snapshot(world, world.resource::<Playback>(), hips);
        assert!(debug.contains("foot_ik=true ik_weight=0.000"));
        assert!(debug.contains("debug_legs=0"));
        if let Some(path) = std::env::var_os("CODEX_DRAG_CAPTURE") {
            image.save(path).unwrap();
        }
    }

    #[test]
    fn drag_pose_uses_and_loops_its_authored_clip() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut lists = PlaybackLists::new(
            &Playlist::default(),
            &Playlist::default(),
            &Playlist::default(),
            &store,
        );
        let clip = Arc::new(bundled_idle());
        let duration = clip.duration;
        lists.drag_clip = Some(Arc::clone(&clip));
        lists.drag_time = duration - 0.05;

        let (sampled, time) = lists.drag_pose(0.1).unwrap();
        assert!(Arc::ptr_eq(&sampled, &clip));
        assert!((time - 0.05).abs() < 0.001);
    }

    #[test]
    fn missing_clip_falls_back_and_idle_pauses_while_moving() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let missing = Playlist {
            clips: vec!["missing-companion-fixture.vrma".into()],
            ..Playlist::default()
        };
        let mut lists = PlaybackLists::new(&missing, &Playlist::default(), &Playlist::default(), &store);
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
