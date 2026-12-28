//! Points Windows at the proxy while it runs, and puts the old settings back.
//!
//! The old settings are written to a file first. If RustRaven ends without putting them
//! back, a helper does so at once, or else the next start.

use std::{fs, io, path::PathBuf, process::Command, time::Duration};

use rustraven_core::ProcessKey;
use rustraven_platform::{ProxySettings, process_origin, proxy_settings, set_proxy_settings};
use serde::{Deserialize, Serialize};

use super::proxy::Upstream;
use crate::TrafficError;

const GUARD: &str = "--restore-proxy=";

#[derive(Serialize, Deserialize)]
struct Taken {
    owner: ProcessKey,
    /// What was entered in place of the old settings.
    ours: ProxySettings,
    before: ProxySettings,
}

pub(crate) struct WindowsProxy {
    file: PathBuf,
    /// Another connection than the normal one, for tests.
    connection: Option<&'static str>,
}

fn running(owner: &ProcessKey) -> bool {
    process_origin(owner.pid).is_some_and(|origin| origin.key == *owner)
}

impl WindowsProxy {
    pub(crate) fn new(folder: &std::path::Path) -> Self {
        Self {
            file: folder.join("windows-proxy.json"),
            connection: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_tests(folder: &std::path::Path, connection: &'static str) -> Self {
        Self {
            connection: Some(connection),
            ..Self::new(folder)
        }
    }

    /// Enters `address` as proxy. Returns the proxy that was used before, which requests
    /// still have to go through.
    pub(crate) fn take(&self, address: &str) -> Result<Option<Upstream>, TrafficError> {
        self.give_back()?;
        let before = proxy_settings(self.connection)?;
        if before.uses_script() {
            return Err(TrafficError::Invalid(
                "Windows uses a script to choose its proxy, which cannot be combined with this \
                 one. Start without setting the Windows proxy, and enter the address in a program"
                    .into(),
            ));
        }
        let upstream = before
            .active_server()
            .map(|server| Upstream::parse(server, &before.bypass))
            .transpose()
            .map_err(TrafficError::Invalid)?
            .flatten();
        // Without the last entry, Windows leaves out addresses of this computer.
        let mut bypass: Vec<_> = before
            .bypass
            .split(';')
            .filter(|host| !host.is_empty() && *host != "<local>" && *host != "<-loopback>")
            .collect();
        bypass.push("<-loopback>");
        let ours =
            ProxySettings::fixed(format!("http={address};https={address}"), bypass.join(";"));
        let origin =
            process_origin(std::process::id()).ok_or(TrafficError::Missing("The own process"))?;
        let taken = Taken {
            owner: origin.key,
            ours: ours.clone(),
            before,
        };
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let content = serde_json::to_vec(&taken).map_err(io::Error::other)?;
        fs::write(&self.file, content)?;
        set_proxy_settings(self.connection, &ours)?;
        Ok(upstream)
    }

    fn read(&self) -> Result<Option<Taken>, TrafficError> {
        match fs::read(&self.file) {
            Ok(content) => Ok(serde_json::from_slice(&content).ok()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Puts the old settings back, unless someone changed them in the meantime.
    pub(crate) fn give_back(&self) -> Result<(), TrafficError> {
        let Some(taken) = self.read()? else {
            return Ok(());
        };
        if proxy_settings(self.connection)?.server == taken.ours.server {
            set_proxy_settings(self.connection, &taken.before)?;
        }
        fs::remove_file(&self.file)?;
        Ok(())
    }

    /// Does the same for an earlier run that ended without it.
    pub(crate) fn recover(&self) -> Result<(), TrafficError> {
        match self.read()? {
            Some(taken) if !running(&taken.owner) => self.give_back(),
            _ => Ok(()),
        }
    }
}

/// Starts a copy of `program` that waits for this process to end, however it ends.
pub(crate) fn start_guard(program: &std::path::Path, folder: &std::path::Path) -> io::Result<()> {
    Command::new(program)
        .arg(format!("{GUARD}{}", folder.display()))
        .spawn()
        .map(drop)
}

/// Acts as that copy if the program was started as one. Returns whether it was.
pub fn run_proxy_guard() -> bool {
    let argument = std::env::args_os().find_map(|argument| {
        let argument = argument.into_string().ok()?;
        argument.strip_prefix(GUARD).map(PathBuf::from)
    });
    let Some(folder) = argument else {
        return false;
    };
    let proxy = WindowsProxy::new(&folder);
    while let Ok(Some(taken)) = proxy.read() {
        if !running(&taken.owner) {
            let _ = proxy.give_back();
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_old_proxy_comes_back_even_after_a_crash() {
        let connection = "RustRavenGuardTest";
        let folder = tempfile::tempdir().unwrap();
        let proxy = WindowsProxy::for_tests(folder.path(), connection);
        let old = ProxySettings::fixed("proxy.example:3128".into(), "*.intern;<local>".into());
        set_proxy_settings(Some(connection), &old).unwrap();

        let upstream = proxy.take("127.0.0.1:8888").unwrap().unwrap();
        assert!(upstream.serves("example.com") && !upstream.serves("a.intern"));
        let now = proxy_settings(Some(connection)).unwrap();
        assert_eq!(now.server, "http=127.0.0.1:8888;https=127.0.0.1:8888");
        assert_eq!(now.bypass, "*.intern;<-loopback>");
        proxy.recover().unwrap();
        assert_ne!(
            proxy_settings(Some(connection)).unwrap(),
            old,
            "still in use"
        );
        proxy.give_back().unwrap();
        assert_eq!(proxy_settings(Some(connection)).unwrap(), old);

        // As if the process had disappeared.
        proxy.take("127.0.0.1:8888").unwrap();
        let mut taken = proxy.read().unwrap().unwrap();
        taken.owner.created_filetime = Some(1);
        fs::write(&proxy.file, serde_json::to_vec(&taken).unwrap()).unwrap();
        proxy.recover().unwrap();
        assert_eq!(proxy_settings(Some(connection)).unwrap(), old);

        // A choice that the user made meanwhile is kept.
        proxy.take("127.0.0.1:8888").unwrap();
        let other = ProxySettings::fixed("other.example:1".into(), String::new());
        set_proxy_settings(Some(connection), &other).unwrap();
        proxy.give_back().unwrap();
        assert_eq!(proxy_settings(Some(connection)).unwrap(), other);
        set_proxy_settings(Some(connection), &ProxySettings::default()).unwrap();
    }
}
