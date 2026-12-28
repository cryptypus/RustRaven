//! Investigation reports, and manifests that show whether exported files were changed.
//!
//! A manifest proves that files are the same as when they were exported. It does not prove
//! who exported them or what happened before, so it is not a chain of custody.

mod html;

use std::{collections::BTreeMap, fs, io, path::Path};

use rustraven_core::{Relation, Severity, Timestamp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use html::render as render_html;

pub const MANIFEST: &str = "manifest.json";

/// Everything a report shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub name: String,
    pub description: String,
    pub status: String,
    pub computer: String,
    pub created_at: Timestamp,
    pub exported_at: Timestamp,
    pub tool_version: String,
    pub notes: Vec<(Timestamp, String)>,
    pub evidence: Vec<ReportEvidence>,
    pub relations: Vec<Relation>,
    /// What is missing or could not be observed.
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportEvidence {
    pub kind: String,
    pub title: String,
    pub source: String,
    pub severity: Option<Severity>,
    pub occurred_at: Option<Timestamp>,
    pub collected_at: Timestamp,
    pub sha256: String,
    pub intact: bool,
    pub content: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub tool: String,
    pub created_at: Timestamp,
    pub files: BTreeMap<String, FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub size: u64,
    pub sha256: String,
}

pub fn sha256(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn entry(content: &[u8]) -> FileEntry {
    FileEntry {
        size: content.len() as u64,
        sha256: sha256(content),
    }
}

impl Manifest {
    pub fn new(tool: &str, created_at: Timestamp, files: &[(String, Vec<u8>)]) -> Self {
        Self {
            tool: tool.to_owned(),
            created_at,
            files: files
                .iter()
                .map(|(name, content)| (name.clone(), entry(content)))
                .collect(),
        }
    }
}

/// Compares a folder with the manifest in it. Returns one line for each difference.
pub fn verify(folder: &Path) -> io::Result<Vec<String>> {
    let text = fs::read_to_string(folder.join(MANIFEST))?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(io::Error::other)?;
    let mut problems = Vec::new();
    for (name, expected) in &manifest.files {
        // A changed manifest could otherwise point to files elsewhere.
        if name.contains(['/', '\\', ':']) {
            problems.push(format!("{name}: the manifest was changed"));
            continue;
        }
        match fs::read(folder.join(name)) {
            Ok(content) if entry(&content) == *expected => {}
            Ok(_) => problems.push(format!("{name}: changed")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                problems.push(format!("{name}: missing"));
            }
            Err(error) => problems.push(format!("{name}: {error}")),
        }
    }
    for file in fs::read_dir(folder)? {
        let name = file?.file_name().to_string_lossy().into_owned();
        if name != MANIFEST && !manifest.files.contains_key(&name) {
            problems.push(format!("{name}: not in the manifest"));
        }
    }
    problems.sort();
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_missing_or_added_file_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let files = ["a", "b", "c"].map(|n| (n.to_owned(), n.as_bytes().to_vec()));
        for (name, content) in &files {
            fs::write(folder.path().join(name), content).unwrap();
        }
        let manifest = Manifest::new("test", Timestamp::from_micros(1), &files);
        let text = serde_json::to_string(&manifest).unwrap();
        fs::write(folder.path().join(MANIFEST), text).unwrap();
        assert!(verify(folder.path()).unwrap().is_empty());

        fs::write(folder.path().join("a"), "x").unwrap();
        fs::remove_file(folder.path().join("b")).unwrap();
        fs::write(folder.path().join("d"), "").unwrap();
        let problems = verify(folder.path()).unwrap();
        assert_eq!(
            problems,
            ["a: changed", "b: missing", "d: not in the manifest"]
        );
    }
}
