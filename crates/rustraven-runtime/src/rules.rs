//! The rules in use: built in, from extensions, and the user's own.

use std::{collections::BTreeMap, fs, path::Path};

use rustraven_core::{StoredEvent, Timestamp};
use rustraven_detection::{Diagnostic, Rule, evaluate};
use rustraven_ipc::{
    ExportResult, ImportResult, RuleDetail, RuleOrigin, RuleSummary, RuleTestResult,
};
use rustraven_storage::{Database, EventFilter, MAX_PAGE_SIZE, StorageError};

const MAX_TEST_EVENTS: usize = 50_000;
const MAX_IMPORT_FILES: usize = 500;

#[derive(Clone)]
struct Entry {
    rule: Rule,
    info: rustraven_detection::RuleInfo,
    origin: RuleOrigin,
    enabled: bool,
}

/// All known rules by id. A user's rule takes the place of a built-in one with its id.
#[derive(Clone, Default)]
pub(crate) struct RuleBook {
    entries: BTreeMap<String, Entry>,
    /// Stored rules that can no longer be read.
    problems: Vec<String>,
}

impl RuleBook {
    /// `extensions` are the names of allowed extensions with the text of their rules.
    pub(crate) async fn load(
        database: &Database,
        extensions: &[(String, String)],
    ) -> Result<Self, StorageError> {
        let mut book = Self::default();
        match rustraven_detection::builtin_rules() {
            Ok(rules) => rules
                .into_iter()
                .for_each(|rule| book.add(rule, RuleOrigin::BuiltIn)),
            Err((id, found)) => book.problems.push(format!("{id}: {}", first_line(&found))),
        }
        for (name, source) in extensions {
            match Rule::parse(source) {
                // An extension cannot replace a rule that is part of RustRaven.
                Ok(rule) if !book.entries.contains_key(&rule.info().id) => {
                    book.add(rule, RuleOrigin::Extension { name: name.clone() });
                }
                Ok(rule) => book
                    .problems
                    .push(format!("{name}: {} is already used", rule.info().id)),
                Err(found) => book
                    .problems
                    .push(format!("{name}: {}", first_line(&found))),
            }
        }
        for saved in database.user_rules().await? {
            match Rule::parse(&saved.source) {
                Ok(rule) => {
                    let origin = match book.entries.get(&rule.info().id) {
                        Some(entry) if entry.origin == RuleOrigin::BuiltIn => RuleOrigin::Changed,
                        _ => RuleOrigin::User,
                    };
                    book.add(rule, origin);
                }
                Err(found) => {
                    book.problems
                        .push(format!("{}: {}", saved.rule_id, first_line(&found)));
                }
            }
        }
        for (id, enabled) in database.rule_switches().await? {
            if let Some(entry) = book.entries.get_mut(&id) {
                entry.enabled = enabled;
            }
        }
        Ok(book)
    }

    fn add(&mut self, rule: Rule, origin: RuleOrigin) {
        let info = rule.info();
        let entry = Entry {
            enabled: info.enabled,
            origin,
            rule,
            info,
        };
        self.entries.insert(entry.info.id.clone(), entry);
    }

    pub(crate) fn active(&self) -> Vec<Rule> {
        let enabled = self.entries.values().filter(|entry| entry.enabled);
        enabled.map(|entry| entry.rule.clone()).collect()
    }

    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    pub(crate) fn list(&self) -> Vec<RuleSummary> {
        self.entries.values().map(info).collect()
    }

    pub(crate) fn get(&self, id: &str) -> Option<RuleDetail> {
        self.entries.get(id).map(|entry| RuleDetail {
            info: info(entry),
            source: entry.rule.export().to_owned(),
        })
    }
}

fn info(entry: &Entry) -> RuleSummary {
    let info = entry.info.clone();
    RuleSummary {
        id: info.id,
        name: info.name,
        description: info.description,
        severity: info.severity,
        confidence: info.confidence,
        enabled: entry.enabled,
        origin: entry.origin.clone(),
        tags: info.tags,
    }
}

pub(crate) fn first_line(diagnostics: &[Diagnostic]) -> String {
    diagnostics.first().map_or_else(
        || "cannot be read".to_owned(),
        |d| format!("line {}: {}", d.line, d.message),
    )
}

/// Evaluates a rule against stored events, oldest first, without raising alerts.
pub(crate) async fn test(
    database: &Database,
    rule: &Rule,
    since: Timestamp,
) -> Result<RuleTestResult, StorageError> {
    let filter = EventFilter {
        kinds: rule.sources(),
        from: Some(since),
        ..Default::default()
    };
    let mut events: Vec<StoredEvent> = Vec::new();
    let mut after = None;
    let limited = loop {
        let page = database.events(&filter, after, MAX_PAGE_SIZE).await?;
        events.extend(page.events);
        after = page.next;
        if after.is_none() {
            break false;
        }
        if events.len() >= MAX_TEST_EVENTS {
            break true;
        }
    };
    events.reverse();
    Ok(RuleTestResult {
        findings: evaluate(rule, &events),
        events: events.len() as u32,
        limited,
    })
}

/// Reads a rule file, or every rule file in a folder.
pub(crate) async fn import(database: &Database, path: &Path) -> Result<ImportResult, StorageError> {
    let mut result = ImportResult {
        imported: Vec::new(),
        problems: Vec::new(),
    };
    for file in rule_files(path)? {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let source = match fs::read_to_string(&file) {
            Ok(source) => source,
            Err(error) => {
                result.problems.push(format!("{name}: {error}"));
                continue;
            }
        };
        match Rule::parse(&source) {
            Ok(rule) => {
                database.save_rule(&rule.info().id, &source).await?;
                result.imported.push(rule.info().id);
            }
            Err(found) => result
                .problems
                .push(format!("{name}: {}", first_line(&found))),
        }
    }
    Ok(result)
}

pub(crate) fn rule_files(path: &Path) -> Result<Vec<std::path::PathBuf>, StorageError> {
    let refused = |e: std::io::Error| StorageError::Refused(format!("{}: {e}", path.display()));
    if !fs::metadata(path).map_err(refused)?.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let mut files: Vec<_> = fs::read_dir(path)
        .map_err(refused)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|file| file.extension().is_some_and(|e| e == "yaml" || e == "yml"))
        .take(MAX_IMPORT_FILES)
        .collect();
    files.sort();
    Ok(files)
}

/// Writes every rule to a new folder, exactly as it was written.
pub(crate) fn export(book: &RuleBook, folder: &Path) -> Result<ExportResult, StorageError> {
    let target = crate::exports::new_folder(folder, "RustRaven rules")?;
    for (id, entry) in &book.entries {
        crate::exports::write(
            &target,
            &format!("{id}.yaml"),
            entry.rule.export().as_bytes(),
        )?;
    }
    Ok(ExportResult {
        folder: target.display().to_string(),
        files: book.entries.len() as u32,
    })
}
