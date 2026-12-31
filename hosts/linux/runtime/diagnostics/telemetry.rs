//! Bounded event streams. Producers record events only while subscribed.
use crate::diagnostics::{self as api, *};
use std::{
    collections::VecDeque,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicU8, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const STREAM_IDLE: Duration = Duration::from_secs(30);

const fn event_bit(event: Event) -> u8 {
    1 << (event as u8)
}

struct Stream {
    id: String,
    event_mask: u8,
    capacity: usize,
    touched: Instant,
    sequence: u64,
    queue: VecDeque<EventRecord>,
}

#[derive(Default)]
pub(super) struct Telemetry {
    streams: Mutex<Vec<Stream>>,
    subscribed_events: AtomicU8,
    changed: Condvar,
    next: AtomicUsize,
}

impl Telemetry {
    fn reap(&self, streams: &mut Vec<Stream>) {
        streams.retain(|stream| stream.touched.elapsed() < STREAM_IDLE);
        self.refresh_mask(streams);
    }

    fn refresh_mask(&self, streams: &[Stream]) {
        let mask = streams
            .iter()
            .fold(0, |mask, stream| mask | stream.event_mask);
        self.subscribed_events.store(mask, Ordering::Relaxed);
    }

    pub(super) fn open(&self, args: StreamArgs) -> api::Result<StreamOpened> {
        if args.events.is_empty() || args.events.len() > 7 || !(1..=4096).contains(&args.capacity) {
            return Err(Fault::new(
                Code::InvalidRequest,
                "Select 1–7 events and a capacity of 1–4096",
            ));
        }
        let mut streams = self.streams.lock().unwrap();
        self.reap(&mut streams);
        if streams.len() >= 4 {
            return Err(Fault::new(
                Code::Busy,
                "All four telemetry streams are in use",
            ));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed).to_string();
        streams.push(Stream {
            id: id.clone(),
            event_mask: args
                .events
                .into_iter()
                .fold(0, |mask, event| mask | event_bit(event)),
            capacity: args.capacity,
            touched: Instant::now(),
            sequence: 0,
            queue: VecDeque::with_capacity(args.capacity),
        });
        self.refresh_mask(&streams);
        Ok(StreamOpened {
            stream_id: id,
            next_after: 0,
        })
    }

    pub(super) fn read(&self, args: StreamRead) -> api::Result<StreamResult> {
        if !(1..=200).contains(&args.limit) || args.wait_ms > 1000 {
            return Err(Fault::new(
                Code::InvalidRequest,
                "limit must be 1–200 and waitMs 0–1000",
            ));
        }
        let deadline = Instant::now() + Duration::from_millis(args.wait_ms);
        let mut streams = self.streams.lock().unwrap();
        loop {
            self.reap(&mut streams);
            let stream = streams
                .iter_mut()
                .find(|stream| stream.id == args.stream_id)
                .ok_or_else(|| Fault::new(Code::NotFound, "Telemetry stream expired or closed"))?;
            stream.touched = Instant::now();
            let after = args.after.unwrap_or(0);
            if after > stream.sequence {
                return Err(Fault::new(
                    Code::InvalidRequest,
                    "Cursor is ahead of the stream",
                ));
            }
            if stream.sequence > after || Instant::now() >= deadline {
                let dropped = stream
                    .queue
                    .front()
                    .map_or(0, |record| record.sequence.saturating_sub(after + 1));
                let records: Vec<_> = stream
                    .queue
                    .iter()
                    .filter(|record| record.sequence > after)
                    .take(args.limit)
                    .cloned()
                    .collect();
                let next_after = records.last().map_or(after, |record| record.sequence);
                return Ok(StreamResult {
                    records,
                    dropped,
                    next_after,
                    closed: false,
                });
            }
            streams = self
                .changed
                .wait_timeout(streams, deadline.saturating_duration_since(Instant::now()))
                .unwrap()
                .0;
        }
    }

    pub(super) fn close(&self, id: &str) -> StreamClosed {
        let mut streams = self.streams.lock().unwrap();
        streams.retain(|stream| stream.id != id);
        self.reap(&mut streams);
        self.changed.notify_all();
        StreamClosed { closed: true }
    }

    pub(super) fn wants_window_timing(&self) -> bool {
        self.subscribed_events.load(Ordering::Relaxed) & event_bit(Event::WindowRevision) != 0
            || self.wants_presentation()
    }

    pub(super) fn wants_presentation(&self) -> bool {
        self.subscribed_events.load(Ordering::Relaxed)
            & (event_bit(Event::Presented) | event_bit(Event::Discarded))
            != 0
    }

    pub(super) fn push(
        &self,
        event: Event,
        sample: impl FnOnce() -> Sample,
        duration_ms: Option<f64>,
        error_sequence: Option<u64>,
    ) {
        let bit = event_bit(event);
        if self.subscribed_events.load(Ordering::Relaxed) & bit == 0 {
            return;
        }
        let mut streams = self.streams.lock().unwrap();
        self.reap(&mut streams);
        let mut interested = streams
            .iter_mut()
            .filter(|stream| stream.event_mask & bit != 0)
            .peekable();
        if interested.peek().is_none() {
            return;
        }
        let sample = sample();
        for stream in interested {
            stream.sequence += 1;
            if stream.queue.len() == stream.capacity {
                stream.queue.pop_front();
            }
            stream.queue.push_back(EventRecord {
                sequence: stream.sequence,
                sample: sample.clone(),
                event,
                duration_ms,
                error_sequence,
            });
        }
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_reports_overflow_and_only_records_selected_events() {
        let telemetry = Telemetry::default();
        let opened = telemetry
            .open(StreamArgs {
                events: vec![Event::RendererUpdate],
                capacity: 2,
            })
            .unwrap();
        let sample = || Sample {
            captured_at_unix_ms: 0,
            monotonic_ns: "0".into(),
            simulation_tick: None,
            renderer_update: Some(7),
            submission: None,
            presented_frame: None,
            presentation_time: None,
            output_id: None,
            window_revision: None,
            window_timing: None,
            submitted_monotonic_ns: None,
        };
        telemetry.push(
            Event::Submitted,
            || panic!("event outside the filter"),
            None,
            None,
        );
        for _ in 0..3 {
            telemetry.push(Event::RendererUpdate, sample, None, None);
        }
        let result = telemetry
            .read(StreamRead {
                stream_id: opened.stream_id.clone(),
                after: Some(0),
                limit: 2,
                wait_ms: 0,
            })
            .unwrap();
        assert_eq!(result.dropped, 1);
        assert_eq!(result.next_after, 3);
        assert_eq!(
            result
                .records
                .iter()
                .map(|record| record.sequence)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        telemetry.close(&opened.stream_id);
        telemetry.push(
            Event::RendererUpdate,
            || panic!("no subscribed streams"),
            None,
            None,
        );
    }
}
