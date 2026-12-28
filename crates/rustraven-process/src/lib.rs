//! Process snapshots, verified parent relationships, and the collectors built on them.

mod collector;
mod connections;
mod monitor;
mod start_details;

use std::collections::HashMap;

use rustraven_core::{ProcessKey, Timestamp};
use rustraven_platform::{ImagePath, PlatformError, RawProcess};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use collector::ProcessCollector;
pub use connections::ConnectionCollector;
pub use monitor::ProcessMonitor;
pub use start_details::add_start_details;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProcessSnapshot {
    pub taken_at: Timestamp,
    /// Ordered by creation time, oldest first.
    pub processes: Vec<ProcessInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ProcessInfo {
    pub key: ProcessKey,
    pub name: String,
    pub parent: Parent,
    pub path: ImagePath,
    pub created_at: Option<Timestamp>,
    pub session_id: u32,
    pub threads: u32,
    /// Memory that only this process uses, as shown by Task Manager.
    #[ts(type = "number")]
    pub memory_bytes: u64,
    /// Share of all logical processors since the previous snapshot, from 0 to 100. `None`
    /// without a previous one, and for the idle process, whose time is what is left over.
    pub cpu_percent: Option<f32>,
}

/// `cpu_percent` is a quotient of finite numbers with a divisor above zero, never NaN.
impl Eq for ProcessInfo {}

/// Windows stores only the parent's PID and never updates it, so the PID may since have
/// been given to an unrelated process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum Parent {
    /// Started by the system itself.
    None,
    /// Still running, and older than the child.
    Running { key: ProcessKey },
    /// No longer running. Only its PID is known.
    Ended { pid: u32 },
}

impl ProcessSnapshot {
    pub fn take() -> Result<Self, PlatformError> {
        let raw = rustraven_platform::processes()?;
        Ok(Self {
            taken_at: Timestamp::now(),
            processes: link(raw, |_| None),
        })
    }

    pub fn find(&self, pid: u32) -> Option<&ProcessInfo> {
        self.processes.iter().find(|p| p.key.pid == pid)
    }

    pub fn children(&self, key: ProcessKey) -> impl Iterator<Item = &ProcessInfo> {
        self.processes
            .iter()
            .filter(move |p| p.parent == Parent::Running { key })
    }
}

fn link(
    mut raw: Vec<RawProcess>,
    cpu_percent: impl Fn(&RawProcess) -> Option<f32>,
) -> Vec<ProcessInfo> {
    raw.sort_by_key(|p| (p.created_filetime, p.pid));
    let created: HashMap<u32, Option<u64>> =
        raw.iter().map(|p| (p.pid, p.created_filetime)).collect();
    raw.into_iter()
        .map(|process| ProcessInfo {
            parent: parent_of(&process, &created),
            cpu_percent: cpu_percent(&process),
            key: key_of(&process),
            name: process.name,
            path: process.path,
            created_at: process.created_filetime.map(Timestamp::from_filetime),
            session_id: process.session_id,
            threads: process.threads,
            memory_bytes: process.memory_bytes,
        })
        .collect()
}

fn key_of(process: &RawProcess) -> ProcessKey {
    ProcessKey {
        pid: process.pid,
        created_filetime: process.created_filetime,
    }
}

fn parent_of(process: &RawProcess, created: &HashMap<u32, Option<u64>>) -> Parent {
    if process.parent_pid == 0 {
        return Parent::None;
    }
    let ended = Parent::Ended {
        pid: process.parent_pid,
    };
    let Some(&parent_created) = created.get(&process.parent_pid) else {
        return ended;
    };
    match (parent_created, process.created_filetime) {
        // A parent cannot be younger than its child, so this PID was reused.
        (Some(parent), Some(child)) if parent > child => ended,
        _ => Parent::Running {
            key: ProcessKey {
                pid: process.parent_pid,
                created_filetime: parent_created,
            },
        },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn raw(pid: u32, parent_pid: u32, created: u64) -> RawProcess {
        RawProcess {
            pid,
            parent_pid,
            created_filetime: Some(created),
            name: format!("{pid}.exe"),
            path: ImagePath::AccessDenied,
            session_id: 1,
            threads: 1,
            memory_bytes: 0,
            cpu_time: 0,
        }
    }

    fn parent_in(processes: &[ProcessInfo], pid: u32) -> Parent {
        processes.iter().find(|p| p.key.pid == pid).unwrap().parent
    }

    #[test]
    fn a_running_older_parent_is_linked() {
        let processes = link(vec![raw(20, 10, 200), raw(10, 0, 100)], |_| None);
        let key = ProcessKey {
            pid: 10,
            created_filetime: Some(100),
        };
        assert_eq!(parent_in(&processes, 20), Parent::Running { key });
        assert_eq!(parent_in(&processes, 10), Parent::None);
    }

    #[test]
    fn a_reused_parent_pid_is_not_linked() {
        let processes = link(vec![raw(20, 10, 200), raw(10, 0, 300)], |_| None);
        assert_eq!(parent_in(&processes, 20), Parent::Ended { pid: 10 });
    }

    #[test]
    fn a_missing_parent_is_reported_as_ended() {
        let processes = link(vec![raw(20, 10, 200)], |_| None);
        assert_eq!(parent_in(&processes, 20), Parent::Ended { pid: 10 });
    }

    #[test]
    fn a_live_snapshot_links_this_test_to_its_parent() {
        let snapshot = ProcessSnapshot::take().unwrap();
        let this = snapshot.find(std::process::id()).unwrap();
        let Parent::Running { key } = this.parent else {
            panic!("the test runner should still be running: {:?}", this.parent)
        };
        assert!(snapshot.children(key).any(|p| p.key == this.key));
    }
}
