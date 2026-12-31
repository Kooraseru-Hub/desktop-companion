//! Off-thread adapter for an explicitly configured native compositor recorder.
use crate::diagnostics::{self as api, *};
use std::{
    fs::File,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(super) fn recorder() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(
        "DESKTOP_COMPANION_DIAGNOSTICS_COMPOSITOR_RECORDER",
    )?);
    (path.is_absolute() && path.is_file()).then_some(path)
}

pub(super) fn capture(
    recorder: PathBuf,
    desktop: DesktopState,
    args: CaptureArgs,
    deadline: Instant,
) -> api::Result<CaptureResult> {
    let [output] = desktop.outputs.as_slice() else {
        return Err(Fault::new(
            Code::UnsupportedCapability,
            "The recorder adapter requires exactly one compositor output",
        ));
    };
    if args.output_id.as_deref().is_some_and(|id| id != output.id) {
        return Err(Fault::new(
            Code::NotFound,
            "The requested compositor output is unavailable",
        ));
    }
    if args.after_submission.is_some_and(|after| {
        desktop
            .sample
            .submission
            .is_none_or(|current| current < after)
    }) {
        return Err(Fault::new(
            Code::InvalidState,
            "The requested renderer submission has not occurred",
        ));
    }
    let directory =
        tempfile::tempdir_in(super::root().map_err(capture_error)?).map_err(capture_error)?;
    let pixels = directory.path().join("frame.rgb");
    let metadata = directory.path().join("frame.times");
    let mut child = Command::new(recorder)
        .arg(&pixels)
        .arg(&metadata)
        .arg("1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(capture_error)?;
    loop {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Fault::new(
                Code::Timeout,
                "Compositor recorder did not finish",
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => return Err(capture_error(status)),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(capture_error(error));
            }
        }
    }
    let mut text = String::new();
    File::open(metadata)
        .map_err(capture_error)?
        .take(256)
        .read_to_string(&mut text)
        .map_err(capture_error)?;
    let fields = text
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(capture_error)?;
    let [0, _, timestamp, width, height] = fields.as_slice() else {
        return Err(capture_error("Expected one compositor frame"));
    };
    if *width == 0 || *height == 0 || *width > 1280 || *height > 720 {
        return Err(capture_error(
            "Compositor frame exceeds the capture size limit",
        ));
    }
    let size = width * height * 3;
    let mut bytes = Vec::new();
    File::open(pixels)
        .map_err(capture_error)?
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(capture_error)?;
    if bytes.len() as u64 != size {
        return Err(capture_error(
            "Compositor frame byte size does not match its dimensions",
        ));
    }
    let pixels = image::RgbImage::from_raw(*width as u32, *height as u32, bytes)
        .ok_or_else(|| capture_error("Compositor frame does not have the declared dimensions"))?;
    let mut sample = desktop.sample;
    let captured_at = timestamp / 1000;
    if let Ok(monotonic) = sample.monotonic_ns.parse::<u128>() {
        let elapsed = captured_at.saturating_sub(sample.captured_at_unix_ms);
        sample.monotonic_ns = (monotonic + u128::from(elapsed) * 1_000_000).to_string();
    }
    sample.captured_at_unix_ms = captured_at;
    if args.after_submission.is_none() {
        sample.renderer_update = None;
        sample.submission = None;
        sample.window_revision = None;
        sample.window_timing = None;
    }
    sample.output_id = Some(output.id.clone());
    let correlation = if args.after_submission.is_some() {
        "observedAfter"
    } else {
        "unmatched"
    };
    crate::debug_artifacts::save_pixels(
        sample,
        image::DynamicImage::ImageRgb8(pixels),
        CaptureSource::CompositorOutput,
        correlation,
    )
}

fn capture_error(error: impl std::fmt::Display) -> Fault {
    Fault::new(Code::CaptureFailed, error.to_string())
}
