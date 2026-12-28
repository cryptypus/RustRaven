use std::{
    collections::BTreeMap,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_KEYBINDINGS: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct Config {
    pub appearance: AppearanceConfig,
    pub logging: LoggingConfig,
    pub storage: StorageConfig,
    pub collection: CollectionConfig,
    /// Shortcuts that differ from the defaults, by command. An empty shortcut disables
    /// the default. Last, because TOML requires tables after values.
    pub keybindings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct AppearanceConfig {
    pub theme: Theme,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    HighContrastDark,
    HighContrastLight,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct LoggingConfig {
    pub level: LogLevel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct StorageConfig {
    /// Events older than this are deleted. `0` keeps events forever.
    pub event_retention_days: u32,
    /// Events held in memory before collectors must wait. Applied at startup.
    pub write_queue_capacity: u32,
    /// Largest number of events written in one transaction. Applied at startup.
    pub write_batch_size: u32,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            event_retention_days: 30,
            write_queue_capacity: 16_384,
            write_batch_size: 512,
        }
    }
}

/// What RustRaven records. Every collector only reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, deny_unknown_fields)]
#[ts(export)]
pub struct CollectionConfig {
    /// Identifiers of collectors that are switched off.
    pub disabled: Vec<String>,
    /// Windows event log channels to read.
    pub channels: Vec<String>,
    /// Folders whose files are watched for changes, including subfolders.
    pub folders: Vec<String>,
    /// Registry keys to watch, starting with `HKLM\\` or `HKCU\\`, including subkeys.
    pub registry_keys: Vec<String>,
}

impl CollectionConfig {
    /// In `disabled`, stands for every collector.
    pub const ALL: &str = "*";

    pub fn is_disabled(&self, id: &str) -> bool {
        self.disabled
            .iter()
            .any(|disabled| disabled == id || disabled == Self::ALL)
    }
}

impl Default for CollectionConfig {
    fn default() -> Self {
        // Locations from which programs start on their own, and settings that built-in rules
        // look at. They change rarely.
        let others = [
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon",
        ];
        let run = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
        Self {
            disabled: Vec::new(),
            channels: vec!["System".to_owned(), "Application".to_owned()],
            folders: Vec::new(),
            registry_keys: ["HKLM", "HKCU"]
                .iter()
                .flat_map(|hive| [format!(r"{hive}\{run}"), format!(r"{hive}\{run}Once")])
                .chain(others.map(str::to_owned))
                .collect(),
        }
    }
}

const MAX_LIST: usize = 200;
const MAX_ENTRY: usize = 1_024;

impl Config {
    pub fn validate(&self) -> Result<(), ConfigError> {
        let storage = &self.storage;
        let mut problems = Vec::new();
        let mut check = |name: &str, value: u32, min: u32, max: u32| {
            if !(min..=max).contains(&value) {
                problems.push(format!(
                    "{name} must be between {min} and {max}, but is {value}"
                ));
            }
        };
        check(
            "storage.event_retention_days",
            storage.event_retention_days,
            0,
            3_650,
        );
        check(
            "storage.write_queue_capacity",
            storage.write_queue_capacity,
            256,
            1_048_576,
        );
        check(
            "storage.write_batch_size",
            storage.write_batch_size,
            1,
            10_000,
        );
        let collection = &self.collection;
        for (name, list) in [
            ("collection.disabled", &collection.disabled),
            ("collection.channels", &collection.channels),
            ("collection.folders", &collection.folders),
            ("collection.registry_keys", &collection.registry_keys),
        ] {
            if list.len() > MAX_LIST {
                problems.push(format!("{name} has more than {MAX_LIST} entries"));
            }
            if list
                .iter()
                .any(|e| e.trim().is_empty() || e.len() > MAX_ENTRY)
            {
                problems.push(format!("{name} has an empty or very long entry"));
            }
        }
        if let Some(folder) = collection
            .folders
            .iter()
            .find(|f| !Path::new(f).is_absolute())
        {
            problems.push(format!(
                "collection.folders needs complete paths, not {folder:?}"
            ));
        }
        if let Some(key) = collection.registry_keys.iter().find(|k| {
            let key = k.to_ascii_uppercase();
            !(key.starts_with(r"HKLM\") || key.starts_with(r"HKCU\"))
        }) {
            problems.push(format!(
                r"collection.registry_keys must start with HKLM\ or HKCU\, not {key:?}"
            ));
        }
        if self.keybindings.len() > MAX_KEYBINDINGS {
            problems.push(format!(
                "keybindings has more than {MAX_KEYBINDINGS} entries"
            ));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(problems.join("; ")))
        }
    }

    fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text)
            .map_err(|e| ConfigError::Syntax(e.to_string().trim().to_owned()))?;
        config.validate()?;
        Ok(config)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not write {path}: {source}")]
    Write { path: PathBuf, source: io::Error },
    #[error("{0}")]
    Syntax(String),
    #[error("{0}")]
    Invalid(String),
    #[error("could not convert the settings to TOML: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("settings cannot be saved until the file is repaired. {0}")]
    FileNeedsRepair(String),
}

/// The configuration in use and the file behind it.
///
/// A file that cannot be loaded is never overwritten: defaults are used, the problem
/// is kept for display, and saving is refused until the file loads again.
#[derive(Debug)]
pub struct ConfigStore {
    path: PathBuf,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    config: Config,
    problem: Option<String>,
}

impl State {
    fn load(path: &Path) -> Self {
        match read(path) {
            Ok(config) => Self {
                config,
                problem: None,
            },
            Err(error) => Self {
                config: Config::default(),
                problem: Some(match error {
                    ConfigError::Syntax(_) | ConfigError::Invalid(_) => {
                        format!("{}\n{error}", path.display())
                    }
                    names_the_path => names_the_path.to_string(),
                }),
            },
        }
    }
}

impl ConfigStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let state = Mutex::new(State::load(&path));
        Self { path, state }
    }

    /// Switches every collector off without changing the file, for programs that only
    /// look at what was recorded.
    pub fn disable_collection(&mut self) {
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        state.config.collection.disabled = vec![CollectionConfig::ALL.to_owned()];
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self) -> Config {
        self.lock().config.clone()
    }

    /// If the file could not be loaded before, tries again. Returns whether it now
    /// loads, which means the configuration changed.
    pub fn recover(&self) -> bool {
        let mut state = self.lock();
        if state.problem.is_none() {
            return false;
        }
        *state = State::load(&self.path);
        state.problem.is_none()
    }

    /// Why the file could not be loaded, if it could not.
    pub fn problem(&self) -> Option<String> {
        self.lock().problem.clone()
    }

    pub fn update(&self, config: Config) -> Result<Config, ConfigError> {
        config.validate()?;
        let mut state = self.lock();
        // Read again: the file may have been repaired, or broken, since it was loaded.
        if let Some(problem) = State::load(&self.path).problem {
            state.problem = Some(problem.clone());
            return Err(ConfigError::FileNeedsRepair(problem));
        }
        write_atomically(&self.path, &toml::to_string_pretty(&config)?).map_err(|source| {
            ConfigError::Write {
                path: self.path.clone(),
                source,
            }
        })?;
        *state = State {
            config: config.clone(),
            problem: None,
        };
        Ok(config)
    }

    /// State is only replaced as a whole, so a poisoned lock still holds valid data.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn read(path: &Path) -> Result<Config, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => Config::parse(&text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(source) => Err(ConfigError::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Writes to a sibling file and renames it, so a crash cannot leave half a file.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("toml.tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(content: Option<&str>) -> (tempfile::TempDir, ConfigStore) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        if let Some(content) = content {
            fs::write(&path, content).unwrap();
        }
        (dir, ConfigStore::open(path))
    }

    #[test]
    fn missing_file_uses_defaults_without_a_problem() {
        let (_dir, store) = store(None);
        assert_eq!(store.current(), Config::default());
        assert_eq!(store.problem(), None);
        assert!(!store.path().exists(), "reading must not create the file");
    }

    #[test]
    fn partial_file_keeps_defaults_for_the_rest() {
        let (_dir, store) = store(Some("[storage]\nevent_retention_days = 7\n"));
        assert_eq!(store.problem(), None);
        assert_eq!(store.current().storage.event_retention_days, 7);
        assert_eq!(store.current().storage.write_batch_size, 512);
    }

    #[test]
    fn saved_settings_load_again() {
        let (_dir, store) = store(None);
        let mut config = store.current();
        config.appearance.theme = Theme::HighContrastLight;
        config
            .keybindings
            .insert("view.sidebar".into(), "Ctrl+Alt+B".into());
        store.update(config.clone()).unwrap();
        assert_eq!(ConfigStore::open(store.path()).current(), config);
    }

    #[test]
    fn broken_files_are_reported_and_never_overwritten() {
        for broken in [
            "not toml [",
            "[storage]\ntypo = 1\n",
            "[storage]\nwrite_batch_size = 0\n",
        ] {
            let (_dir, store) = store(Some(broken));
            assert_eq!(store.current(), Config::default());
            assert!(store.problem().is_some(), "{broken:?} should be reported");
            assert!(matches!(
                store.update(Config::default()),
                Err(ConfigError::FileNeedsRepair(_))
            ));
            assert_eq!(fs::read_to_string(store.path()).unwrap(), broken);
        }
    }

    #[test]
    fn a_repaired_file_is_picked_up() {
        let (_dir, store) = store(Some("not toml ["));
        assert!(!store.recover());
        fs::write(store.path(), "[storage]\nevent_retention_days = 0\n").unwrap();
        assert!(store.recover());
        assert_eq!(store.problem(), None);
        assert_eq!(store.current().storage.event_retention_days, 0);
        assert!(!store.recover(), "a healthy file is not read again");
    }

    #[test]
    fn saving_works_again_after_the_file_is_repaired() {
        let (_dir, store) = store(Some("not toml ["));
        fs::write(store.path(), "").unwrap();
        store.update(Config::default()).unwrap();
        assert_eq!(store.problem(), None);
    }

    #[test]
    fn invalid_values_are_rejected_before_writing() {
        let (_dir, store) = store(None);
        let mut config = Config::default();
        config.storage.write_queue_capacity = 1;
        let message = store.update(config).unwrap_err().to_string();
        assert!(
            message.contains("storage.write_queue_capacity"),
            "{message}"
        );
        assert!(!store.path().exists());
    }
}
