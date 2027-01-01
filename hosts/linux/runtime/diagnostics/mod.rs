//! Linux socket adapter. Only renderer state and requests cross onto its event loop.
mod compositor;
#[path = "../../../../source/diagnostics/inspection.rs"]
mod inspection;
#[path = "../../../../source/diagnostics/telemetry.rs"]
mod telemetry;

pub(super) use inspection::{Actor, AppliedOcclusion, attachment_offset, desktop, inspect};
use telemetry::Telemetry;

use crate::diagnostics::{self as api, *};
use calloop::{LoopHandle, channel};
use std::{
    collections::VecDeque,
    fs::{self, DirBuilder, Permissions},
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_REQUEST: u64 = 32 * 1024;
const MAX_RESPONSE: u64 = 8 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(2);
enum Job {
    Invoke {
        call: Call,
        lease: Option<String>,
        deadline: Instant,
        reply: mpsc::SyncSender<api::Result<serde_json::Value>>,
    },
    Capture(mpsc::SyncSender<api::Result<(Sample, bevy::image::Image)>>),
}

pub(super) type CaptureReply = mpsc::SyncSender<api::Result<(Sample, bevy::image::Image)>>;

pub(crate) fn root() -> anyhow::Result<PathBuf> {
    let runtime = PathBuf::from(
        std::env::var_os("XDG_RUNTIME_DIR")
            .ok_or_else(|| anyhow::anyhow!("XDG_RUNTIME_DIR is required for live diagnostics"))?,
    );
    anyhow::ensure!(runtime.is_absolute(), "XDG_RUNTIME_DIR must be absolute");
    let parent = fs::symlink_metadata(&runtime)?;
    anyhow::ensure!(
        parent.is_dir() && parent.mode() & 0o077 == 0,
        "XDG_RUNTIME_DIR must be private"
    );
    let root = runtime.join("dc-debug");
    match DirBuilder::new().mode(0o700).create(&root) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let metadata = fs::symlink_metadata(&root)?;
    anyhow::ensure!(
        metadata.is_dir() && metadata.uid() == parent.uid() && metadata.mode() & 0o077 == 0,
        "Diagnostics directory must be private"
    );
    Ok(root)
}

pub(super) struct Live {
    path: PathBuf,
    running: Arc<AtomicBool>,
    telemetry: Arc<Telemetry>,
    started: Instant,
    update: u64,
    submission: u64,
    window_revision: Option<u64>,
    window_timing: Option<WindowTiming>,
    presented: u64,
    discarded: u64,
    last_update_ms: Option<f64>,
    capture_entity: Option<bevy::prelude::Entity>,
    errors: VecDeque<RuntimeError>,
    error_sequence: u64,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        let _ = UnixStream::connect(&self.path);
        let _ = fs::remove_file(&self.path);
    }
}

