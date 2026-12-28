use std::{
    fs::File,
    io::{self, Read, Seek},
    path::Path,
};

use rustraven_core::Severity;
use rustraven_platform::Signature;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::{
    ExecutableAnalysis, FileError, HASH_BUFFER, Section, checked, error, findings::findings, hex,
    pe,
};

/// What a file contains, read without running it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FileAnalysis {
    pub path: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub sha256: String,
    /// From 0 for uniform to 8 for random content. Compressed files are close to 8, too.
    pub entropy: f32,
    pub signature: Signature,
    /// Present for Windows executables, whatever the file is called.
    pub executable: Option<ExecutableAnalysis>,
    pub findings: Vec<Finding>,
}

/// Something unusual that a person may want to look at. It is not a verdict on the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "FileFinding")]
pub struct Finding {
    pub title: String,
    /// What was found in this file.
    pub evidence: String,
    pub severity: Severity,
    /// How sure RustRaven is that this is unusual, from 0 to 100.
    pub confidence: u8,
    /// Why it can matter, and what harmless causes it has.
    pub reasoning: String,
    /// Part of the file, such as `section .text`.
    pub location: String,
}

/// Checks the signature without the network. See [`Signature`] for what that means.
pub fn signature(path: &Path) -> Signature {
    match checked(path) {
        Ok(path) => rustraven_platform::signature(path),
        Err(error) => Signature::Unknown {
            reason: error.to_string(),
        },
    }
}

/// Reads the complete file once, in pieces, so it takes long for large files.
pub fn analyze(path: &Path) -> Result<FileAnalysis, FileError> {
    let path = checked(path)?;
    if path.is_dir() {
        return Err(FileError::Folder(path.to_owned()));
    }
    let mut file = File::open(path).map_err(|e| error(path, e))?;
    let mut executable = pe::parse(&mut file);
    let length = file.metadata().map_err(|e| error(path, e))?.len();
    let sections = executable
        .as_mut()
        .map(|e| e.sections.as_mut_slice())
        // Sections of a real program do not overlap. Measuring the same bytes for each of
        // many sections would take very long.
        .filter(|sections| {
            let sizes = sections
                .iter()
                .map(|s| u64::from(s.size_in_file).min(length));
            sizes.sum::<u64>() <= length.saturating_mul(2)
        })
        .unwrap_or_default();
    let content = measure(&mut file, sections).map_err(|e| error(path, e))?;
    let signature = rustraven_platform::signature(path);
    Ok(FileAnalysis {
        findings: findings(path, content.size, executable.as_ref(), &signature),
        path: path.display().to_string(),
        size_bytes: content.size,
        sha256: content.sha256,
        entropy: content.entropy,
        signature,
        executable,
    })
}

struct Content {
    size: u64,
    sha256: String,
    entropy: f32,
}

/// Fills in the entropy of the sections on the way.
fn measure(file: &mut (impl Read + Seek), sections: &mut [Section]) -> io::Result<Content> {
    file.rewind()?;
    let mut hasher = Sha256::new();
    let mut all = Histogram::default();
    let mut parts: Vec<_> = sections.iter().map(|_| Histogram::default()).collect();
    let mut buffer = vec![0; HASH_BUFFER];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let piece = &buffer[..read];
        hasher.update(piece);
        all.add(piece);
        for (section, histogram) in sections.iter().zip(&mut parts) {
            let start = u64::from(section.offset_in_file);
            let end = start + u64::from(section.size_in_file);
            // Positions within this piece.
            let within = |at: u64| at.saturating_sub(size).min(read as u64) as usize;
            histogram.add(&piece[within(start)..within(end)]);
        }
        size += read as u64;
    }
    for (section, histogram) in sections.iter_mut().zip(parts) {
        section.entropy = histogram.entropy();
    }
    Ok(Content {
        size,
        sha256: hex(&hasher.finalize()),
        entropy: all.entropy().unwrap_or(0.0),
    })
}

struct Histogram([u64; 256]);

impl Default for Histogram {
    fn default() -> Self {
        Self([0; 256])
    }
}

impl Histogram {
    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0[usize::from(*byte)] += 1;
        }
    }

    /// Shannon entropy in bits per byte. `None` without content.
    fn entropy(&self) -> Option<f32> {
        let total: u64 = self.0.iter().sum();
        let share = |count: &u64| *count as f64 / total as f64;
        let bits = |p: f64| -p * p.log2();
        (total > 0).then(|| {
            let counts = self.0.iter().filter(|count| **count > 0);
            counts.map(|count| bits(share(count))).sum::<f64>().max(0.0) as f32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entropy_goes_from_zero_to_eight() {
        let of = |bytes: &[u8]| {
            let mut histogram = Histogram::default();
            histogram.add(bytes);
            histogram.entropy()
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[7; 100]), Some(0.0));
        assert_eq!(of(&[0, 1]), Some(1.0));
        assert_eq!(of(&(0..=255).collect::<Vec<_>>()), Some(8.0));
    }

    #[test]
    fn a_windows_program_is_analysed_without_findings() {
        let windows = std::env::var("SystemRoot").unwrap();
        let path = Path::new(&windows).join(r"System32\whoami.exe");
        let analysis = analyze(&path).unwrap();
        assert_eq!(analysis.sha256, crate::sha256(&path).unwrap());
        assert!(matches!(analysis.signature, Signature::Valid { .. }));
        assert_eq!(analysis.findings, []);
        let code = &analysis.executable.unwrap().sections[0];
        assert!((4.0..7.0).contains(&code.entropy.unwrap()), "{code:?}");
    }
}
