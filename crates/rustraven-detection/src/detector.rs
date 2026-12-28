use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

use rustraven_core::{EntityRef, EventKind, ProcessKey, StoredEvent, Timestamp};
use rustraven_correlation::{entities, parent};

use crate::{
    Finding, MatchedCondition, Rule,
    condition::{MAX_SHOWN, field_text},
    lru::Lru,
    rule::{Count, Join, Logic, Sequence},
    state::{CountState, Entry, Joined, SequenceState},
    text::{fold, shorten},
};

/// Which process started which, for sequences by child process.
const MAX_PARENTS: usize = 50_000;
const MAX_ENTITIES: usize = 50;
/// A finding shows this many different values of an evidence field.
const MAX_EVIDENCE_VALUES: usize = 5;

/// Runs rules over a stream of events.
///
/// Findings depend only on the events and their order. Time is the events' own, so
/// replaying a recording gives the same findings.
#[derive(Debug)]
pub struct Detector {
    rules: Vec<(Rule, State)>,
    /// Rules and steps to try for each kind of event, in the order of the rules.
    routes: Vec<(EventKind, Vec<(usize, usize)>)>,
    /// Only filled when a rule needs it.
    parents: Option<Lru<String>>,
}

#[derive(Debug)]
enum State {
    None,
    Count(CountState),
    Sequence(Box<SequenceState>),
}

impl Detector {
    /// Disabled rules are left out.
    pub fn new(rules: Vec<Rule>) -> Self {
        let rules: Vec<_> = rules
            .into_iter()
            .filter(|rule| rule.enabled)
            .map(|rule| {
                let state = match &rule.logic {
                    Logic::Event(_) => State::None,
                    Logic::Count(_, count) => State::Count(CountState::new(count)),
                    Logic::Sequence(sequence) => {
                        State::Sequence(Box::new(SequenceState::new(sequence)))
                    }
                };
                (rule, state)
            })
            .collect();
        let routes = EventKind::ALL
            .iter()
            .map(|kind| {
                let routes = rules.iter().enumerate().flat_map(|(rule, (r, _))| {
                    r.steps()
                        .iter()
                        .enumerate()
                        .filter(|(_, step)| step.kinds.contains(kind))
                        .map(move |(step, _)| (rule, step))
                });
                (*kind, routes.collect())
            })
            .collect();
        let needs_parents = rules.iter().any(
            |(rule, _)| matches!(&rule.logic, Logic::Sequence(s) if s.join == Join::ChildProcess),
        );
        Self {
            rules,
            routes,
            parents: needs_parents.then(|| Lru::new(MAX_PARENTS)),
        }
    }

    /// Findings that this event completes, in the order of the rules.
    pub fn observe(&mut self, event: &StoredEvent) -> Vec<Finding> {
        if let Some(parents) = &mut self.parents
            && event.kind == EventKind::ProcessCreated
            && let (Some(child), Some(parent)) = (own_process(event), stated_parent(event))
        {
            *parents.touch(&child, String::new) = parent;
        }
        let Some((_, routes)) = self.routes.iter().find(|(kind, _)| *kind == event.kind) else {
            return Vec::new();
        };
        let mut findings = Vec::new();
        let mut completed = None;
        for &(index, step) in routes {
            let Some((rule, state)) = self.rules.get_mut(index) else {
                continue;
            };
            // An event that completes a sequence as one step does not complete it again.
            if completed == Some(index) || !matches(rule, step, event) {
                continue;
            }
            let entry = entry(rule, step, event);
            let finding = match (&rule.logic, state) {
                (Logic::Event(_), _) => {
                    let summary = format!("{}: {}", rule.name, entry.summary);
                    Some(finding(rule, &[Arc::new(entry)], summary, None))
                }
                (Logic::Count(_, count), State::Count(state)) => {
                    observe_count(rule, count, state, event, entry)
                }
                (Logic::Sequence(sequence), State::Sequence(state)) => {
                    let joined = joined(sequence, event, self.parents.as_ref());
                    state.observe(sequence, step, joined, entry).map(|events| {
                        let steps: Vec<_> = events.iter().map(|e| e.summary.as_str()).collect();
                        let summary = format!("{}: {}", rule.name, steps.join(", then "));
                        finding(rule, &events, summary, None)
                    })
                }
                (Logic::Count(..) | Logic::Sequence(_), _) => None,
            };
            if let Some(finding) = finding {
                findings.push(finding);
                completed = Some(index);
            }
        }
        findings
    }

    /// Entries held for unfinished counts and sequences.
    #[cfg(test)]
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        let states = self.rules.iter().map(|(_, state)| match state {
            State::None => 0,
            State::Count(state) => state.held(),
            State::Sequence(state) => state.held(),
        });
        states.sum::<usize>() + self.parents.as_ref().map_or(0, Lru::len)
    }
}

/// Findings of one rule on recorded events, in order of time. Also runs a disabled rule,
/// so that it can be tried before it is enabled.
pub fn evaluate(rule: &Rule, events: &[StoredEvent]) -> Vec<Finding> {
    let mut rule = rule.clone();
    rule.enabled = true;
    let mut detector = Detector::new(vec![rule]);
    let mut ordered: Vec<&StoredEvent> = events.iter().collect();
    ordered.sort_by_key(|event| (event.occurred_at, event.id));
    ordered
        .into_iter()
        .flat_map(|event| detector.observe(event))
        .collect()
}

fn matches(rule: &Rule, step: usize, event: &StoredEvent) -> bool {
    rule.steps()
        .get(step)
        .is_some_and(|step| step.condition.as_ref().is_none_or(|c| c.holds(event)))
}