impl Live {
    pub(super) fn attach<State: 'static>(
        handle: LoopHandle<'_, State>,
        mode: &str,
        inspect: impl Fn(&mut State, Call, Option<&str>) -> api::Result<serde_json::Value> + 'static,
        capture: impl Fn(&mut State, CaptureReply) + 'static,
    ) -> Option<Self> {
        if std::env::var_os("DESKTOP_COMPANION_LIVE_DEBUG").as_deref() != Some("1".as_ref()) {
            return None;
        }
        match Self::bind(handle, mode, inspect, capture) {
            Ok(live) => Some(live),
            Err(error) => {
                eprintln!("Live diagnostics unavailable: {error:#}");
                None
            }
        }
    }

    fn bind<State: 'static>(
        handle: LoopHandle<'_, State>,
        mode: &str,
        inspect: impl Fn(&mut State, Call, Option<&str>) -> api::Result<serde_json::Value> + 'static,
        capture: impl Fn(&mut State, CaptureReply) + 'static,
    ) -> anyhow::Result<Self> {
        let pid = std::process::id();
        let id = format!(
            "{pid}-{:x}",
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        );
        let path = root()?.join(format!("{id}.sock"));
        let listener = UnixListener::bind(&path)?;
        let live = Self {
            path,
            running: Arc::new(AtomicBool::new(true)),
            telemetry: Arc::default(),
            started: Instant::now(),
            update: 0,
            submission: 0,
            window_revision: None,
            window_timing: None,
            presented: 0,
            discarded: 0,
            last_update_ms: None,
            capture_entity: None,
            errors: VecDeque::new(),
            error_sequence: 0,
        };
        fs::set_permissions(&live.path, Permissions::from_mode(0o600))?;
        let (sender, receiver) = channel::sync_channel::<Job>(8);
        handle
            .insert_source(receiver, move |event, _, state| match event {
                channel::Event::Msg(Job::Invoke {
                    call,
                    lease,
                    deadline,
                    reply,
                }) => {
                    let result = if Instant::now() < deadline {
                        inspect(state, call, lease.as_deref())
                    } else {
                        Err(Fault::new(Code::Timeout, "Request expired before dispatch"))
                    };
                    let _ = reply.try_send(result);
                }
                channel::Event::Msg(Job::Capture(reply)) => capture(state, reply),
                channel::Event::Closed => {}
            })
            .map_err(|error| anyhow::anyhow!("registering diagnostics source: {error}"))?;
        let instance = Arc::new(Instance {
            id,
            pid,
            mode: mode.into(),
            platform: "linux".into(),
            runtime_version: env!("CARGO_PKG_VERSION").into(),
        });
        let (connections, accepted) = mpsc::sync_channel::<UnixStream>(8);
        let accepted = Arc::new(Mutex::new(accepted));
        for index in 0..6 {
            let accepted = Arc::clone(&accepted);
            let sender = sender.clone();
            let instance = Arc::clone(&instance);
            let telemetry = Arc::clone(&live.telemetry);
            thread::Builder::new()
                .name(format!("diagnostics-{index}"))
                .spawn(move || {
                    loop {
                        let next = accepted.lock().unwrap().recv();
                        let Ok(stream) = next else { break };
                        let _ = serve(stream, &instance, &telemetry, &sender);
                    }
                })?;
        }
        let running = Arc::clone(&live.running);
        thread::Builder::new()
            .name("diagnostics-listener".into())
            .spawn(move || {
                while let Ok((stream, _)) = listener.accept() {
                    if !running.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = connections.try_send(stream);
                }
            })?;
        Ok(live)
    }

    pub(super) fn sample(&self) -> Sample {
        Sample {
            captured_at_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            monotonic_ns: self.started.elapsed().as_nanos().to_string(),
            simulation_tick: None,
            renderer_update: Some(self.update),
            submission: (self.submission > 0).then_some(self.submission),
            presented_frame: None,
            presentation_time: None,
            output_id: None,
            window_revision: self.window_revision,
            window_timing: self.window_timing.clone(),
            submitted_monotonic_ns: None,
        }
    }

    pub(super) fn note_window_revision(&mut self, windows: Option<&super::cursor::WindowSnapshot>) {
        let revision = windows.and_then(|snapshot| snapshot.revision);
        let new_revision = revision.is_some() && revision != self.window_revision;
        if revision != self.window_revision {
            self.window_timing = if self.telemetry.wants_window_timing() {
                windows.map(|snapshot| snapshot.timing(self.started))
            } else {
                None
            };
        }
        self.window_revision = revision;
        if new_revision {
            self.telemetry
                .push(Event::WindowRevision, || self.sample(), None, None);
        }
    }

    pub(super) fn updated(
        &mut self,
        elapsed: Duration,
        windows: Option<&super::cursor::WindowSnapshot>,
    ) {
        self.update += 1;
        let revision = windows.and_then(|snapshot| snapshot.revision);
        self.last_update_ms = Some(elapsed.as_secs_f64() * 1000.0);
        let new_revision = revision.is_some() && revision != self.window_revision;
        if revision != self.window_revision {
            self.window_timing = if self.telemetry.wants_window_timing() {
                windows.map(|snapshot| snapshot.timing(self.started))
            } else {
                None
            };
        }
        self.window_revision = revision;
        self.telemetry.push(
            Event::RendererUpdate,
            || self.sample(),
            self.last_update_ms,
            None,
        );
        if new_revision {
            self.telemetry
                .push(Event::WindowRevision, || self.sample(), None, None);
        }
    }

    pub(super) fn pending_presentation(
        &self,
        output_id: impl FnOnce() -> Option<String>,
    ) -> Option<Sample> {
        if !self.telemetry.wants_presentation() {
            return None;
        }
        let mut sample = self.sample();
        sample.output_id = output_id();
        sample.submission = Some(self.submission + 1);
        sample.submitted_monotonic_ns = Some(sample.monotonic_ns.clone());
        Some(sample)
    }

    pub(super) fn presentation(
        &mut self,
        mut contribution: Sample,
        presented: bool,
        time: Option<PresentationTime>,
    ) {
        let current = self.sample();
        contribution.captured_at_unix_ms = current.captured_at_unix_ms;
        contribution.monotonic_ns = current.monotonic_ns;
        if presented {
            self.presented += 1;
            contribution.presented_frame = Some(self.presented);
            contribution.presentation_time = time;
        } else {
            self.discarded += 1;
        }
        let event = if presented {
            Event::Presented
        } else {
            Event::Discarded
        };
        self.telemetry.push(event, || contribution, None, None);
    }

    pub(super) fn request_capture(
        &mut self,
        world: &mut bevy::prelude::World,
        target: Option<bevy::prelude::Handle<bevy::image::Image>>,
        reply: CaptureReply,
    ) {
        use bevy::{
            prelude::On,
            render::view::screenshot::{Screenshot, ScreenshotCaptured},
        };
        if self
            .capture_entity
            .is_some_and(|entity| world.get_entity(entity).is_ok())
        {
            let _ = reply.try_send(Err(Fault::new(
                Code::Busy,
                "A renderer capture is already pending",
            )));
            return;
        }
        let Some(target) = target else {
            let _ = reply.try_send(Err(Fault::new(
                Code::Unavailable,
                "Renderer target is not ready",
            )));
            return;
        };
        let mut sample = self.sample();
        sample.renderer_update = None;
        sample.submission = None;
        sample.window_revision = None;
        sample.window_timing = None;
        let origin = self.started;
        self.capture_entity = Some(
            world
                .spawn(Screenshot::image(target))
                .observe(move |event: On<ScreenshotCaptured>| {
                    let mut captured = sample.clone();
                    captured.captured_at_unix_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    captured.monotonic_ns = origin.elapsed().as_nanos().to_string();
                    let _ = reply.try_send(Ok((captured, event.image.clone())));
                })
                .id(),
        );
    }

    pub(super) fn error(&mut self, subsystem: &str, code: &str, message: String) {
        self.error_sequence += 1;
        let sample = self.sample();
        if self.errors.len() == 128 {
            self.errors.pop_front();
        }
        self.errors.push_back(RuntimeError {
            sequence: self.error_sequence,
            at_unix_ms: sample.captured_at_unix_ms,
            subsystem: subsystem.into(),
            code: code.into(),
            message: message.chars().take(2048).collect(),
        });
        self.telemetry.push(
            Event::RuntimeError,
            || sample,
            None,
            Some(self.error_sequence),
        );
    }

    pub(super) fn errors(&self, args: ErrorsArgs) -> api::Result<serde_json::Value> {
        if !(1..=100).contains(&args.limit) {
            return Err(Fault::new(
                Code::InvalidRequest,
                "Error limit must be 1–100",
            ));
        }
        let after = args.after.unwrap_or(0);
        let entries: Vec<_> = self
            .errors
            .iter()
            .filter(|error| error.sequence > after)
            .take(args.limit)
            .cloned()
            .collect();
        let next_after = entries.last().map_or(after, |error| error.sequence);
        let truncated = self
            .errors
            .front()
            .is_some_and(|error| error.sequence > after.saturating_add(1));
        value(ErrorsResult {
            sample: self.sample(),
            entries,
            next_after,
            truncated,
        })
    }

    pub(super) fn performance(&self) -> api::Result<serde_json::Value> {
        value(PerformanceState {
            sample: self.sample(),
            last_update_ms: self.last_update_ms,
            last_submit_ms: None,
            presented_frames: (self.presented > 0).then_some(self.presented),
            discarded_submissions: (self.presented + self.discarded > 0).then_some(self.discarded),
        })
    }

    pub(super) fn submitted(&mut self) {
        self.submission += 1;
        self.telemetry
            .push(Event::Submitted, || self.sample(), None, None);
    }
}

