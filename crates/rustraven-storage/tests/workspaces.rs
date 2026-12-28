#![allow(clippy::unwrap_used)]

use rustraven_storage::{Database, StorageError};
use serde_json::json;
use tempfile::TempDir;

async fn open() -> (TempDir, Database) {
    let folder = tempfile::tempdir().unwrap();
    let database = Database::open(folder.path().join("test.db")).await.unwrap();
    (folder, database)
}

async fn names(database: &Database) -> Vec<String> {
    let all = database.workspaces().await.unwrap();
    all.into_iter().map(|w| w.name).collect()
}

#[tokio::test]
async fn the_first_start_creates_one_workspace() {
    let (_folder, database) = open().await;
    let first = database.open_workspace(None).await.unwrap();
    assert_eq!((first.name.as_str(), first.layout), ("Default", None));
    database.open_workspace(None).await.unwrap();
    assert_eq!(names(&database).await, ["Default"]);
}

#[tokio::test]
async fn the_last_used_workspace_opens_with_its_layout() {
    let (_folder, database) = open().await;
    database.open_workspace(None).await.unwrap();
    database.create_workspace(" Triage ", None).await.unwrap();
    let layout = json!({ "sidebar": { "width": 300 } });
    database.save_workspace("Triage", &layout).await.unwrap();
    database.open_workspace(Some("Default")).await.unwrap();
    database.open_workspace(Some("triage")).await.unwrap();

    let last = database.open_workspace(None).await.unwrap();
    assert_eq!((last.name.as_str(), last.layout), ("Triage", Some(layout)));
}

#[tokio::test]
async fn names_are_unique_and_checked() {
    let (_folder, database) = open().await;
    database.open_workspace(None).await.unwrap();
    database.create_workspace("Triage", None).await.unwrap();
    let taken = |r| matches!(r, Err(StorageError::WorkspaceExists(_)));
    assert!(taken(database.create_workspace("TRIAGE", None).await));
    assert!(taken(database.rename_workspace("Default", "Triage").await));
    for bad in ["", "   ", &"x".repeat(61)] {
        let result = database.create_workspace(bad, None).await;
        assert!(matches!(result, Err(StorageError::WorkspaceName)));
    }
    database
        .rename_workspace("Triage", "triage 2")
        .await
        .unwrap();
    assert_eq!(names(&database).await, ["Default", "triage 2"]);
}

#[tokio::test]
async fn the_last_workspace_is_kept() {
    let (_folder, database) = open().await;
    database.open_workspace(None).await.unwrap();
    database.create_workspace("Triage", None).await.unwrap();
    database.delete_workspace("Default").await.unwrap();
    let result = database.delete_workspace("Triage").await;
    assert!(matches!(result, Err(StorageError::LastWorkspace)));
    assert_eq!(names(&database).await, ["Triage"]);
}

#[tokio::test]
async fn missing_workspaces_and_huge_layouts_are_errors() {
    let (_folder, database) = open().await;
    database.open_workspace(None).await.unwrap();
    let missing = database.save_workspace("nope", &json!({})).await;
    assert!(matches!(missing, Err(StorageError::WorkspaceMissing(_))));
    let huge = json!("x".repeat(2_000_000));
    let result = database.save_workspace("Default", &huge).await;
    assert!(matches!(result, Err(StorageError::LayoutTooLarge)));
}
