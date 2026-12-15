//! Lifecycle and placement for the single managed character on Linux Wayland.

use super::{frame::Frame, session::Host};
use crate::{
    app::{
        clip::Clip,
        content::selection::Selection,
        management::{FOOT_PLANT_STATUS, RENDERER_STATUS, active_character},
        navigation,
        preferences::{Store, root},
        rendering::Renderer,
    },
    management::{Behavior, BehaviorProfile, Character},
};
use anyhow::{Context, Result, ensure};
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use std::{
    fs::{File, OpenOptions, TryLockError},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn renderer_lock() -> Result<Option<File>> {
    let directory = root()?;
    std::fs::create_dir_all(&directory)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("managed-renderer.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

pub(crate) fn start_managed() -> Result<()> {
    let Some(lock) = renderer_lock()? else {
        return Ok(());
    };
    let log = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(root()?.join("managed-renderer.log"))?;
    let store = Store::user()?;
    store.set(
        FOOT_PLANT_STATUS,
        &Option::<crate::management::FootPlantStatus>::None,
    )?;
    store.set(RENDERER_STATUS, &"Starting renderer…")?;
    drop(lock);
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--managed-renderer")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .context("launching managed Wayland renderer")?;
    let pid_file = root()?.join("managed-renderer.pid");
    let pid = child.id().to_string();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if std::fs::read_to_string(&pid_file).is_ok_and(|owner| owner.trim() == pid) {
            break;
        }
        if child.try_wait()?.is_some() && renderer_lock()?.is_none() {
            break;
        }
        if Instant::now() >= deadline {
            if child.try_wait()?.is_none() {
                child.kill()?;
                child.wait()?;
            }
            anyhow::bail!("Managed renderer did not register its process");
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

pub(crate) fn stop_managed() -> Result<()> {
    if renderer_lock()?.is_some() {
        return Ok(());
    }

    let pid_path = root()?.join("managed-renderer.pid");
    let pid = std::fs::read_to_string(&pid_path)
        .context("Reading the managed renderer PID")?
        .trim()
        .parse::<i32>()?;
    let command_line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let executable = std::env::current_exe()?;
    let mut arguments = command_line.split(|byte| *byte == 0);
    if arguments.next() == Some(executable.as_os_str().as_encoded_bytes())
        && arguments.next() == Some(b"--managed-renderer")
        && arguments.next() == Some(b"")
    {
        match kill(Pid::from_raw(pid), Signal::SIGTERM) {
            Ok(()) | Err(nix::errno::Errno::ESRCH) => {}
            Err(error) => return Err(error).context("Stopping managed renderer"),
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let _lock = loop {
        if let Some(lock) = renderer_lock()? {
            break lock;
        }
        ensure!(
            Instant::now() < deadline,
            "The managed renderer did not stop"
        );
        thread::sleep(Duration::from_millis(25));
    };
    let _ = std::fs::remove_file(pid_path);
    Store::user()?.set(RENDERER_STATUS, &"Renderer stopped")?;
    Ok(())
}

pub(crate) fn run_managed() -> Result<()> {
    let Some(_lock) = renderer_lock()? else {
        return Ok(());
    };
    std::fs::write(
        root()?.join("managed-renderer.pid"),
        std::process::id().to_string(),
    )?;
    let store = Store::user()?;
    let result = render_loop(&store);
    store.set(
        FOOT_PLANT_STATUS,
        &Option::<crate::management::FootPlantStatus>::None,
    )?;
    match &result {
        Ok(()) => store.set(RENDERER_STATUS, &"Renderer stopped")?,
        Err(error) => store.set(
            RENDERER_STATUS,
            &format!("Could not render character: {error:#}"),
        )?,
    }
    let pid_path = root()?.join("managed-renderer.pid");
    if std::fs::read_to_string(&pid_path)
        .ok()
        .is_some_and(|pid| pid.trim() == std::process::id().to_string())
    {
        let _ = std::fs::remove_file(pid_path);
    }
    result
}

fn render_loop(store: &Store) -> Result<()> {
    loop {
        let Some(character) = active_character(store)?.0 else {
            thread::sleep(Duration::from_millis(250));
            continue;
        };
        store.set(
            RENDERER_STATUS,
            &format!("Loading {}…", character.identity.name),
        )?;
        let mut selection = Selection::default();
        selection.request(character.identity.model.clone().into());
        let model = selection.prepare(store)?.with_context(|| {
            selection.failure.as_ref().map_or_else(
                || "No model was loaded".into(),
                |failure| failure.detail.clone(),
            )
        })?;
        let host = Host::connect()?;
        let mut initial = Clip::bundled_idle()?;
        initial.demo = false;
        let renderer =
            Renderer::with_reference(model, Some(initial), character.settings.foot_ik, None)?;
        if !host.show(renderer, None, None, selection, Some(character))? {
            return Ok(());
        }
        store.set(
            FOOT_PLANT_STATUS,
            &Option::<crate::management::FootPlantStatus>::None,
        )?;
        store.set(RENDERER_STATUS, &"No character currently rendering")?;
    }
}

pub(super) fn frame(
    character: &Character,
    output: String,
    logical_size: Option<(i32, i32)>,
) -> Frame {
    let settings = &character.settings;
    let (output_width, output_height) = logical_size.unwrap_or((1920, 1080));
    let width = output_width.max(64) as u32;
    let height = output_height.max(64) as u32;
    Frame {
        output,
        x: 0,
        y: 0,
        width,
        height,
        enabled: true,
        foot_ik: Some(settings.foot_ik),
        debug_ik: settings.debug_ik,
        debug_skeleton: settings.debug_skeleton,
        debug_gaze: settings.debug_gaze,
        avatar_scale: Some(settings.size as f32 / 100.0),
        locomotion: (settings.shared.behavior == Behavior::Roam).then(|| navigation::Behavior {
            speed: settings.shared.roaming_speed as f32,
            idle_min: if settings.shared.behavior_profile == BehaviorProfile::Ambient {
                25.0
            } else {
                10.0
            },
            idle_max: if settings.shared.behavior_profile == BehaviorProfile::Ambient {
                45.0
            } else {
                20.0
            },
            ..Default::default()
        }),
        mouse_tracking: Some(settings.shared.follow_cursor),
        look_transition: Some(settings.shared.look_transition as f32),
    }
}