fn read_line(stream: &UnixStream, limit: u64) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    BufReader::new(stream)
        .take(limit + 1)
        .read_until(b'\n', &mut bytes)?;
    anyhow::ensure!(
        bytes.len() as u64 <= limit && bytes.last() == Some(&b'\n'),
        "Incomplete or oversized JSON frame"
    );
    Ok(bytes)
}

fn write_line(mut stream: &UnixStream, value: &impl serde::Serialize) -> anyhow::Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    anyhow::ensure!(
        bytes.len() as u64 <= MAX_RESPONSE,
        "Oversized JSON response"
    );
    stream.write_all(&bytes)?;
    Ok(())
}

fn serve(
    stream: UnixStream,
    instance: &Instance,
    telemetry: &Telemetry,
    sender: &channel::SyncSender<Job>,
) -> anyhow::Result<()> {
    stream.set_read_timeout(Some(DEADLINE))?;
    stream.set_write_timeout(Some(DEADLINE))?;
    let request = read_line(&stream, MAX_REQUEST)
        .and_then(|bytes| Ok(serde_json::from_slice::<Request>(&bytes)?));
    let reply = match request {
        Ok(request) => {
            let id = (!request.id.is_empty() && request.id.len() <= 64).then(|| request.id.clone());
            let result = if id.is_none() {
                Err(Fault::new(
                    Code::InvalidRequest,
                    "id must contain 1–64 bytes",
                ))
            } else {
                dispatch(request, instance, telemetry, sender)
            };
            respond(id, result)
        }
        Err(error) => respond(
            None,
            Err(Fault::new(Code::InvalidRequest, error.to_string())),
        ),
    };
    write_line(&stream, &reply)
}

