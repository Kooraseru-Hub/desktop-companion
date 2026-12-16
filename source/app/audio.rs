//! Audio playback controller for paired dance music using rodio.

use anyhow::{Context, Result};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) struct AudioPlayer {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    sink: Option<Sink>,
    loaded_path: Option<PathBuf>,
    last_position: f64,
}

impl AudioPlayer {
    pub(crate) fn new() -> Result<Self> {
        let (stream, handle) = OutputStream::try_default().context("Opening audio output")?;
        Ok(Self {
            _stream: stream,
            handle,
            sink: None,
            loaded_path: None,
            last_position: 0.0,
        })
    }

    pub(crate) fn position(&self) -> Option<f64> {
        self.sink
            .as_ref()
            .filter(|sink| !sink.empty())
            .map(|sink| sink.get_pos().as_secs_f64())
    }

    pub(crate) fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.loaded_path = None;
        self.last_position = 0.0;
    }

    pub(crate) fn sync(
        &mut self,
        path: Option<&Path>,
        playing: bool,
        position_seconds: f64,
        volume: f32,
        seek_hint: bool,
    ) {
        let Some(path) = path else {
            self.stop();
            return;
        };

        let path_changed = self.loaded_path.as_deref() != Some(path);
        if path_changed || self.sink.is_none() {
            self.stop();
            let Ok(file) = File::open(path) else {
                return;
            };
            let Ok(source) = Decoder::new(BufReader::new(file)) else {
                return;
            };
            let Ok(sink) = Sink::try_new(&self.handle) else {
                return;
            };
            sink.set_volume(volume.clamp(0.0, 1.0));
            sink.append(source);
            if position_seconds > 0.05 {
                let _ = sink.try_seek(Duration::from_secs_f64(position_seconds));
            }
            if !playing {
                sink.pause();
            }
            self.sink = Some(sink);
            self.loaded_path = Some(path.to_path_buf());
            self.last_position = position_seconds;
            return;
        }

        if let Some(sink) = &self.sink {
            sink.set_volume(volume.clamp(0.0, 1.0));
            if seek_hint || (position_seconds - self.last_position).abs() > 0.6 {
                let _ = sink.try_seek(Duration::from_secs_f64(position_seconds.max(0.0)));
            }
            if playing {
                if sink.is_paused() {
                    sink.play();
                }
            } else if !sink.is_paused() {
                sink.pause();
            }
            self.last_position = position_seconds;
        }
    }
}