fn entry(rule: &Rule, step: usize, event: &StoredEvent) -> Entry {
    Entry {
        id: event.id,
        at: event.occurred_at.as_micros(),
        summary: shorten(&event.summary, 200),
        matched: rule
            .steps()
            .get(step)
            .and_then(|step| step.condition.as_ref())
            .map(|condition| condition.explain(event))
            .unwrap_or_default(),
        evidence: rule
            .evidence
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
                Some((index, shorten(&field_text(event, field)?, MAX_SHOWN)))
            })
            .collect(),
        entities: entities(event),
    }
}

fn observe_count(
    rule: &Rule,
    count: &Count,
    state: &mut CountState,
    event: &StoredEvent,
    entry: Entry,
) -> Option<Finding> {
    // An event without the field belongs to no group and has no value to tell apart.
    let group = match &count.group_by {
        Some(field) => field_text(event, field)?,
        None => Cow::Borrowed(""),
    };
    let distinct = match &count.distinct {
        Some(field) => Some(fold(&field_text(event, field)?).into_owned()),
        None => None,
    };
    let events = state.observe(count, &fold(&group), distinct, entry)?;
    let what = count.distinct.as_ref().map_or_else(
        || format!("{} events", events.len()),
        |field| format!("{} different values of {field}", events.len()),
    );
    let of = count.group_by.as_ref().map_or_else(String::new, |field| {
        format!(" with {field} {}", shorten(&group, 100))
    });
    let span = match (events.first(), events.last()) {
        (Some(first), Some(last)) => last.at.saturating_sub(first.at),
        _ => 0,
    };
    let actual = format!("{what}{of} in {}", seconds(span));
    let threshold = MatchedCondition {
        field: count
            .distinct
            .clone()
            .or_else(|| count.group_by.clone())
            .unwrap_or_else(|| "events".to_owned()),
        operator: "at_least".to_owned(),
        expected: format!("{} within {}", count.at_least, count.within.text),
        actual: actual.clone(),
        event_id: events.last()?.id,
    };
    let summary = format!("{}: {actual}", rule.name);
    Some(finding(rule, &events, summary, Some(threshold)))
}

fn seconds(micros: i64) -> String {
    match micros / 1_000_000 {
        0 => "less than a second".to_owned(),
        1 => "1 second".to_owned(),
        seconds => format!("{seconds} seconds"),
    }
}

fn joined(sequence: &Sequence, event: &StoredEvent, parents: Option<&Lru<String>>) -> Joined {
    match &sequence.join {
        Join::Field(field) => {
            let value = field_text(event, field).map(|value| fold(&value).into_owned());
            Joined {
                own: value.clone(),
                link: value,
            }
        }
        Join::SameProcess => {
            let process = own_process(event);
            Joined {
                own: process.clone(),
                link: process,
            }
        }
        Join::ChildProcess => {
            let own = own_process(event);
            let link = stated_parent(event).or_else(|| parents?.get(own.as_deref()?).cloned());
            Joined { own, link }
        }
    }
}

/// `None` without a creation time: the PID alone could be another process.
fn own_process(event: &StoredEvent) -> Option<String> {
    let ProcessKey {
        pid,
        created_filetime,
    } = event.process?;
    Some(format!("{pid}:{}", created_filetime?))
}

fn stated_parent(event: &StoredEvent) -> Option<String> {
    let parent = parent(event)?;
    (!parent.id.contains(":unknown")).then_some(parent.id)
}

fn finding(
    rule: &Rule,
    entries: &[Arc<Entry>],
    summary: String,
    threshold: Option<MatchedCondition>,
) -> Finding {
    let mut found: Vec<EntityRef> = Vec::new();
    for entity in entries.iter().flat_map(|entry| &entry.entities) {
        let known = found
            .iter()
            .any(|e| (e.kind, &e.id) == (entity.kind, &entity.id));
        if !known && found.len() < MAX_ENTITIES {
            found.push(entity.clone());
        }
    }
    Finding {
        rule_id: rule.id.clone(),
        rule_name: rule.name.clone(),
        rule_version: rule.version,
        severity: rule.severity,
        confidence: rule.confidence,
        occurred_at: Timestamp::from_micros(entries.iter().map(|e| e.at).max().unwrap_or_default()),
        summary,
        matched: threshold
            .into_iter()
            .chain(entries.iter().flat_map(|e| e.matched.iter().cloned()))
            .collect(),
        event_ids: entries.iter().map(|e| e.id).collect(),
        entities: found,
        evidence: evidence(rule, entries),
        severity_reason: rule.severity_reason.clone(),
        false_positives: rule.false_positives.clone(),
    }
}

fn evidence(rule: &Rule, entries: &[Arc<Entry>]) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for (index, field) in rule.evidence.iter().enumerate() {
        let mut values: Vec<&str> = Vec::new();
        for (_, value) in entries
            .iter()
            .flat_map(|entry| &entry.evidence)
            .filter(|(i, _)| *i == index)
        {
            if !values.contains(&value.as_str()) {
                values.push(value);
            }
        }
        if values.is_empty() {
            continue;
        }
        let hidden = values.len().saturating_sub(MAX_EVIDENCE_VALUES);
        values.truncate(MAX_EVIDENCE_VALUES);
        let mut text = values.join("; ");
        if hidden > 0 {
            text.push_str(&format!("; and {hidden} more"));
        }
        result.insert(field.clone(), text);
    }
    result
}