fn dispatch(
    request: Request,
    instance: &Instance,
    telemetry: &Telemetry,
    sender: &channel::SyncSender<Job>,
) -> api::Result<serde_json::Value> {
    if request.version != VERSION {
        return Err(Fault::new(
            Code::UnsupportedVersion,
            "Only diagnostics version 1 is supported",
        ));
    }
    if request.target.as_deref() != Some(instance.id.as_str()) {
        return Err(Fault::new(
            Code::Unavailable,
            "The requested renderer instance is not here",
        ));
    }
    let controls_enabled =
        std::env::var_os("DESKTOP_COMPANION_LIVE_DEBUG_CONTROL").as_deref() == Some("1".as_ref());
    match Call::decode(&request.op, request.args)? {
        Call::ListInstances(_) => value(Instances {
            instances: vec![instance.clone()],
        }),
        Call::Capabilities(_) => value(Capabilities {
            operations: registry()
                .into_iter()
                .filter(|operation| controls_enabled || operation.access == "read")
                .collect(),
            controls_enabled,
            capture_sources: if compositor::recorder().is_some() {
                vec![
                    CaptureSource::RendererOutput,
                    CaptureSource::CompositorOutput,
                ]
            } else {
                vec![CaptureSource::RendererOutput]
            },
        }),
        Call::OpenStream(args) => value(telemetry.open(args)?),
        Call::ReadStream(args) => value(telemetry.read(args)?),
        Call::CloseStream(args) => value(telemetry.close(&args.stream_id)),
        Call::Capture(args) => {
            if args.source == CaptureSource::CompositorOutput {
                let deadline = Instant::now() + Duration::from_secs(4);
                let recorder = compositor::recorder().ok_or_else(|| {
                    Fault::new(
                        Code::UnsupportedCapability,
                        "This host has no compositor recorder configured",
                    )
                })?;
                let desktop = api::parse::<DesktopState>(invoke_renderer(
                    sender,
                    Call::Desktop(Empty {}),
                    None,
                    Instant::now() + DEADLINE,
                )?)?;
                return value(compositor::capture(recorder, desktop, args, deadline)?);
            }
            if args.output_id.is_some() || args.after_submission.is_some() {
                return Err(Fault::new(
                    Code::UnsupportedCapability,
                    "Only uncorrelated renderer output capture is supported here",
                ));
            }
            let (reply, result) = mpsc::sync_channel(1);
            enqueue(sender, Job::Capture(reply))?;
            let (sample, image) = result
                .recv_timeout(Duration::from_secs(4))
                .map_err(|_| Fault::new(Code::Timeout, "Renderer capture did not finish"))??;
            value(crate::debug_artifacts::save(sample, image)?)
        }
        Call::ReadArtifact(args) => value(crate::debug_artifacts::read(args)?),
        call => {
            let control = is_control(&call);
            if control && !controls_enabled {
                return Err(Fault::new(
                    Code::ControlDisabled,
                    "Renderer controls are disabled",
                ));
            }
            invoke_renderer(sender, call, request.lease, Instant::now() + DEADLINE)
        }
    }
}

