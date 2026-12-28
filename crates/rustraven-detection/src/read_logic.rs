//! Reads the part of a rule that decides: sources, conditions, counts and sequences.

use rustraven_core::{EventKind, fields};

use crate::{
    condition::{Condition, EVENT_FIELDS, FieldCondition, Literal, OPERATORS, Operator, Test},
    network::Network,
    reader::{Group, Reader},
    rule::{Count, Join, Logic, Sequence, Step, suggestion},
    text::fold,
    yaml::{Node, Value},
};

const MAX_VALUES: usize = 500;
const MAX_VALUE_CHARS: usize = 2000;
/// Bounds the cost of a glob, which grows with the length of the pattern.
const MAX_GLOB_CHARS: usize = 256;
const MAX_CONDITIONS: usize = 200;
const MAX_STEPS: usize = 5;
/// Bounds the memory of a count, which keeps the events it has counted.
const MAX_COUNT: u32 = 1000;
/// Whole numbers up to here are exact as floating point.
const EXACT: f64 = 9_007_199_254_740_992.0;

pub(crate) fn logic(reader: &mut Reader, rule: &Group) -> Option<Logic> {
    let Some(sequence_node) = rule.get("sequence") else {
        let count = rule
            .get("count")
            .map(|node| count(reader, node))
            // Distinguishes "no count" from "a count with errors".
            .map_or(Some(None), |count| count.map(Some));
        let step = step(reader, rule);
        if rule.get("count").is_none() && rule.get("conditions").is_none() {
            let message = "A rule needs `conditions`, `count` or `sequence`. Without them every \
                           event of the source would be a finding.";
            reader.error(rule.at, message);
        }
        return Some(match count? {
            Some(count) => Logic::Count(step?, count),
            None => Logic::Event(step?),
        });
    };
    for key in ["source", "conditions", "count"] {
        if let Some((key, _)) = rule.key(key) {
            let message = format!(
                "`{}` cannot be combined with `sequence`. Put it in a step, or remove it.",
                key.text
            );
            reader.error(key.at, message);
        }
    }
    sequence(reader, sequence_node).map(Logic::Sequence)
}

pub(crate) fn evidence(reader: &mut Reader, group: &Group) -> Vec<String> {
    let Some(node) = reader.required(group, "include", "List the fields to keep.") else {
        return Vec::new();
    };
    reader
        .values(node, "include", 50)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| field(reader, item, "include"))
        .collect()
}

fn step(reader: &mut Reader, group: &Group) -> Option<Step> {
    let kinds = reader
        .required(group, "source", "Name the kind of event to look at.")
        .and_then(|node| kinds(reader, node));
    let condition = match group.get("conditions") {
        None => None,
        Some(node) => {
            let mut budget = MAX_CONDITIONS;
            Some(condition(reader, node, &mut budget)?)
        }
    };
    Some(Step {
        kinds: kinds?,
        condition,
    })
}

fn kinds(reader: &mut Reader, node: &Node) -> Option<Vec<EventKind>> {
    let known: Vec<&str> = EventKind::ALL.iter().map(|k| k.as_str()).collect();
    let mut kinds = Vec::new();
    for item in reader.values(node, "source", EventKind::ALL.len())? {
        let kind = reader.choice(item, "source", &known)?;
        match kind.parse::<EventKind>() {
            Ok(kind) if kinds.contains(&kind) => {
                reader.warning(item.at, format!("`{kind}` is listed twice."));
            }
            Ok(kind) => kinds.push(kind),
            Err(error) => reader.error(item.at, error.to_string()),
        }
    }
    Some(kinds)
}

