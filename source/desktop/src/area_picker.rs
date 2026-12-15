//! Uses the same Spectacle region selector as the Plasma controls.

use crate::contract::WanderArea;
use std::{
    fs,
    process::{Command, Stdio},
    time::Duration,
};

pub(super) fn pick() -> Result<Option<WanderArea>, String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let config = temp.path().join("spectaclerc");
    let capture = temp.path().join("selection.png");
    fs::write(
        &config,
        "[General]\nrememberSelectionRect=Always\nclipboardGroup=PostScreenshotDoNothing\n",
    )
    .map_err(|error| error.to_string())?;

    // Give the compositor time to hide the settings window before capturing.
    std::thread::sleep(Duration::from_millis(250));
    let status = Command::new("spectacle")
        .env("XDG_CONFIG_HOME", temp.path())
        .args([
            "--new-instance",
            "--region",
            "--background",
            "--nonotify",
            "--output",
        ])
        .arg(&capture)
        .stdin(Stdio::null())
        .status()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "Install Spectacle to select a wander area.".into()
            } else {
                format!("Could not open the area picker: {error}")
            }
        })?;
    if !status.success() || !capture.is_file() {
        return Ok(None);
    }
    let config = fs::read_to_string(config).map_err(|error| error.to_string())?;
    let rect = config
        .lines()
        .skip_while(|line| *line != "[GuiConfig]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("selectionRect="))
        .and_then(|rect| {
            let mut parts = rect.split(',').map(|part| part.trim().parse::<f64>().ok());
            let bounds = [
                parts.next()??,
                parts.next()??,
                parts.next()??,
                parts.next()??,
            ];
            (parts.next().is_none() && bounds.iter().all(|value| value.is_finite()))
                .then_some(bounds)
        })
        .ok_or("Spectacle did not return the selected rectangle.")?;
    let [left, top, width, height] = rect;
    let width = ((left + width).ceil() - left.floor()) as u32;
    let height = ((top + height).ceil() - top.floor()) as u32;
    if !(160..=8192).contains(&width) || !(180..=8192).contains(&height) {
        return Err("Choose an area between 160 × 180 and 8192 × 8192 logical pixels.".into());
    }
    Ok(Some(WanderArea {
        x: left.floor() as i32,
        y: top.floor() as i32,
        width,
        height,
    }))
}
