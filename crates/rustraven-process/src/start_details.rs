use rustraven_core::{ProcessKey, fields};
use rustraven_platform::{ImagePath, process_details, process_origin};
use serde_json::{Map, Value};

/// Fills in what is missing from an event about a process that has just started: its name,
/// path, command line and user, and the parent if it can be verified.
///
/// Fields that are already present are kept. Nothing is added when the process is gone or
/// `key` does not name exactly the process that has this PID now.
pub fn add_start_details(key: ProcessKey, fields: &mut Map<String, Value>) {
    if key.created_filetime.is_none() {
        return;
    }
    let Some(origin) = process_origin(key.pid).filter(|origin| origin.key == key) else {
        return;
    };
    add(fields, fields::PROCESS_NAME, origin.name);
    if let ImagePath::Known { path } = origin.path {
        add(fields, fields::PROCESS_PATH, path);
    }
    add_command_line_and_user(key, fields);
    if origin.parent_pid == 0 {
        return;
    }
    let parent = process_origin(origin.parent_pid)
        // A parent cannot be younger than its child, so a younger one has a reused PID.
        .filter(|parent| {
            parent.key.created_filetime.is_some()
                && parent.key.created_filetime <= key.created_filetime
        });
    match parent {
        Some(parent) => add_parent(parent.key, &parent.name, &parent.path, fields),
        None => add(fields, fields::PARENT_PID, origin.parent_pid),
    }
}

pub(crate) fn add_command_line_and_user(key: ProcessKey, fields: &mut Map<String, Value>) {
    let details = process_details(key.pid);
    if details.key != key {
        return;
    }
    if let Some(command_line) = details.command_line.known().filter(|c| !c.is_empty()) {
        add(fields, fields::PROCESS_COMMAND_LINE, command_line.as_str());
    }
    if let Some(name) = details.user.known().and_then(|user| user.name.as_deref()) {
        add(fields, fields::PROCESS_USER, name);
    }
}

/// `key` must be verified to be the parent. Adds nothing if the event already names a
/// different one, so that details of two processes are never mixed.
pub(crate) fn add_parent(
    key: ProcessKey,
    name: &str,
    path: &ImagePath,
    fields: &mut Map<String, Value>,
) {
    let created = key.created_filetime.map(|created| created.to_string());
    let differs = |field: &str, value: Value| fields.get(field).is_some_and(|f| *f != value);
    if differs(fields::PARENT_PID, key.pid.into())
        || differs(fields::PARENT_FILETIME, created.clone().into())
    {
        return;
    }
    add(fields, fields::PARENT_PID, key.pid);
    if let Some(created) = created {
        add(fields, fields::PARENT_FILETIME, created);
    }
    add(fields, fields::PARENT_NAME, name);
    if let ImagePath::Known { path } = path {
        add(fields, fields::PARENT_PATH, path.as_str());
    }
}

fn add(fields: &mut Map<String, Value>, name: &str, value: impl Into<Value>) {
    fields.entry(name).or_insert_with(|| value.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn this() -> ProcessKey {
        process_origin(std::process::id()).unwrap().key
    }

    #[test]
    fn missing_fields_are_filled_in_and_present_ones_kept() {
        let mut all = Map::new();
        all.insert(fields::PROCESS_NAME.to_owned(), "kept".into());
        add_start_details(this(), &mut all);
        assert_eq!(all[fields::PROCESS_NAME], "kept");
        for name in [
            fields::PROCESS_PATH,
            fields::PROCESS_COMMAND_LINE,
            fields::PROCESS_USER,
            fields::PARENT_PID,
            fields::PARENT_FILETIME,
            fields::PARENT_NAME,
            fields::PARENT_PATH,
        ] {
            assert!(all.contains_key(name), "{name}");
        }
    }

    #[test]
    fn details_of_different_processes_are_not_mixed() {
        let mut all = Map::new();
        let mut key = this();
        key.created_filetime = key.created_filetime.map(|created| created - 1);
        add_start_details(key, &mut all);
        assert!(all.is_empty(), "{all:?}");

        all.insert(fields::PARENT_PID.to_owned(), 3.into());
        add_start_details(this(), &mut all);
        assert_eq!(all[fields::PARENT_PID], 3);
        assert!(!all.contains_key(fields::PARENT_NAME));
    }
}