fn condition(reader: &mut Reader, node: &Node, budget: &mut usize) -> Option<Condition> {
    if matches!(node.value, Value::List(_)) {
        let message = "A list of conditions needs `all:` or `any:` above it, to say how many of \
                       them must hold.";
        reader.error(node.at, message);
        return None;
    }
    let keys = [
        "all",
        "any",
        "not",
        "field",
        "operator",
        "value",
        "case_sensitive",
    ];
    let group = reader.group(node, "A condition", &keys)?;
    let used: Vec<_> = ["all", "any", "not"]
        .into_iter()
        .filter_map(|key| group.key(key))
        .collect();
    match used.as_slice() {
        [] => return field_condition(reader, &group, budget).map(Condition::Field),
        [_] if group.entries.len() == 1 => {}
        [(key, _), ..] => {
            let message = format!(
                "`{}` must be the only setting at its level. To combine groups, list them under \
                 `all:` or `any:`.",
                key.text
            );
            reader.error(key.at, message);
            return None;
        }
    }
    let (key, value) = used.first()?;
    if key.text == "not" {
        return condition(reader, value, budget).map(|c| Condition::Not(Box::new(c)));
    }
    let Value::List(items) = &value.value else {
        let message = format!("`{}` must be a list of conditions.", key.text);
        reader.error(value.at, message);
        return None;
    };
    if items.is_empty() {
        reader.error(value.at, format!("`{}` has no conditions.", key.text));
        return None;
    }
    let before = reader.diagnostics.len();
    let conditions: Vec<_> = items
        .iter()
        .filter_map(|item| condition(reader, item, budget))
        .collect();
    if conditions.len() < items.len() {
        debug_assert!(reader.diagnostics.len() > before);
        return None;
    }
    Some(if key.text == "all" {
        Condition::All(conditions)
    } else {
        Condition::Any(conditions)
    })
}

fn field_condition(
    reader: &mut Reader,
    group: &Group,
    budget: &mut usize,
) -> Option<FieldCondition> {
    if *budget == 0 {
        let message = format!("A rule can have at most {MAX_CONDITIONS} conditions.");
        reader.error(group.at, message);
        return None;
    }
    *budget -= 1;
    let field = reader
        .required(group, "field", "Name the field to look at.")
        .and_then(|node| field(reader, node, "field"));
    let operator = reader
        .required(group, "operator", "Say how to compare, such as `equals`.")
        .and_then(|node| reader.choice(node, "operator", OPERATORS))
        .and_then(Operator::parse)?;
    let case_sensitive = match group.get("case_sensitive") {
        Some(node) => reader.boolean(node, "case_sensitive")?,
        None => false,
    };
    let (test, expected) = if operator == Operator::Exists {
        let expected = match group.get("value") {
            Some(node) => reader.boolean(node, "value")?,
            None => true,
        };
        (Test::Exists(expected), expected.to_string())
    } else {
        let node = reader.required(group, "value", "Say what to compare the field with.")?;
        (
            test(reader, node, operator, case_sensitive)?,
            written(node, operator),
        )
    };
    if let Some((key, _)) = group.key("case_sensitive")
        && matches!(
            operator,
            Operator::Exists | Operator::Greater | Operator::Less | Operator::InNetwork
        )
    {
        let message = format!("`case_sensitive` has no effect with `{}`.", operator.name());
        reader.warning(key.at, message);
    }
    Some(FieldCondition {
        field: field?,
        operator,
        expected,
        case_sensitive,
        test,
    })
}

/// The value for display, such as `cmd.exe, powershell.exe`.
fn written(node: &Node, operator: Operator) -> String {
    match &node.value {
        Value::Scalar { text, .. } => text.clone(),
        Value::List(items) => {
            let list = items
                .iter()
                .map(|item| written(item, operator))
                .collect::<Vec<_>>()
                .join(", ");
            match operator {
                Operator::In => list,
                _ => format!("any of {list}"),
            }
        }
        Value::Map(_) => String::new(),
    }
}

