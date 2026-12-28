use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{KeySnapshot, Snapshot, ValueSnapshot};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "RegistryChange")]
pub struct Change {
    pub key: String,
    /// `None` when the key itself was created or deleted. Empty for its default value.
    pub value: Option<String>,
    pub change: ChangeKind,
    /// The type is included when it changed, too.
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, rename = "RegistryChangeKind")]
pub enum ChangeKind {
    Created,
    Modified,
    Deleted,
}

/// By lower-case name, because Windows ignores case.
type Keys<'a> = BTreeMap<String, &'a KeySnapshot>;

/// What is different in `new`. Keys that one of the snapshots could not read, or left out
/// because there were too many, are not reported as changed.
pub fn diff(old: &Snapshot, new: &Snapshot) -> Vec<Change> {
    let (before, now) = (keys(old), keys(new));
    let mut changes = Vec::new();
    for (name, key) in &now {
        match before.get(name) {
            Some(before) if before.problem.is_none() && key.problem.is_none() => {
                compare(&key.key, &before.values, &key.values, &mut changes);
            }
            Some(_) => {}
            None if old.truncated || hidden(name, &before) => {}
            None => {
                changes.push(whole(key, ChangeKind::Created));
                compare(&key.key, &[], &key.values, &mut changes);
            }
        }
    }
    for (name, key) in &before {
        if !now.contains_key(name) && !new.truncated && !hidden(name, &now) {
            compare(&key.key, &key.values, &[], &mut changes);
            changes.push(whole(key, ChangeKind::Deleted));
        }
    }
    changes
}

fn keys(snapshot: &Snapshot) -> Keys<'_> {
    let keys = snapshot.keys.iter();
    keys.map(|key| (key.key.to_lowercase(), key)).collect()
}

/// Whether a key above this one could not be read, so that this one may exist unseen.
fn hidden(name: &str, keys: &Keys) -> bool {
    name.match_indices('\\')
        .any(|(end, _)| keys.get(&name[..end]).is_some_and(|k| k.problem.is_some()))
}

fn whole(key: &KeySnapshot, change: ChangeKind) -> Change {
    Change {
        key: key.key.clone(),
        value: None,
        change,
        old: None,
        new: None,
    }
}

fn compare(key: &str, old: &[ValueSnapshot], new: &[ValueSnapshot], changes: &mut Vec<Change>) {
    let find = |values: &'_ [ValueSnapshot], name: &str| {
        let name = name.to_lowercase();
        values.iter().position(|v| v.name.to_lowercase() == name)
    };
    let mut add = |name: &str, change, old: Option<String>, new: Option<String>| {
        changes.push(Change {
            key: key.to_owned(),
            value: Some(name.to_owned()),
            change,
            old,
            new,
        });
    };
    for value in new {
        let text = || Some(value.text.clone());
        match find(old, &value.name).map(|index| &old[index]) {
            None => add(&value.name, ChangeKind::Created, None, text()),
            Some(before) if before.kind != value.kind => {
                let typed = |v: &ValueSnapshot| Some(format!("{} {}", v.kind, v.text));
                add(
                    &value.name,
                    ChangeKind::Modified,
                    typed(before),
                    typed(value),
                );
            }
            Some(before)
                if (&before.text, before.size_bytes, &before.sha256)
                    != (&value.text, value.size_bytes, &value.sha256) =>
            {
                let old = Some(before.text.clone());
                add(&value.name, ChangeKind::Modified, old, text());
            }
            Some(_) => {}
        }
    }
    for value in old {
        if find(new, &value.name).is_none() {
            let old = Some(value.text.clone());
            add(&value.name, ChangeKind::Deleted, old, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use rustraven_core::Timestamp;

    use super::*;

    fn snapshot(keys: &[(&str, &[(&str, &str)])]) -> Snapshot {
        let value = |(name, text): &(&str, &str)| ValueSnapshot {
            name: (*name).to_owned(),
            kind: "REG_SZ".to_owned(),
            text: (*text).to_owned(),
            size_bytes: text.len() as u64,
            truncated: false,
            sha256: None,
        };
        Snapshot {
            key: "K".to_owned(),
            taken_at: Timestamp::from_micros(0),
            keys: keys
                .iter()
                .map(|(key, values)| KeySnapshot {
                    key: (*key).to_owned(),
                    values: values.iter().map(value).collect(),
                    problem: None,
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn keys_and_values_are_compared() {
        let old = snapshot(&[
            ("K", &[("a", "1"), ("b", "1"), ("c", "1")]),
            (r"K\Old", &[]),
        ]);
        let new = snapshot(&[
            ("k", &[("A", "1"), ("b", "2"), ("d", "1")]),
            (r"K\New", &[]),
        ]);
        let found: Vec<_> = diff(&old, &new)
            .into_iter()
            .map(|c| (c.key, c.value.unwrap_or_default(), c.change))
            .collect();
        let expected = [
            ("k", "b", ChangeKind::Modified),
            ("k", "d", ChangeKind::Created),
            ("k", "c", ChangeKind::Deleted),
            (r"K\New", "", ChangeKind::Created),
            (r"K\Old", "", ChangeKind::Deleted),
        ];
        assert_eq!(
            found,
            expected.map(|(k, v, c)| (k.to_owned(), v.to_owned(), c))
        );
    }

    #[test]
    fn what_could_not_be_read_is_not_called_deleted() {
        let old = snapshot(&[("K", &[("a", "1")]), (r"K\Sub", &[])]);
        let mut new = snapshot(&[("K", &[])]);
        new.keys[0].problem = Some("access denied".to_owned());
        assert!(diff(&old, &new).is_empty());
        assert!(diff(&new, &old).is_empty());
        let mut new = snapshot(&[("K", &[("a", "1")])]);
        new.truncated = true;
        assert!(diff(&old, &new).is_empty());
    }
}
