use std::path::Path;

use rustraven_core::Severity;
use rustraven_platform::Signature;

use crate::{ExecutableAnalysis, Finding, Section};

/// Compressed and encrypted data is above this. Machine code is usually below 6.8.
const HIGH_ENTROPY: f32 = 7.2;
/// The entropy of less data than this says little.
const ENOUGH_BYTES: u32 = 4096;
/// Types of files that are opened and not run.
const DOCUMENTS: [&str; 14] = [
    "bmp", "csv", "doc", "docx", "gif", "jpeg", "jpg", "mp3", "mp4", "pdf", "png", "txt", "xls",
    "xlsx",
];

pub(crate) fn findings(
    path: &Path,
    size: u64,
    executable: Option<&ExecutableAnalysis>,
    signature: &Signature,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    if let Signature::Invalid { reason } = signature {
        findings.push(Finding {
            title: "The signature is not valid".to_owned(),
            evidence: reason.clone(),
            severity: Severity::Medium,
            confidence: 90,
            reasoning: "The file may not be what its publisher released. Damage during a \
                        download and tools that change programs have the same effect."
                .to_owned(),
            location: "signature".to_owned(),
        });
    }
    let Some(executable) = executable else {
        return findings;
    };
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if DOCUMENTS.contains(&extension.as_str()) {
        findings.push(Finding {
            title: "A program with the name of a document".to_owned(),
            evidence: format!("The name ends in .{extension}, but the content is a program"),
            severity: Severity::Medium,
            confidence: 80,
            reasoning: "Such a name can hide what the file is. Windows does not run it when it \
                        is opened under this name."
                .to_owned(),
            location: "file name".to_owned(),
        });
    }
    for section in &executable.sections {
        inspect(section, size, &mut findings);
    }
    let entry = executable.entry_point;
    let holds_entry = |section: &&Section| {
        entry
            .checked_sub(section.address)
            .is_some_and(|within| within < section.size_in_memory.max(section.size_in_file))
    };
    if entry != 0
        && !executable.incomplete
        && !executable
            .sections
            .iter()
            .filter(holds_entry)
            .any(|s| s.executable)
    {
        findings.push(Finding {
            title: "The program does not start in its code".to_owned(),
            evidence: format!("The entry point 0x{entry:X} is not in an executable section"),
            severity: Severity::Medium,
            confidence: 60,
            reasoning: "Compilers place it there. Packers, protection tools and damage to the \
                        file can change it."
                .to_owned(),
            location: "headers".to_owned(),
        });
    }
    findings
}

fn inspect(section: &Section, size: u64, findings: &mut Vec<Finding>) {
    let location = format!("section {}", section.name);
    if section.writable && section.executable {
        findings.push(Finding {
            title: "Code that can change itself".to_owned(),
            evidence: format!("{} is both writable and executable", section.name),
            severity: Severity::Low,
            confidence: 60,
            reasoning: "Compilers keep code and changeable data apart. Packers, copy \
                        protection and some old programs do not."
                .to_owned(),
            location: location.clone(),
        });
    }
    if let Some(entropy) = section.entropy
        && section.executable
        && section.size_in_file >= ENOUGH_BYTES
        && entropy > HIGH_ENTROPY
    {
        findings.push(Finding {
            title: "Code that looks compressed or encrypted".to_owned(),
            evidence: format!("{} has an entropy of {entropy:.2} out of 8", section.name),
            severity: Severity::Low,
            confidence: 60,
            reasoning: "What the program does cannot be seen in the file. Installers and \
                        commercial protection also pack their code."
                .to_owned(),
            location: location.clone(),
        });
    }
    let end = u64::from(section.offset_in_file) + u64::from(section.size_in_file);
    if section.size_in_file > 0 && end > size {
        findings.push(Finding {
            title: "The file is cut short".to_owned(),
            evidence: format!("{} should end at byte {end} of {size}", section.name),
            severity: Severity::Info,
            confidence: 90,
            reasoning: "Windows will not run it. An interrupted download is the usual cause."
                .to_owned(),
            location,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusual_programs_are_explained() {
        let this = std::env::current_exe().unwrap();
        let mut program = crate::analyze(&this).unwrap();
        assert_eq!(program.findings, []);
        let executable = program.executable.as_mut().unwrap();
        let code = executable
            .sections
            .iter_mut()
            .find(|s| s.executable)
            .unwrap();
        code.writable = true;
        code.entropy = Some(7.9);
        executable.entry_point = u32::MAX;
        let invalid = Signature::Invalid {
            reason: "changed".to_owned(),
        };
        let found = findings(
            Path::new("a.pdf"),
            10_000,
            program.executable.as_ref(),
            &invalid,
        );
        let has = |title: &str| found.iter().any(|f| f.title.contains(title));
        for title in [
            "signature",
            "document",
            "start",
            "change itself",
            "encrypted",
            "short",
        ] {
            assert!(has(title), "{title}");
        }
        assert!(
            found
                .iter()
                .all(|f| f.confidence <= 100 && f.severity <= Severity::Medium)
        );
    }
}