fn test(reader: &mut Reader, node: &Node, operator: Operator, exact_case: bool) -> Option<Test> {
    let folded = |text: String| {
        if exact_case {
            text
        } else {
            fold(&text).into_owned()
        }
    };
    let is_list = matches!(node.value, Value::List(_));
    match operator {
        Operator::Equals | Operator::NotEquals if is_list => {
            let message = "`equals` and `not_equals` take one value. Use `in` for a list.";
            reader.error(node.at, message);
            None
        }
        Operator::In if !is_list => {
            let message = "`in` takes a list, such as [one, two]. Use `equals` for one value.";
            reader.error(node.at, message);
            None
        }
        Operator::Equals | Operator::NotEquals | Operator::In => {
            let mut values = Vec::new();
            for item in reader.values(node, "value", MAX_VALUES)? {
                let Value::Scalar { text, plain } = &item.value else {
                    let found = item.describe();
                    reader.error(item.at, format!("A value must be text, not {found}."));
                    return None;
                };
                // An empty value is a real one: it is a registry key's default value.
                if item.is_nothing() {
                    let message = "The value is empty. Write '' if you mean empty text.";
                    reader.error(item.at, message);
                    return None;
                }
                warn_about_text(reader, item, text);
                if text.contains('*') && operator != Operator::In {
                    let message = "`*` is an ordinary character here. Use `matches` for patterns.";
                    reader.warning(item.at, message);
                }
                let number = plain
                    .then(|| text.parse::<f64>().ok())
                    .flatten()
                    .filter(|n| n.abs() < EXACT);
                values.push(Literal {
                    text: folded(text.clone()),
                    number,
                });
            }
            Some(Test::Equals {
                values,
                negated: operator == Operator::NotEquals,
            })
        }
        Operator::Contains | Operator::StartsWith | Operator::EndsWith => {
            let mut values = Vec::new();
            for item in reader.values(node, "value", MAX_VALUES)? {
                values.push(folded(untrimmed(reader, item, MAX_VALUE_CHARS)?));
            }
            Some(match operator {
                Operator::Contains => Test::Contains(values),
                Operator::StartsWith => Test::StartsWith(values),
                _ => Test::EndsWith(values),
            })
        }
        Operator::Matches => {
            let mut patterns = Vec::new();
            for item in reader.values(node, "value", MAX_VALUES)? {
                let pattern = untrimmed(reader, item, MAX_GLOB_CHARS)?;
                if !pattern.contains(['*', '?']) {
                    let message = "This has no `*` or `?`, so it matches only the exact text.";
                    reader.warning(item.at, message);
                } else if pattern.contains(".*") && !pattern.contains("*.*") {
                    let message = "`matches` uses `*` and `?`, not regular expressions. `.` is an \
                                   ordinary dot.";
                    reader.warning(item.at, message);
                }
                patterns.push(folded(pattern).chars().collect());
            }
            Some(Test::Matches(patterns))
        }
        Operator::InNetwork => {
            let mut networks = Vec::new();
            for item in reader.values(node, "value", MAX_VALUES)? {
                let text = reader.text(item, "value", 64)?;
                match Network::parse(&text) {
                    Ok(network) => networks.push(network),
                    Err(message) => {
                        reader.error(item.at, message);
                        return None;
                    }
                }
            }
            Some(Test::InNetwork(networks))
        }
        Operator::Greater | Operator::Less => {
            let number = match &node.value {
                Value::Scalar { text, plain: true } => text.parse::<f64>().ok(),
                _ => None,
            };
            let Some(number) = number.filter(|n| n.is_finite()) else {
                let message = format!(
                    "`{}` compares numbers, but the value is {}.",
                    operator.name(),
                    node.describe()
                );
                reader.error(node.at, message);
                return None;
            };
            Some(if operator == Operator::Greater {
                Test::Greater(number)
            } else {
                Test::Less(number)
            })
        }
        Operator::Exists => None,
    }
}

/// Spaces at the ends can matter, as in `' -enc '`.
fn untrimmed(reader: &mut Reader, node: &Node, max_chars: usize) -> Option<String> {
    reader.text(node, "value", max_chars)?;
    let Value::Scalar { text, .. } = &node.value else {
        return None;
    };
    warn_about_text(reader, node, text);
    Some(text.clone())
}

