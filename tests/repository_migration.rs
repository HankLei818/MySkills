use anyhow::Result;
use myskills::repository::migration::scope;
use serde_json::{Value, json};
use std::fs;

fn repo() -> Value {
    json!({"scope":[{"id":"chosen","key":"cart","agent":"Codex","path":"NEVER READ"},
            {"id":"other","key":"audit","agent":"Pi"}],"head":"a".repeat(40),"metadata":true,
        "base":{"cart":"b".repeat(64)},
        "lastCoverage":{"cart":{"status":"partial","digest":"b".repeat(64),"excluded":1,
            "effects":{"script":1},"reasons":{"missing":1}}}})
}

#[test]
fn selected_packages_need_no_private_store_or_credentials_and_old_checks_are_not_current()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("absent");
    let mut r = repo();
    let ids = ["chosen".to_owned(), "chosen".to_owned()];
    let info = scope(&data, &r, &ids, false, false)?;
    assert_eq!(info["git"]["count"], 1);
    assert_eq!(info["git"]["labels"], true);
    assert_eq!(info["git"]["excluded"], 1);
    assert_eq!(info["git"]["unknown"], 1);
    assert_eq!(info["git"]["oidSupported"], true);
    assert_eq!(info["snapshot"]["required"], false);
    assert!(!info.to_string().contains("NEVER READ"));
    assert!(!info.to_string().contains("audit"));
    r["base"]["cart"] = json!("c".repeat(64));
    r["head"] = json!("d".repeat(64));
    let stale = scope(&data, &r, &ids, false, false)?;
    assert_eq!(stale["git"]["rows"][0]["lastStatus"], "unknown");
    assert_eq!(stale["git"]["oidSupported"], false);
    assert!(!data.exists());
    assert!(scope(&data, &r, &["gone".to_owned()], false, false).is_err());
    Ok(())
}

#[test]
fn snapshot_is_separate_and_lists_available_sections_without_reading_private_data() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path();
    fs::write(data.join("index.sqlite3"), "PRIVATE reviews")?;
    fs::create_dir(data.join("drafts"))?;
    fs::create_dir(data.join("git"))?;
    fs::write(data.join("git/config"), "PRIVATE remote")?;
    let partial = scope(data, &repo(), &["chosen".to_owned()], true, true)?;
    assert_eq!(partial["snapshot"]["includes"], json!(["index", "drafts"]));
    assert_eq!(partial["snapshot"]["missing"], json!(["lab"]));
    assert_eq!(partial["git"]["count"], 1);
    fs::write(data.join("lab.sqlite3"), "PRIVATE trials")?;
    let private = scope(data, &Value::Null, &[], true, false)?;
    assert_eq!(private["git"]["count"], 0);
    assert_eq!(private["snapshot"]["required"], true);
    assert_eq!(
        private["snapshot"]["includes"],
        json!(["index", "lab", "drafts"])
    );
    assert_eq!(private["snapshot"]["missing"], json!([]));
    assert!(!private.to_string().contains("PRIVATE"));
    assert_eq!(fs::read_dir(data)?.count(), 4);
    Ok(())
}

#[cfg(unix)]
#[test]
fn personal_scope_rejects_a_substituted_database_without_affecting_git_only_selection() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let data = temp.path();
    std::os::unix::fs::symlink("../not-allowed", data.join("index.sqlite3"))?;
    assert!(scope(data, &Value::Null, &[], true, false).is_err());
    assert!(scope(data, &repo(), &["chosen".to_owned()], false, false).is_ok());
    Ok(())
}
