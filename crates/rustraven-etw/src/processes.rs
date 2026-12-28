//! Which process a PID meant at a given time.

use std::collections::{HashMap, HashSet};

use rustraven_core::ProcessKey;
use rustraven_platform::{ImagePath, PlatformError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    pub(crate) created: u64,
    pub(crate) name: String,
    pub(crate) path: Option<String>,
}

#[derive(Default)]
pub(crate) struct Processes {
    known: HashMap<u32, Known>,
    /// Images already reported for each process.
    images: HashMap<u32, HashSet<String>>,
}

impl Processes {
    pub(crate) fn running() -> Result<Self, PlatformError> {
        let mut table = Self::default();
        for process in rustraven_platform::processes()? {
            let Some(created) = process.created_filetime else {
                continue;
            };
            let path = match process.path {
                ImagePath::Known { path } => Some(path),
                _ => None,
            };
            let name = process.name;
            table.known.insert(
                process.pid,
                Known {
                    created,
                    name,
                    path,
                },
            );
        }
        Ok(table)
    }

    pub(crate) fn started(&mut self, pid: u32, process: Known) {
        self.images.remove(&pid);
        self.known.insert(pid, process);
    }

    pub(crate) fn stopped(&mut self, pid: u32, created: u64) -> Option<Known> {
        self.images.remove(&pid);
        self.known.remove(&pid).filter(|p| p.created == created)
    }

    /// The process that had this PID at `filetime`. A process that started later is a
    /// different one that was given the same PID.
    pub(crate) fn get(&self, pid: u32, filetime: u64) -> Option<&Known> {
        self.known.get(&pid).filter(|p| p.created <= filetime)
    }

    pub(crate) fn key(&self, pid: u32, filetime: u64) -> ProcessKey {
        ProcessKey {
            pid,
            created_filetime: self.get(pid, filetime).map(|p| p.created),
        }
    }

    /// Returns `true` the first time an image is seen in a process.
    pub(crate) fn first_load(&mut self, pid: u32, image: &str) -> bool {
        let seen = self.images.entry(pid).or_default();
        !seen.contains(image) && seen.insert(image.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(created: u64) -> Known {
        Known {
            created,
            name: "a.exe".into(),
            path: None,
        }
    }

    #[test]
    fn a_pid_is_not_attributed_to_a_process_that_started_later() {
        let mut table = Processes::default();
        table.started(4, known(100));
        assert_eq!(table.key(4, 100).created_filetime, Some(100));
        assert_eq!(table.key(4, 99).created_filetime, None);
        assert_eq!(table.key(5, 100).created_filetime, None);
        assert_eq!(table.stopped(4, 100), Some(known(100)));
        assert_eq!(table.get(4, 200), None);
    }

    #[test]
    fn an_image_is_reported_once_per_process() {
        let mut table = Processes::default();
        assert!(table.first_load(4, "x.dll"));
        assert!(!table.first_load(4, "x.dll"));
        assert!(table.first_load(5, "x.dll"));
        table.started(4, known(1));
        assert!(table.first_load(4, "x.dll"));
    }

    #[test]
    fn this_process_is_known_with_its_creation_time() {
        let table = Processes::running().unwrap();
        let own = table.get(std::process::id(), u64::MAX).unwrap();
        assert!(own.path.as_deref().unwrap().ends_with(&own.name));
    }
}