fn warn_about_text(reader: &mut Reader, node: &Node, text: &str) {
    if text.contains(['\t', '\n', '\r', '\u{8}', '\u{c}', '\u{b}', '\u{7}']) {
        let message = "The value contains a tab or another control character. In double quotes a \
                       backslash has a special meaning; write Windows paths in single quotes.";
        reader.warning(node.at, message);
    }
}

fn field(reader: &mut Reader, node: &Node, key: &str) -> Option<String> {
    let name = reader.text(node, key, 200)?;
    if name == fields::DATA_PREFIX {
        reader.error(
            node.at,
            "Add the name after `data.`, as in `data.TargetUserName`.",
        );
        return None;
    }
    let known = || fields::ALL.iter().chain(EVENT_FIELDS).copied();
    if !name.starts_with(fields::DATA_PREFIX) && !known().any(|k| k == name) {
        let message = format!(
            "`{name}` is not a field RustRaven records, so it will never have a value.{}",
            suggestion(&name, known())
        );
        reader.warning(node.at, message);
    }
    Some(name)
}

fn count(reader: &mut Reader, node: &Node) -> Option<Count> {
    let group = reader.group(
        node,
        "`count`",
        &["at_least", "within", "group_by", "distinct"],
    )?;
    let at_least = reader
        .required(&group, "at_least", "Say how many events are needed.")
        .and_then(|node| reader.integer(node, "at_least", 2, MAX_COUNT));
    let within = reader
        .required(&group, "within", "Say in how much time, such as 5m.")
        .and_then(|node| reader.span(node, "within"));
    let group_by = group
        .get("group_by")
        .and_then(|node| field(reader, node, "group_by"));
    let distinct = group
        .get("distinct")
        .and_then(|node| field(reader, node, "distinct"));
    if let Some((key, _)) = group.key("distinct")
        && distinct.is_some()
        && distinct == group_by
    {
        let message = "`distinct` and `group_by` are the same field, so each group would have \
                       only one value.";
        reader.error(key.at, message);
    }
    Some(Count {
        at_least: at_least.and_then(|n| usize::try_from(n).ok())?,
        within: within?,
        group_by,
        distinct,
    })
}

fn sequence(reader: &mut Reader, node: &Node) -> Option<Sequence> {
    let group = reader.group(node, "`sequence`", &["steps", "within", "by", "by_process"])?;
    let within = reader
        .required(&group, "within", "Say in how much time, such as 5m.")
        .and_then(|node| reader.span(node, "within"));
    let join = match (group.get("by"), group.key("by_process")) {
        (Some(node), None) => field(reader, node, "by").map(Join::Field),
        (None, Some((_, node))) => match reader.choice(node, "by_process", &["same", "child"]) {
            Some("same") => Some(Join::SameProcess),
            Some(_) => Some(Join::ChildProcess),
            None => None,
        },
        (Some(_), Some((key, _))) => {
            reader.error(key.at, "Use either `by` or `by_process`, not both.");
            None
        }
        (None, None) => {
            let message = "`sequence` needs `by` or `by_process`, to say what connects the steps.";
            reader.error(group.at, message);
            None
        }
    };
    let steps = reader
        .required(&group, "steps", "List the steps in order.")
        .and_then(|node| steps(reader, node));
    Some(Sequence {
        steps: steps?,
        within: within?,
        join: join?,
    })
}

fn steps(reader: &mut Reader, node: &Node) -> Option<Vec<Step>> {
    let Value::List(items) = &node.value else {
        let found = node.describe();
        reader.error(node.at, format!("`steps` must be a list, not {found}."));
        return None;
    };
    if !(2..=MAX_STEPS).contains(&items.len()) {
        let message = format!(
            "A sequence has 2 to {MAX_STEPS} steps, but this has {}.",
            items.len()
        );
        reader.error(node.at, message);
        return None;
    }
    let steps: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let group = reader.group(item, "A step", &["source", "conditions"])?;
            step(reader, &group)
        })
        .collect();
    (steps.len() == items.len()).then_some(steps)
}
