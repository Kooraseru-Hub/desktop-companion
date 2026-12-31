//! Bounded opt-in benchmark measurements. File IO occurs after the renderer stops.
use std::{
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

const MAX_SAMPLES: usize = 8192;

pub(super) struct Profile {
    destination: PathBuf,
    started: Instant,
    samples: Vec<[u64; 2]>,
    dropped: usize,
}

impl Profile {
    pub(super) fn open() -> Option<Self> {
        let destination = PathBuf::from(std::env::var_os("DESKTOP_COMPANION_BENCHMARK_OUTPUT")?);
        if !destination.is_absolute() {
            eprintln!("DESKTOP_COMPANION_BENCHMARK_OUTPUT requires an absolute path");
            return None;
        }
        Some(Self {
            destination,
            started: Instant::now(),
            samples: Vec::with_capacity(MAX_SAMPLES),
            dropped: 0,
        })
    }

    pub(super) fn record(&mut self, duration: Duration) {
        if self.samples.len() == MAX_SAMPLES {
            self.dropped += 1;
            return;
        }
        self.samples.push([
            self.started.elapsed().as_nanos() as u64,
            duration.as_nanos() as u64,
        ]);
    }

    fn write(&self) -> anyhow::Result<()> {
        let directory = self
            .destination
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Missing profile directory"))?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(
            &mut file,
            &serde_json::json!({
                "clock": "rendererMonotonic",
                "unit": "nanoseconds",
                "columns": ["elapsed", "rendererUpdate"],
                "samples": self.samples,
                "dropped": self.dropped,
            }),
        )?;
        file.write_all(b"\n")?;
        file.persist(&self.destination)?;
        Ok(())
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if let Err(error) = self.write() {
            eprintln!("Could not save renderer benchmark: {error:#}");
        }
    }
}
