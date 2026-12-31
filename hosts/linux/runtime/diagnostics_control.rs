//! Exclusive controls and temporary state owned by a live diagnostics lease.
use crate::{
    app::animation::{Clip, DiagnosticInput, DiagnosticPlayback, Playback},
    diagnostics::{self as api, *},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Controls {
    lease: Option<Lease>,
}

struct Lease {
    id: String,
    expires: Arc<Mutex<Instant>>,
    layers: BTreeMap<String, Arc<AtomicBool>>,
}

impl Lease {
    fn restore(&mut self, keys: Option<Vec<String>>) -> Restored {
        let keys = keys.unwrap_or_else(|| self.layers.keys().cloned().collect());
        let mut restored_keys = Vec::new();
        for key in keys {
            if let Some(layer) = self.layers.remove(&key) {
                layer.store(false, Ordering::Release);
                restored_keys.push(key);
            }
        }
        Restored { restored_keys }
    }
}

impl Controls {
    fn lease(&mut self, id: Option<&str>) -> api::Result<&mut Lease> {
        let lease = self
            .lease
            .as_mut()
            .ok_or_else(|| Fault::new(Code::LeaseExpired, "There is no current control lease"))?;
        if Instant::now() >= *lease.expires.lock().unwrap() {
            lease.restore(None);
            return Err(Fault::new(Code::LeaseExpired, "Control lease expired"));
        }
        if id != Some(lease.id.as_str()) {
            return Err(Fault::new(
                Code::LeaseConflict,
                "This renderer is controlled by another client",
            ));
        }
        Ok(lease)
    }

    pub fn perform<'a>(
        &mut self,
        call: Call,
        id: Option<&str>,
        sample: Sample,
        find: impl FnOnce(&str) -> Option<bevy::prelude::Mut<'a, Playback>>,
    ) -> api::Result<serde_json::Value> {
        match call {
            Call::Acquire(args) => {
                let ttl = ttl(args)?;
                if let Some(lease) = &mut self.lease {
                    if Instant::now() < *lease.expires.lock().unwrap() {
                        return Err(Fault::new(
                            Code::LeaseConflict,
                            "A control lease is already active",
                        ));
                    }
                    lease.restore(None);
                }
                let lease_id = uuid::Uuid::new_v4().to_string();
                self.lease = Some(Lease {
                    id: lease_id.clone(),
                    expires: Arc::new(Mutex::new(Instant::now() + ttl)),
                    layers: BTreeMap::new(),
                });
                value(LeaseInfo {
                    lease_id,
                    expires_in_ms: ttl.as_millis() as u64,
                })
            }
            Call::Renew(args) => {
                let ttl = ttl(args)?;
                let lease = self.lease(id)?;
                *lease.expires.lock().unwrap() = Instant::now() + ttl;
                value(LeaseInfo {
                    lease_id: lease.id.clone(),
                    expires_in_ms: ttl.as_millis() as u64,
                })
            }
            Call::Release(_) => {
                let restored = self.lease(id)?.restore(None);
                self.lease = None;
                value(restored)
            }
            Call::Reset(args) => value(self.lease(id)?.restore(args.keys)),
            Call::Play(args) => {
                let lease = self.lease(id)?;
                let mut playback = find(&args.character_id)
                    .ok_or_else(|| Fault::new(Code::NotFound, "Character is not loaded"))?;
                if !playback.rig_ready() {
                    return Err(Fault::new(
                        Code::InvalidState,
                        "Character rig is still loading",
                    ));
                }
                let clip = match args.clip_id.as_str() {
                    crate::management::BUNDLED_IDLE => Clip::bundled_idle(),
                    crate::management::BUNDLED_WALK => Ok(Playback::bundled_walk()),
                    _ => {
                        return Err(Fault::new(
                            Code::NotFound,
                            "Clip is not in the diagnostics animation catalog",
                        ));
                    }
                }
                .map_err(|error| Fault::new(Code::InternalError, error.to_string()))?;
                let key = format!("character/{}/animation", args.character_id);
                lease.restore(Some(vec![key.clone()]));
                let active = Arc::new(AtomicBool::new(true));
                lease.layers.insert(key.clone(), Arc::clone(&active));
                playback.diagnostic_playback = Some(DiagnosticPlayback {
                    id: args.clip_id,
                    clip: Arc::new(clip),
                    time: 0.0,
                    playing: true,
                    looping: args.r#loop,
                    active,
                    expires: Arc::clone(&lease.expires),
                });
                value(Applied {
                    sample,
                    applied_keys: vec![key],
                })
            }
            Call::Trigger(args) => {
                let lease = self.lease(id)?;
                if !(1..=10_000).contains(&args.duration_ms) {
                    return Err(Fault::new(
                        Code::InvalidRequest,
                        "Behavior duration must be 1–10000 ms",
                    ));
                }
                let mut playback = find(&args.character_id)
                    .ok_or_else(|| Fault::new(Code::NotFound, "Character is not loaded"))?;
                let key = format!("character/{}/behavior", args.character_id);
                lease.restore(Some(vec![key.clone()]));
                let active = Arc::new(AtomicBool::new(true));
                lease.layers.insert(key.clone(), Arc::clone(&active));
                playback.diagnostic_behavior = Some(DiagnosticInput {
                    value: args.behavior,
                    active,
                    expires: Arc::clone(&lease.expires),
                    until: Some(Instant::now() + Duration::from_millis(args.duration_ms)),
                });
                value(Applied {
                    sample,
                    applied_keys: vec![key],
                })
            }
            Call::Interaction(args) => {
                let lease = self.lease(id)?;
                let [x, y] = args.point.value.map(|value| value as f32);
                if !matches!(args.point.space, Space::DesktopLogicalPx)
                    || !x.is_finite()
                    || !y.is_finite()
                {
                    return Err(Fault::new(
                        Code::InvalidRequest,
                        "Expected finite desktopLogicalPx coordinates",
                    ));
                }
                let mut playback = find(&args.character_id)
                    .ok_or_else(|| Fault::new(Code::NotFound, "Character is not loaded"))?;
                let key = format!("character/{}/pointer", args.character_id);
                lease.restore(Some(vec![key.clone()]));
                let active = Arc::new(AtomicBool::new(true));
                lease.layers.insert(key.clone(), Arc::clone(&active));
                playback.diagnostic_pointer = Some(DiagnosticInput {
                    value: [x, y],
                    active,
                    expires: Arc::clone(&lease.expires),
                    until: None,
                });
                value(Applied {
                    sample,
                    applied_keys: vec![key],
                })
            }
            Call::Playback(args) => {
                self.lease(id)?;
                let mut playback = find(&args.character_id)
                    .ok_or_else(|| Fault::new(Code::NotFound, "Character is not loaded"))?;
                let selected = playback
                    .diagnostic_playback
                    .as_mut()
                    .filter(|layer| layer.active())
                    .ok_or_else(|| {
                        Fault::new(
                            Code::InvalidState,
                            "Select a temporary animation with animation.play first",
                        )
                    })?;
                match args.command {
                    PlaybackCommand::Pause => selected.playing = false,
                    PlaybackCommand::Resume => selected.playing = true,
                    PlaybackCommand::Seek { seconds } => {
                        if !seconds.is_finite()
                            || !(0.0..=selected.clip.duration).contains(&seconds)
                        {
                            return Err(Fault::new(
                                Code::InvalidRequest,
                                "Seek time exceeds the clip duration",
                            ));
                        }
                        selected.time = seconds;
                    }
                }
                value(Applied {
                    sample,
                    applied_keys: vec![format!("character/{}/animation", args.character_id)],
                })
            }
            _ => Err(Fault::new(
                Code::UnsupportedCapability,
                "Unsupported control",
            )),
        }
    }
}

fn ttl(args: LeaseArgs) -> api::Result<Duration> {
    if !(1000..=30_000).contains(&args.ttl_ms) {
        return Err(Fault::new(
            Code::InvalidRequest,
            "ttlMs must be between 1000 and 30000",
        ));
    }
    Ok(Duration::from_millis(args.ttl_ms))
}
