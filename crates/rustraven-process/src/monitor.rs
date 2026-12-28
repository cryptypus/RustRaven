use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use rustraven_core::{ProcessKey, Timestamp};
use rustraven_platform::{PlatformError, ProcessReader, RawProcess};

use crate::{ProcessSnapshot, key_of, link};

/// Windows counts processor time in steps of about 16 ms, so shorter periods would show
/// little more than chance.
const SHORTEST_PERIOD: Duration = Duration::from_millis(250);
const IDLE_PID: u32 = 0;

/// Takes snapshots that include processor use since the previous one.
#[derive(Default)]
pub struct ProcessMonitor {
    reader: ProcessReader,
    measured: Option<Measurement>,
}

struct Measurement {
    at: Instant,
    samples: HashMap<ProcessKey, Sample>,
}

#[derive(Clone, Copy)]
struct Sample {
    cpu_time: u64,
    percent: Option<f32>,
}

impl ProcessMonitor {
    pub fn take(&mut self) -> Result<ProcessSnapshot, PlatformError> {
        let raw = self.reader.read()?;
        let taken_at = Timestamp::now();
        self.measure(
            &raw,
            Instant::now(),
            rustraven_platform::logical_processors(),
        );
        let samples = self.measured.as_ref().map(|m| &m.samples);
        Ok(ProcessSnapshot {
            taken_at,
            processes: link(raw, |process| samples?.get(&key_of(process))?.percent),
        })
    }

    /// Keeps the last result when the period since then is too short.
    fn measure(&mut self, raw: &[RawProcess], now: Instant, processors: u32) {
        let elapsed = self.measured.as_ref().map(|m| now.duration_since(m.at));
        if elapsed.is_some_and(|elapsed| elapsed < SHORTEST_PERIOD) {
            return;
        }
        let sample = |process: &RawProcess| {
            let key = key_of(process);
            let before = self.measured.as_ref().and_then(|m| m.samples.get(&key));
            let percent = before
                .zip(elapsed)
                .filter(|_| process.pid != IDLE_PID && key.created_filetime.is_some())
                .map(|(before, elapsed)| {
                    let used = process.cpu_time.saturating_sub(before.cpu_time) as f64 / 1e7;
                    let available = elapsed.as_secs_f64() * f64::from(processors.max(1));
                    (used / available * 100.0).min(100.0) as f32
                });
            let cpu_time = process.cpu_time;
            (key, Sample { cpu_time, percent })
        };
        let samples = raw.iter().map(sample).collect();
        self.measured = Some(Measurement { at: now, samples });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::raw;

    fn with_time(created: u64, seconds: f64) -> Vec<RawProcess> {
        let mut process = raw(8, 0, created);
        process.cpu_time = (seconds * 1e7) as u64;
        vec![process]
    }

    fn percent(monitor: &ProcessMonitor, created: u64) -> Option<f32> {
        let key = ProcessKey {
            pid: 8,
            created_filetime: Some(created),
        };
        monitor.measured.as_ref().unwrap().samples[&key].percent
    }

    #[test]
    fn processor_use_is_a_share_of_all_processors() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs_f64(seconds);
        let mut monitor = ProcessMonitor::default();
        monitor.measure(&with_time(1, 5.0), start, 4);
        assert_eq!(percent(&monitor, 1), None);
        // Two of four processors for two seconds.
        monitor.measure(&with_time(1, 9.0), after(2.0), 4);
        assert_eq!(percent(&monitor, 1), Some(50.0));
        // Too soon to measure again.
        monitor.measure(&with_time(1, 9.1), after(2.1), 4);
        assert_eq!(percent(&monitor, 1), Some(50.0));
        // Another process with the same PID starts from nothing.
        monitor.measure(&with_time(2, 1.0), after(4.0), 4);
        assert_eq!(percent(&monitor, 2), None);
    }

    #[test]
    fn a_busy_thread_uses_about_one_processor() {
        let mut monitor = ProcessMonitor::default();
        let own = |snapshot: ProcessSnapshot| {
            let this = snapshot.find(std::process::id()).unwrap();
            this.cpu_percent
        };
        assert_eq!(own(monitor.take().unwrap()), None);
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(600) {
            std::hint::black_box(started);
        }
        let snapshot = monitor.take().unwrap();
        assert!(snapshot.processes.iter().all(|p| {
            p.cpu_percent
                .is_none_or(|percent| (0.0..=100.0).contains(&percent))
        }));
        // Other tests may use processors at the same time, so there is only a lower limit.
        let one = 100.0 / rustraven_platform::logical_processors() as f32;
        let percent = own(snapshot).unwrap();
        assert!(
            percent > one * 0.5,
            "{percent}% with one processor being {one}%"
        );
    }
}
