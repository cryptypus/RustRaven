//! Extensions: folders with rules and indicator lists.
//!
//! An extension is data. RustRaven never runs code from one, so it needs no more trust
//! than its rules do. It is used only after the user allowed exactly its content; if a
//! single byte changes, it has to be allowed again.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rustraven_ipc::{ExtensionInfo, ExtensionState};
use rustraven_storage::{Database, StorageError};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const MANIFEST: &str = "extension.toml";
const MAX_FILES: usize = 500;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    author: String,
    #[serde(default)]
    description: String,
    /// Lowest version of RustRaven that it works with.
    requires: String,
    /// What it wants to add. Anything else in the folder is ignored.
    permissions: Vec<Permission>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Permission {
    /// Add detection rules from the folder `rules`.
    Rules,
    /// Add indicator lists from the folder `indicators`.
    Indicators,
}

impl Permission {
    const fn folder(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Indicators => "indicators",
        }
    }
}

struct Extension {
    manifest: Manifest,
    /// Path within the extension and content, in a fixed order.
    files: Vec<(Permission, String, String)>,
    sha256: String,
}

/// What allowed extensions add: the extension's name with each text.
#[derive(Default)]
pub(crate) struct Provided {
    pub(crate) rules: Vec<(String, String)>,
    pub(crate) indicators: Vec<(String, String)>,
}

pub(crate) async fn load(
    database: &Database,
    root: &Path,
) -> Result<(Vec<ExtensionInfo>, Provided), StorageError> {
    let approvals = database.extension_approvals().await?;
    let mut infos = Vec::new();
    let mut provided = Provided::default();
    for folder in folders(root) {
        let folder_name = folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let extension = match read(&folder) {
            Ok(extension) if extension.manifest.id == folder_name => extension,
            Ok(extension) => {
                let reason = format!("the folder must be named {}", extension.manifest.id);
                infos.push(refused(folder_name, reason));
                continue;
            }
            Err(reason) => {
                infos.push(refused(folder_name, reason));
                continue;
            }
        };
        let manifest = &extension.manifest;
        let approval = approvals.iter().find(|(id, _)| *id == manifest.id);
        let state = match approval {
            None => ExtensionState::New,
            Some((_, sha256)) if *sha256 == extension.sha256 => ExtensionState::Allowed,
            Some(_) => ExtensionState::Changed,
        };
        if state == ExtensionState::Allowed {
            for (permission, name, text) in &extension.files {
                let entry = (format!("{} ({name})", manifest.name), text.clone());
                match permission {
                    Permission::Rules => {
                        provided.rules.push((manifest.name.clone(), text.clone()));
                    }
                    Permission::Indicators => provided.indicators.push(entry),
                }
            }
        }
        infos.push(info(&extension, state));
    }
    Ok((infos, provided))
}

fn info(extension: &Extension, state: ExtensionState) -> ExtensionInfo {
    let manifest = &extension.manifest;
    let count = |permission, one: &str, many: &str| {
        let count = extension
            .files
            .iter()
            .filter(|(p, ..)| *p == permission)
            .count();
        match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        }
    };
    ExtensionInfo {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        author: manifest.author.clone(),
        description: manifest.description.clone(),
        provides: [
            count(Permission::Rules, "detection rule", "detection rules"),
            count(Permission::Indicators, "indicator list", "indicator lists"),
        ]
        .into_iter()
        .flatten()
        .collect(),
        state,
    }
}

fn refused(folder: String, reason: String) -> ExtensionInfo {
    ExtensionInfo {
        id: folder.clone(),
        name: folder,
        version: String::new(),
        author: String::new(),
        description: String::new(),
        provides: Vec::new(),
        state: ExtensionState::Refused { reason },
    }
}

/// The folder `extensions` does not exist until the first one is installed.
fn folders(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut folders: Vec<_> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders
}

fn read(folder: &Path) -> Result<Extension, String> {
    let text = fs::read_to_string(folder.join(MANIFEST)).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let manifest: Manifest = toml::from_str(&text).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if manifest.id.is_empty() || manifest.id.len() > 60 || !manifest.id.chars().all(valid) {
        return Err("the id may only contain a to z, 0 to 9 and hyphens".to_owned());
    }
    let own = version(env!("CARGO_PKG_VERSION")).ok_or("RustRaven's version is not readable")?;
    let required = version(&manifest.requires).ok_or("requires must be a version such as 0.1.0")?;
    if required > own {
        return Err(format!("it needs RustRaven {} or later", manifest.requires));
    }

    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let mut files = Vec::new();
    for permission in [Permission::Rules, Permission::Indicators] {
        if !manifest.permissions.contains(&permission) {
            continue;
        }
        for path in files_in(&folder.join(permission.folder())).map_err(|e| e.to_string())? {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let content = fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
            // Lengths keep content from being moved between files without being noticed.
            for part in [permission.folder(), &name, &content] {
                hasher.update((part.len() as u64).to_le_bytes());
                hasher.update(part.as_bytes());
            }
            files.push((permission, name, content));
        }
    }
    let sha256 = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Extension {
        manifest,
        files,
        sha256,
    })
}

fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        // Links are not followed: they could lead to any file of the user.
        if entry.file_type()?.is_file() {
            if entry.metadata()?.len() > MAX_FILE_BYTES || files.len() == MAX_FILES {
                return Err(io::Error::other("the extension is too large"));
            }
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.').map(|part| part.parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// Copies an extension into RustRaven's own folder. It still has to be allowed.
pub(crate) fn install(root: &Path, source: &Path) -> Result<(), StorageError> {
    let refuse = |text: String| StorageError::Refused(text);
    let extension = read(source).map_err(refuse)?;
    let target = root.join(&extension.manifest.id);
    if target.exists() {
        return Err(StorageError::Exists("an extension with this id"));
    }
    let copy = || -> io::Result<()> {
        fs::create_dir_all(&target)?;
        fs::copy(source.join(MANIFEST), target.join(MANIFEST))?;
        for (permission, name, content) in &extension.files {
            let folder = target.join(permission.folder());
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(name), content)?;
        }
        Ok(())
    };
    copy().map_err(|error| {
        // Half an extension would be listed as a broken one.
        let _ = fs::remove_dir_all(&target);
        refuse(format!("could not copy the extension: {error}"))
    })
}

pub(crate) async fn approve(
    database: &Database,
    root: &Path,
    id: &str,
    allow: bool,
) -> Result<(), StorageError> {
    let extension = read(&folder_of(root, id)?).map_err(StorageError::Refused)?;
    let sha256 = allow.then_some(extension.sha256.as_str());
    database.approve_extension(id, sha256).await
}

pub(crate) async fn remove(database: &Database, root: &Path, id: &str) -> Result<(), StorageError> {
    let folder = folder_of(root, id)?;
    database.approve_extension(id, None).await?;
    fs::remove_dir_all(&folder)
        .map_err(|e| StorageError::Refused(format!("{}: {e}", folder.display())))
}

/// Only names a folder directly inside `root`, whatever the id contains.
fn folder_of(root: &Path, id: &str) -> Result<PathBuf, StorageError> {
    folders(root)
        .into_iter()
        .find(|folder| folder.file_name().is_some_and(|name| name == id))
        .ok_or(StorageError::Missing("the extension"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(folder: &Path, requires: &str) {
        fs::create_dir_all(folder.join("rules")).unwrap();
        let manifest = format!(
            "id = \"sample\"\nname = \"Sample\"\nversion = \"1.0.0\"\nauthor = \"Test\"\n\
             requires = \"{requires}\"\npermissions = [\"rules\"]\n"
        );
        fs::write(folder.join(MANIFEST), manifest).unwrap();
        fs::write(folder.join("rules/a.yaml"), "text").unwrap();
    }

    #[tokio::test]
    async fn an_extension_works_only_while_its_content_is_what_was_allowed() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(folder.path().join("test.db")).await.unwrap();
        let (source, root) = (
            folder.path().join("source"),
            folder.path().join("extensions"),
        );
        sample(&source, "0.1.0");
        install(&root, &source).unwrap();
        assert!(install(&root, &source).is_err());

        let state = async || {
            let (infos, provided) = load(&database, &root).await.unwrap();
            (infos[0].state.clone(), provided.rules.len())
        };
        assert_eq!(state().await, (ExtensionState::New, 0));
        approve(&database, &root, "sample", true).await.unwrap();
        assert_eq!(state().await, (ExtensionState::Allowed, 1));
        fs::write(root.join("sample/rules/a.yaml"), "changed").unwrap();
        assert_eq!(state().await, (ExtensionState::Changed, 0));

        for id in ["..", "../source", r"C:\", ""] {
            assert!(remove(&database, &root, id).await.is_err(), "{id}");
        }
        remove(&database, &root, "sample").await.unwrap();
        assert!(source.exists() && !root.join("sample").exists());
    }

    #[test]
    fn unsuitable_extensions_are_refused_with_a_reason() {
        let folder = tempfile::tempdir().unwrap();
        sample(folder.path(), "99.0.0");
        assert!(
            read(folder.path())
                .err()
                .unwrap()
                .contains("needs RustRaven 99")
        );
        let manifest = fs::read_to_string(folder.path().join(MANIFEST)).unwrap();
        let code = manifest.replace("[\"rules\"]", "[\"run_programs\"]");
        fs::write(folder.path().join(MANIFEST), code).unwrap();
        assert!(
            read(folder.path())
                .err()
                .unwrap()
                .contains("unknown variant")
        );
    }
}
