//! Managed renderer workers and placement on Linux Wayland.

use super::{frame::Frame, session::Host};
use crate::{
    app::{
        clip::Clip,
        content::selection::Selection,
        management::{FOOT_PLANT_STATUS, RENDERER_STATUS, active_character, character_key},
        preferences::{Store, root},
        rendering::Renderer,
    },
    management::Character,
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

fn worker_directory(id: &str) -> Result<std::path::PathBuf> {
    ensure!(
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()),
        "Invalid managed companion ID"
    );
    Ok(root()?.join("managed-renderers").join(id))
}

fn renderer_lock(directory: &std::path::Path) -> Result<Option<File>> {
    std::fs::create_dir_all(directory)?;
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

fn lifecycle_lock() -> Result<File> {
    let directory = root()?;
    std::fs::create_dir_all(&directory)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("managed-lifecycle.lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn world_directory() -> Result<std::path::PathBuf> {
    Ok(root()?.join("managed-renderers").join("world"))
}

pub(crate) fn start_shared_world() -> Result<()> {
    let _lifecycle = lifecycle_lock()?;
    let directory = world_directory()?;
    let Some(lock) = renderer_lock(&directory)? else {
        return Ok(());
    };
    let log = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(directory.join("managed-renderer.log"))?;
    drop(lock);
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--shared-world")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .context("launching shared world Wayland renderer")?;
    let pid_file = directory.join("managed-renderer.pid");
    let pid = child.id().to_string();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if std::fs::read_to_string(&pid_file).is_ok_and(|owner| owner.trim() == pid) {
            break;
        }
        if child.try_wait()?.is_some() && renderer_lock(&directory)?.is_none() {
            break;
        }
        if Instant::now() >= deadline {
            if child.try_wait()?.is_none() {
                child.kill()?;
                child.wait()?;
            }
            anyhow::bail!("Shared world renderer did not register its process");
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

pub(crate) fn start_managed(id: &str) -> Result<()> {
    let _lifecycle = lifecycle_lock()?;
    let directory = worker_directory(id)?;
    let Some(lock) = renderer_lock(&directory)? else {
        return Ok(());
    };
    let log = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(directory.join("managed-renderer.log"))?;
    let store = Store::user()?;
    store.set(
        &character_key(FOOT_PLANT_STATUS, id),
        &Option::<crate::management::FootPlantStatus>::None,
    )?;
    store.set(&character_key(RENDERER_STATUS, id), &"Starting renderer…")?;
    drop(lock);
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--managed-renderer", id])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
        .context("launching managed Wayland renderer")?;
    let pid_file = directory.join("managed-renderer.pid");
    let pid = child.id().to_string();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if std::fs::read_to_string(&pid_file).is_ok_and(|owner| owner.trim() == pid) {
            break;
        }
        if child.try_wait()?.is_some() && renderer_lock(&directory)?.is_none() {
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
    let _lifecycle = lifecycle_lock()?;
    let mut failure = None;
    let root = root()?;
    let workers = root.join("managed-renderers");
    if workers.is_dir() {
        for entry in std::fs::read_dir(workers)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str()
                && entry.file_type()?.is_dir()
                && !name.is_empty()
                && (name == "world" || name.bytes().all(|byte| byte.is_ascii_digit()))
            {
                let id = (name != "world").then_some(name);
                if let Err(error) = stop_worker(&entry.path(), id) {
                    failure.get_or_insert(error);
                }
            }
        }
    }
    if let Err(error) = stop_worker(&root, None) {
        failure.get_or_insert(error);
    }
    failure.map_or(Ok(()), Err)
}

fn stop_worker(directory: &std::path::Path, id: Option<&str>) -> Result<()> {
    if renderer_lock(directory)?.is_some() {
        return Ok(());
    }

    let pid_path = directory.join("managed-renderer.pid");
    let pid = std::fs::read_to_string(&pid_path)
        .context("Reading the managed renderer PID")?
        .trim()
        .parse::<i32>()?;
    let command_line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let executable = std::env::current_exe()?;
    let mut arguments = command_line.split(|byte| *byte == 0);
    let exe_ok = arguments.next() == Some(executable.as_os_str().as_encoded_bytes());
    let arg = arguments.next();
    let matches_worker = if let Some(id) = id {
        arg == Some(b"--managed-renderer") && arguments.next() == Some(id.as_bytes())
    } else {
        arg == Some(b"--shared-world") || arg == Some(b"--managed-renderer")
    };
    if exe_ok && matches_worker {
        match kill(Pid::from_raw(pid), Signal::SIGTERM) {
            Ok(()) | Err(nix::errno::Errno::ESRCH) => {}
            Err(error) => return Err(error).context("Stopping managed renderer"),
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let _lock = loop {
        if let Some(lock) = renderer_lock(directory)? {
            break lock;
        }
        ensure!(
            Instant::now() < deadline,
            "The managed renderer did not stop"
        );
        thread::sleep(Duration::from_millis(25));
    };
    let _ = std::fs::remove_file(pid_path);
    Store::user()?.set(
        &id.map_or_else(
            || RENDERER_STATUS.into(),
            |id| character_key(RENDERER_STATUS, id),
        ),
        &"Renderer stopped",
    )?;
    Ok(())
}

pub(crate) fn run_shared_world() -> Result<()> {
    let directory = world_directory()?;
    let Some(_lock) = renderer_lock(&directory)? else {
        return Ok(());
    };
    std::fs::write(
        directory.join("managed-renderer.pid"),
        std::process::id().to_string(),
    )?;
    let _pid_guard = PidFileGuard(directory.join("managed-renderer.pid"));
    super::world::run()
}

struct PidFileGuard(std::path::PathBuf);
impl Drop for PidFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn run_managed(id: &str) -> Result<()> {
    let directory = worker_directory(id)?;
    let Some(_lock) = renderer_lock(&directory)? else {
        return Ok(());
    };
    std::fs::write(
        directory.join("managed-renderer.pid"),
        std::process::id().to_string(),
    )?;
    let store = Store::user()?;
    let result = render_loop(&store, id);
    store.set(
        &character_key(FOOT_PLANT_STATUS, id),
        &Option::<crate::management::FootPlantStatus>::None,
    )?;
    match &result {
        Ok(()) => store.set(&character_key(RENDERER_STATUS, id), &"Renderer stopped")?,
        Err(error) => store.set(
            &character_key(RENDERER_STATUS, id),
            &format!("Could not render character: {error:#}"),
        )?,
    }
    let pid_path = directory.join("managed-renderer.pid");
    if std::fs::read_to_string(&pid_path)
        .ok()
        .is_some_and(|pid| pid.trim() == std::process::id().to_string())
    {
        let _ = std::fs::remove_file(pid_path);
    }
    result
}

fn render_loop(store: &Store, id: &str) -> Result<()> {
    loop {
        let Some(character) = active_character(store, id)?.0 else {
            return Ok(());
        };
        store.set(
            &character_key(RENDERER_STATUS, id),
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
        let mapping_overrides = character.settings.rig.mapping_overrides.clone();
        let model_gpu = crate::app::management::configured_model_gpu(store);
        let mut renderer = Renderer::with_lighting_and_gpu(
            model,
            Some(initial),
            character.settings.shared.foot_ik,
            None,
            character.settings.shared.lighting_technology,
            None,
            model_gpu.as_deref(),
        )?;
        crate::app::management::record_model_gpu_status(store, &renderer.gpu_status);
        renderer.set_manual_mapping_overrides(&mapping_overrides);
        renderer.set_lighting_settings(&character.settings.shared.lighting_settings, None);
        if !host.show(renderer, None, None, selection, Some(character))? {
            return Ok(());
        }
        store.set(
            &character_key(FOOT_PLANT_STATUS, id),
            &Option::<crate::management::FootPlantStatus>::None,
        )?;
        store.set(
            &character_key(RENDERER_STATUS, id),
            &"No character currently rendering",
        )?;
    }
}

pub(super) fn frame(
    character: &Character,
    output: String,
    logical_size: Option<(i32, i32)>,
    always_on_top: bool,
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
        always_on_top,
        foot_ik: Some(settings.shared.foot_ik),
        drag_gravity: Some(settings.shared.drag_gravity as f32),
        dance_lock_x: settings.shared.dance_lock_x,
        dance_lock_y: settings.shared.dance_lock_y,
        dance_lock_z: settings.shared.dance_lock_z,
        debug_ik: settings.debug_ik,
        debug_skeleton: settings.debug_skeleton,
        debug_gaze: settings.debug_gaze,
        avatar_scale: Some(settings.shared.size as f32 / 100.0),
        locomotion: super::behavior::locomotion_from_settings(settings),
        mouse_tracking: Some(settings.shared.follow_cursor),
        look_transition: Some(settings.shared.look_transition as f32),
    }
}
