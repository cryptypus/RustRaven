use std::path::{Path, PathBuf};

/// Overrides the data directory. Used by tests and portable setups.
const DATA_DIR_VARIABLE: &str = "RUSTRAVEN_DATA_DIR";

#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("{DATA_DIR_VARIABLE} must be an absolute path, but is {0:?}")]
    NotAbsolute(PathBuf),
    #[error("Windows did not provide a local application data folder (LOCALAPPDATA is not set)")]
    NoLocalAppData,
}

/// Every location RustRaven writes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPaths {
    root: PathBuf,
}

impl DataPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Uses `RUSTRAVEN_DATA_DIR` when set, otherwise `%LOCALAPPDATA%\RustRaven`.
    pub fn from_environment() -> Result<Self, PathError> {
        Self::resolve(
            std::env::var_os(DATA_DIR_VARIABLE).map(PathBuf::from),
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        )
    }

    fn resolve(custom: Option<PathBuf>, local: Option<PathBuf>) -> Result<Self, PathError> {
        match (custom, local) {
            (Some(path), _) if path.is_absolute() => Ok(Self::new(path)),
            (Some(path), _) => Err(PathError::NotAbsolute(path)),
            (None, Some(local)) => Ok(Self::new(local.join("RustRaven"))),
            (None, None) => Err(PathError::NoLocalAppData),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn database_file(&self) -> PathBuf {
        self.root.join("rustraven.db")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.root.join("logs")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_directory_wins_and_must_be_absolute() {
        let absolute = std::env::temp_dir();
        let local = Some(PathBuf::from("ignored"));
        assert_eq!(
            DataPaths::resolve(Some(absolute.clone()), local.clone()).unwrap(),
            DataPaths::new(absolute)
        );
        assert!(matches!(
            DataPaths::resolve(Some("relative".into()), local),
            Err(PathError::NotAbsolute(_))
        ));
    }

    #[test]
    fn missing_local_app_data_is_an_error() {
        assert!(matches!(
            DataPaths::resolve(None, None),
            Err(PathError::NoLocalAppData)
        ));
    }
}
