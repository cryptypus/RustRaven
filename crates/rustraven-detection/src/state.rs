//! What a rule remembers between events.
//!
//! Memory is bounded: see the constants. When a limit is reached, what was used longest
//! ago is forgotten, so an attacker who causes very many events can make a count or
//! sequence miss, but cannot exhaust memory.

use std::sync::Arc;

use rustraven_core::EntityRef;

use crate::{
    MatchedCondition,
    lru::Lru,
    rule::{Count, Sequence},
};

/// Collectors deliver independently, so events can arrive slightly out of order.
const LATE_MICROS: i64 = 10_000_000;
/// Groups one count rule follows at a time.
const MAX_GROUPS: usize = 1_000;
/// Events one count rule keeps, in all groups together.
const MAX_COUNTED: usize = 20_000;
/// Processes or values one sequence rule follows at a time, per step.
const MAX_SEQUENCES: usize = 2_000;
/// Events kept per step and process or value.
const MAX_STEP_EVENTS: usize = 8;

/// What is kept of a matching event.
#[derive(Debug)]
pub(crate) struct Entry {
    pub id: i64,
    pub at: i64,
    pub summary: String,
    pub matched: Vec<MatchedCondition>,
    /// In the order of the rule's `evidence.include`.
    pub evidence: Vec<(usize, String)>,
    pub entities: Vec<EntityRef>,
}

/// Times during which a rule that fired stays silent.
#[derive(Debug, Clone, Copy)]
struct Quiet {
    from: i64,
    until: i64,
}

impl Quiet {
    fn after(first: i64, last: i64, within: i64) -> Self {
        Self {
            from: first,
            until: last.saturating_add(within),
        }
    }

    fn covers(self, at: i64) -> bool {
        (self.from..=self.until).contains(&at)
    }
}

fn horizon(at: i64, within: i64) -> i64 {
    at.saturating_sub(within)
        .saturating_sub(within.min(LATE_MICROS))
}

#[derive(Debug)]
pub(crate) struct CountState {
    groups: Lru<CountGroup>,
}

#[derive(Debug, Default)]
struct CountGroup {
    /// In order of time.
    entries: Vec<(Arc<Entry>, Option<String>)>,
    quiet: Option<Quiet>,
}

impl CountGroup {
    fn latest(&self) -> i64 {
        let entry = self.entries.last().map(|(entry, _)| entry.at);
        entry.max(self.quiet.map(|q| q.until)).unwrap_or(i64::MIN)
    }
}

impl CountState {
    pub fn new(count: &Count) -> Self {
        let per_group = count.at_least.saturating_mul(2);
        Self {
            groups: Lru::new((MAX_COUNTED / per_group.max(1)).min(MAX_GROUPS)),
        }
    }

    /// The events that together reach the threshold, once per window.
    pub fn observe(
        &mut self,
        count: &Count,
        group: &str,
        distinct: Option<String>,
        entry: Entry,
    ) -> Option<Vec<Arc<Entry>>> {
        let (at, within, needed) = (entry.at, count.within.micros, count.at_least);
        let horizon = horizon(at, within);
        self.groups.expire(|group| group.latest() < horizon);
        let group = self.groups.touch(group, CountGroup::default);
        if group.quiet.is_some_and(|quiet| quiet.covers(at)) {
            return None;
        }
        group.entries.retain(|(kept, _)| kept.at >= horizon);
        if group.entries.iter().any(|(kept, _)| kept.id == entry.id) {
            return None;
        }
        if distinct.is_some()
            && let Some(same) = group.entries.iter().position(|(_, v)| *v == distinct)
        {
            // The latest event stands for the value, because it stays relevant longest.
            if group.entries[same].0.at >= at {
                return None;
            }
            group.entries.remove(same);
        }
        let order = (at, entry.id);
        let position = group
            .entries
            .partition_point(|(kept, _)| (kept.at, kept.id) < order);
        group.entries.insert(position, (Arc::new(entry), distinct));

        let reached = (position.saturating_sub(needed - 1)..=position).find(|start| {
            group
                .entries
                .get(start + needed - 1)
                .is_some_and(|(last, _)| {
                    last.at.saturating_sub(group.entries[*start].0.at) <= within
                })
        });
        let Some(start) = reached else {
            if group.entries.len() > needed * 2 {
                group.entries.remove(0);
            }
            return None;
        };
        let events: Vec<_> = group
            .entries
            .drain(..)
            .skip(start)
            .take(needed)
            .map(|(entry, _)| entry)
            .collect();
        if let (Some(first), Some(last)) = (events.first(), events.last()) {
            group.quiet = Some(Quiet::after(first.at, last.at, within));
        }
        Some(events)
    }

    #[cfg(test)]
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.groups.len()
    }
}

/// How an event takes part in a sequence.
pub(crate) struct Joined {
    /// What the next step refers to.
    pub own: Option<String>,
    /// What this step refers to in the step before.
    pub link: Option<String>,
}

