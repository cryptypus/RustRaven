//! Indicator lists: imported from files, or downloaded after the user agreed.

use std::{
    fs,
    path::Path,
    sync::{PoisonError, RwLock},
    time::Duration,
};

use rustraven_core::{EntityKind, EntityRef, Severity, StoredEvent, Timestamp, entities_of};
use rustraven_detection::{Finding, MatchedCondition};
use rustraven_intelligence::{IndicatorSet, Match, parse};
use rustraven_ipc::IndicatorListInfo;
use rustraven_storage::{Database, IndicatorList, StorageError};

pub(crate) const MAX_LIST_BYTES: u64 = 32 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const RULE_ID: &str = "indicator";
const SHOWN_PROBLEMS: usize = 20;

#[derive(Default)]
pub(crate) struct Intelligence {
    state: RwLock<(IndicatorSet, Vec<IndicatorListInfo>)>,
}

impl Intelligence {
    /// `extensions` are the names and texts of lists from allowed extensions.
    pub(crate) async fn load(
        &self,
        database: &Database,
        extensions: &[(String, String)],
    ) -> Result<(), StorageError> {
        let mut set = IndicatorSet::default();
        let mut infos = Vec::new();
        for list in database.indicator_lists().await? {
            let parsed = parse(&list.content, &list.name);
            infos.push(IndicatorListInfo {
                name: list.name,
                address: list.address,
                received_at: list.received_at,
                indicators: parsed.indicators.len() as u32,
                problems: parsed.problems.into_iter().take(SHOWN_PROBLEMS).collect(),
            });
            set.extend(parsed.indicators);
        }
        for (name, content) in extensions {
            set.extend(parse(content, name).indicators);
        }
        *self.state.write().unwrap_or_else(PoisonError::into_inner) = (set, infos);
        Ok(())
    }

    pub(crate) fn lists(&self) -> Vec<IndicatorListInfo> {
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .clone()
    }

    pub(crate) fn observe(&self, event: &StoredEvent) -> Vec<Finding> {
        let state = self.state.read().unwrap_or_else(PoisonError::into_inner);
        let matches = state.0.matches(event, event.occurred_at);
        matches
            .into_iter()
            .map(|found| finding(event, &found))
            .collect()
    }
}

fn finding(event: &StoredEvent, found: &Match) -> Finding {
    let indicator = &found.indicator;
    let mut entities: Vec<EntityRef> = entities_of(event.process, &event.normalized);
    entities.retain(|e| e.kind != EntityKind::User);
    Finding {
        rule_id: RULE_ID.to_owned(),
        rule_name: "Listed indicator".to_owned(),
        rule_version: 1,
        severity: Severity::High,
        confidence: 60,
        occurred_at: event.occurred_at,
        summary: format!("{} is on the list {}", indicator.value, indicator.source),
        matched: vec![MatchedCondition {
            field: found.field.clone(),
            operator: "listed in".to_owned(),
            expected: indicator.source.clone(),
            actual: indicator.value.clone(),
            event_id: event.id,
        }],
        event_ids: vec![event.id],
        entities,
        evidence: indicator
            .description
            .iter()
            .map(|text| ("description".to_owned(), text.clone()))
            .collect(),
        severity_reason: "The list's author considers this a sign of an attack. RustRaven has \
                          not checked that."
            .to_owned(),
        false_positives: "Addresses and domains change owners, so old entries are often wrong."
            .to_owned(),
    }
}

/// Imports a list from a file, named after it.
pub(crate) async fn import(database: &Database, path: &Path) -> Result<(), StorageError> {
    let refused = |text: String| StorageError::Refused(format!("{}: {text}", path.display()));
    let size = fs::metadata(path)
        .map_err(|e| refused(e.to_string()))?
        .len();
    if size > MAX_LIST_BYTES {
        return Err(refused("the file is larger than 32 MB".to_owned()));
    }
    let content = fs::read_to_string(path).map_err(|e| refused(e.to_string()))?;
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    save(database, name, None, content).await
}

/// Downloads a list. Sends nothing except the request for the address itself.
pub(crate) async fn download(database: &Database, address: &str) -> Result<(), StorageError> {
    if !address.starts_with("https://") {
        return Err(StorageError::Refused(
            "the address must start with https://".to_owned(),
        ));
    }
    let url = address.to_owned();
    let content = tokio::task::spawn_blocking(move || fetch(&url))
        .await
        .map_err(|e| StorageError::Refused(e.to_string()))?
        .map_err(|e| StorageError::Refused(format!("could not download the list: {e}")))?;
    save(
        database,
        address.to_owned(),
        Some(address.to_owned()),
        content,
    )
    .await
}

fn fetch(url: &str) -> Result<String, ureq::Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .https_only(true)
        .user_agent("RustRaven")
        .build()
        .into();
    agent
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(MAX_LIST_BYTES)
        .read_to_string()
}

async fn save(
    database: &Database,
    name: String,
    address: Option<String>,
    content: String,
) -> Result<(), StorageError> {
    let parsed = parse(&content, &name);
    if parsed.indicators.is_empty() {
        let reason = parsed.problems.first().cloned();
        let reason = reason.unwrap_or_else(|| "it contains no indicators".to_owned());
        return Err(StorageError::Refused(format!(
            "{name} was not added: {reason}"
        )));
    }
    let list = IndicatorList {
        name,
        address,
        content,
        received_at: Timestamp::now(),
    };
    database.save_indicator_list(&list).await
}