fn invoke_renderer(
    sender: &channel::SyncSender<Job>,
    call: Call,
    lease: Option<String>,
    deadline: Instant,
) -> api::Result<serde_json::Value> {
    let control = is_control(&call);
    let (reply, result) = mpsc::sync_channel(1);
    enqueue(
        sender,
        Job::Invoke {
            call,
            lease,
            deadline,
            reply,
        },
    )?;
    result
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| {
            let mut error = Fault::new(Code::Timeout, "Renderer did not answer");
            if control {
                error.details = serde_json::json!({"completion":"unknown"});
            }
            error
        })?
}

pub(super) fn is_control(call: &Call) -> bool {
    call.access() != "read"
}

fn enqueue(sender: &channel::SyncSender<Job>, job: Job) -> api::Result<()> {
    sender.try_send(job).map_err(|error| match error {
        mpsc::TrySendError::Full(_) => Fault::new(Code::Busy, "Renderer diagnostics queue is full"),
        mpsc::TrySendError::Disconnected(_) => Fault::new(Code::Unavailable, "Renderer has exited"),
    })
}

pub(crate) fn invoke(request: &Request) -> anyhow::Result<Response> {
    let id = request
        .target
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("A renderer target is required"))?;
    anyhow::ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "Invalid renderer ID"
    );
    let stream = UnixStream::connect(root()?.join(format!("{id}.sock")))?;
    let deadline = if request.op == "evidence.capture" {
        Duration::from_secs(5)
    } else {
        DEADLINE + Duration::from_millis(250)
    };
    stream.set_read_timeout(Some(deadline))?;
    stream.set_write_timeout(Some(DEADLINE))?;
    let bytes = serde_json::to_vec(request)?;
    anyhow::ensure!((bytes.len() as u64) < MAX_REQUEST, "Oversized JSON request");
    (&stream).write_all(&bytes)?;
    (&stream).write_all(b"\n")?;
    let response: Response = serde_json::from_slice(&read_line(&stream, MAX_RESPONSE)?)?;
    match &response {
        Response::Success {
            id,
            version,
            ok: true,
            ..
        } if id == &request.id && *version == VERSION => {}
        Response::Failure {
            id: Some(id),
            version,
            ok: false,
            ..
        } if id == &request.id && *version == VERSION => {}
        _ => anyhow::bail!("Renderer response does not match the request"),
    }
    Ok(response)
}

pub(crate) fn discover() -> anyhow::Result<Instances> {
    let mut instances = Vec::new();
    for entry in fs::read_dir(root()?)?.take(128) {
        let entry = entry?;
        let path = entry.path();
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if path.extension().is_none_or(|extension| extension != "sock") {
            continue;
        }
        let request = Request {
            version: VERSION,
            id: "discover".into(),
            target: Some(id.into()),
            lease: None,
            op: "instance.list".into(),
            args: serde_json::json!({}),
        };
        if let Ok(Response::Success { result, .. }) = invoke(&request)
            && let Ok(result) = serde_json::from_value::<Instances>(result)
        {
            instances.extend(
                result
                    .instances
                    .into_iter()
                    .filter(|instance| instance.id == id),
            );
        }
    }
    instances.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Instances { instances })
}