#[derive(Debug)]
struct StepEvent {
    entry: Arc<Entry>,
    own: Option<String>,
    link: Option<String>,
}

#[derive(Debug)]
pub(crate) struct SequenceState {
    /// Events by step and their own key, for finding what came before a later step.
    by_own: Lru<Vec<Arc<StepEvent>>>,
    /// Events by step and the key they refer to, for a first step that arrives late.
    by_link: Lru<Vec<Arc<StepEvent>>>,
    quiet: Lru<Quiet>,
}

impl SequenceState {
    pub fn new(sequence: &Sequence) -> Self {
        let capacity = MAX_SEQUENCES * sequence.steps.len();
        Self {
            by_own: Lru::new(capacity),
            by_link: Lru::new(capacity),
            quiet: Lru::new(MAX_SEQUENCES),
        }
    }

    /// The events of a completed sequence in order of steps, once per window.
    pub fn observe(
        &mut self,
        sequence: &Sequence,
        step: usize,
        joined: Joined,
        entry: Entry,
    ) -> Option<Vec<Arc<Entry>>> {
        let within = sequence.within.micros;
        let last_step = sequence.steps.len() - 1;
        // An event that cannot be connected to the other steps can never complete one.
        if (step > 0 && joined.link.is_none()) || (step < last_step && joined.own.is_none()) {
            return None;
        }
        let horizon = horizon(entry.at, within);
        let latest =
            |events: &Vec<Arc<StepEvent>>| events.last().map_or(i64::MIN, |event| event.entry.at);
        self.by_own.expire(|events| latest(events) < horizon);
        self.by_link.expire(|events| latest(events) < horizon);
        self.quiet.expire(|quiet| quiet.until < horizon);

        let event = Arc::new(StepEvent {
            entry: Arc::new(entry),
            own: joined.own,
            link: joined.link,
        });
        if step < last_step
            && let Some(own) = &event.own
        {
            keep(&mut self.by_own, &slot(step, own), &event, horizon);
        }
        if step > 0
            && let Some(link) = &event.link
        {
            keep(&mut self.by_link, &slot(step, link), &event, horizon);
        }

        let mut chain = self.before(step, &event)?;
        chain.push(event);
        let earliest = chain.first()?.entry.at;
        if !self.complete(&mut chain, last_step, earliest.saturating_add(within)) {
            return None;
        }
        let first = chain.first()?;
        let last = chain.last()?.entry.at;
        let key = first.own.as_deref().unwrap_or_default();
        if last.saturating_sub(first.entry.at) > within
            || self.quiet.get(key).is_some_and(|quiet| quiet.covers(last))
        {
            return None;
        }
        let quiet = Quiet::after(first.entry.at, last, within);
        *self.quiet.touch(key, || quiet) = quiet;
        Some(chain.iter().map(|e| Arc::clone(&e.entry)).collect())
    }

    /// The latest possible event for every earlier step, which gives the shortest span.
    fn before(&self, step: usize, event: &Arc<StepEvent>) -> Option<Vec<Arc<StepEvent>>> {
        let mut chain = Vec::new();
        let mut current = event;
        for step in (0..step).rev() {
            let candidates = self.by_own.get(&slot(step, current.link.as_deref()?))?;
            current = candidates
                .iter()
                .rev()
                .find(|c| c.entry.at <= current.entry.at && c.entry.id != current.entry.id)?;
            chain.push(Arc::clone(current));
        }
        chain.reverse();
        Some(chain)
    }

    /// Adds events for the remaining steps. They exist already only when events arrived
    /// out of order. At most [`MAX_STEP_EVENTS`] are tried for each step.
    fn complete(&self, chain: &mut Vec<Arc<StepEvent>>, last_step: usize, end: i64) -> bool {
        if chain.len() > last_step {
            return true;
        }
        let Some(current) = chain.last().cloned() else {
            return false;
        };
        let candidates = current
            .own
            .as_deref()
            .and_then(|own| self.by_link.get(&slot(chain.len(), own)));
        for next in candidates.into_iter().flatten() {
            let fits = (current.entry.at..=end).contains(&next.entry.at)
                && next.entry.id != current.entry.id;
            if fits {
                chain.push(Arc::clone(next));
                if self.complete(chain, last_step, end) {
                    return true;
                }
                chain.pop();
            }
        }
        false
    }

    #[cfg(test)]
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.by_own.len() + self.by_link.len() + self.quiet.len()
    }
}

fn slot(step: usize, key: &str) -> String {
    format!("{step} {key}")
}

fn keep(map: &mut Lru<Vec<Arc<StepEvent>>>, key: &str, event: &Arc<StepEvent>, horizon: i64) {
    let events = map.touch(key, Vec::new);
    events.retain(|kept| kept.entry.at >= horizon && kept.entry.id != event.entry.id);
    let order = (event.entry.at, event.entry.id);
    let position = events.partition_point(|kept| (kept.entry.at, kept.entry.id) < order);
    events.insert(position, Arc::clone(event));
    if events.len() > MAX_STEP_EVENTS {
        events.remove(0);
    }
}
