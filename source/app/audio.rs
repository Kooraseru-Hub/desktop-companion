//! Audio playback controller for paired performance music using rodio.

use super::emotes::{AUDIO_DRIFT_THRESHOLD_SECONDS, AUDIO_RESEEK_COOLDOWN_MS, monotonic_now_ms};
use anyhow::{Context, Result};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    time::Duration,
};

/// Returns the audio file's total duration in seconds when reported by the decoder.
pub(crate) fn duration_seconds(path: &Path) -> Option<f64> {
    let file = File::open(path).ok()?;
    let source = Decoder::new(BufReader::new(file)).ok()?;
    source.total_duration().map(|d| d.as_secs_f64())
}

pub(crate) struct AudioPlayer {
    _stream: OutputStream,
    handle: OutputStreamHandle,
    sink: Option<Sink>,
    loaded_path: Option<PathBuf>,
    loaded_duration: Option<f64>,
    last_position: f64,
    last_speed: f32,
    last_reseek_ms: u64,
}

impl AudioPlayer {
    pub(crate) fn new() -> Result<Self> {
        let (stream, handle) = OutputStream::try_default().context("Opening audio output")?;
        Ok(Self {
            _stream: stream,
            handle,
            sink: None,
            loaded_path: None,
            loaded_duration: None,
            last_position: 0.0,
            last_speed: 1.0,
            last_reseek_ms: 0,
        })
    }

    pub(crate) fn loaded_duration(&self) -> Option<f64> {
        self.loaded_duration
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
        self.loaded_duration = None;
        self.last_position = 0.0;
        self.last_speed = 1.0;
        self.last_reseek_ms = 0;
    }

    /// Synchronizes audio playback to the centralized monotonic performance clock.
    ///
    /// During normal continuous playback, lets rodio decode smoothly without
    /// per-frame `try_seek()` calls (which cause crackling/corruption). Only seeks
    /// on explicit user seek/resume/loop-wrap or when drift exceeds
    /// `AUDIO_DRIFT_THRESHOLD_SECONDS` with a cooldown.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_clock(
        &mut self,
        path: Option<&Path>,
        playing: bool,
        position_seconds: Option<f64>,
        volume: f32,
        speed: f32,
        seek_hint: bool,
    ) -> Option<f64> {
        let Some(path) = path else {
            self.stop();
            return None;
        };
        let Some(target_pos) = position_seconds else {
            if let Some(sink) = &self.sink
                && !sink.is_paused()
            {
                sink.pause();
            }
            return self.position();
        };

        let now_ms = monotonic_now_ms();
        let clamped_speed = speed.clamp(0.1, 4.0);
        let path_changed = self.loaded_path.as_deref() != Some(path);
        let looped_back = target_pos + 0.5 < self.last_position;
        if path_changed
            || self.sink.is_none()
            || (looped_back && self.sink.as_ref().is_some_and(Sink::empty))
        {
            self.stop();
            let Ok(file) = File::open(path) else {
                return None;
            };
            let Ok(source) = Decoder::new(BufReader::new(file)) else {
                return None;
            };
            let total_dur = source.total_duration().map(|d| d.as_secs_f64());
            let Ok(sink) = Sink::try_new(&self.handle) else {
                return None;
            };
            sink.set_volume(volume.clamp(0.0, 1.0));
            sink.set_speed(clamped_speed);
            sink.append(source);
            if target_pos > 0.05 {
                let _ = sink.try_seek(Duration::from_secs_f64(target_pos));
            }
            if !playing {
                sink.pause();
            }
            self.sink = Some(sink);
            self.loaded_path = Some(path.to_path_buf());
            self.loaded_duration = total_dur;
            self.last_position = target_pos;
            self.last_speed = clamped_speed;
            self.last_reseek_ms = now_ms;
            return self.position();
        }

        if let Some(sink) = &self.sink {
            sink.set_volume(volume.clamp(0.0, 1.0));
            if (clamped_speed - self.last_speed).abs() > 0.001 {
                sink.set_speed(clamped_speed);
                self.last_speed = clamped_speed;
            }
            let drift = sink.get_pos().as_secs_f64() - target_pos;
            let cooldown_elapsed =
                now_ms.saturating_sub(self.last_reseek_ms) >= AUDIO_RESEEK_COOLDOWN_MS;
            let needs_seek = seek_hint
                || looped_back
                || (playing && cooldown_elapsed && drift.abs() > AUDIO_DRIFT_THRESHOLD_SECONDS);
            if needs_seek {
                let _ = sink.try_seek(Duration::from_secs_f64(target_pos.max(0.0)));
                self.last_reseek_ms = now_ms;
            }
            if playing {
                if sink.is_paused() {
                    sink.play();
                }
            } else if !sink.is_paused() {
                sink.pause();
            }
            self.last_position = target_pos;
            return Some(sink.get_pos().as_secs_f64());
        }
        None
    }

    #[allow(dead_code)]
    pub(crate) fn sync(
        &mut self,
        path: Option<&Path>,
        playing: bool,
        position_seconds: f64,
        volume: f32,
        seek_hint: bool,
    ) {
        let _ = self.sync_clock(
            path,
            playing,
            Some(position_seconds),
            volume,
            1.0,
            seek_hint,
        );
    }
}
