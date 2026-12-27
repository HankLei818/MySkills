use anyhow::Result;
use myskills::{catalog, repository::migration::targets, store::Store};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn row(entry: &str) -> Value {
    let files = json!({"SKILL.md":["100644",digest(entry.as_bytes())]});
    let sum = digest(&serde_json::to_vec(&files).unwrap());
    json!({"key":"cart","slug":"cart","batch":"a".repeat(32),"files":files,"digest":sum,"missingScripts":1,
        "coverage":{"digest":sum,"status":"partial","excluded":1,"effects":{"script":1},"reasons":{"missing":1}}})
}

#[test]
fn an_occupied_name_and_missing_script_are_independent_and_never_deploy() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".codex"))?;
    let store = Store::new(home, tmp.path().join("store"))?;
    let body = "# Cart\n[check](scripts/missing.py)";
    let source = row(body);
    let target = store.home.join(".codex/skills/cart");
    let check = || targets(&store, &source, "Codex", "cart");
    let free = check()?;
    assert_eq!(free["state"], "free");
    assert_eq!(free["draft"], "pending");
    assert_eq!(free["missingScripts"], 1);
    assert!(!target.parent().unwrap().exists());
    fs::create_dir_all(&target)?;
    let old = target.join("SKILL.md");
    fs::write(&old, "original")?;
    let occupied = check()?;
    assert_eq!(occupied["state"], "occupied");
    assert_eq!(occupied["content"], "different");
    assert_eq!(occupied["scriptRisk"], true);
    assert_eq!(fs::read_to_string(&old)?, "original");
    fs::write(&old, body)?;
    assert_ne!(source["digest"], catalog::fingerprint(&target));
    let same = check()?;
    assert_eq!(same["content"], "same");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(same["permissions"], "same");
        fs::set_permissions(&old, fs::Permissions::from_mode(0o700))?;
        assert_eq!(check()?["permissions"], "different");
        assert_eq!(check()?["content"], "same");
    }
    #[cfg(not(unix))]
    assert_eq!(same["permissions"], "unknown");
    let mut conf = store.config()?;
    conf["noDirs"] = json!(["Codex"]);
    store.finish_setup(&conf, false)?;
    assert_eq!(check()?["state"], "blocked");
    assert!(check()?["occupied"].is_null());
    assert!(store.load()?.changes.is_empty());
    Ok(())
}

#[test]
fn target_checks_reject_foreign_mappings_and_changed_local_drafts() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".codex"))?;
    let store = Store::new(home, tmp.path().join("store"))?;
    let mut source = row("test");
    assert!(targets(&store, &source, "Codex", "../cart").is_err());
    assert!(targets(&store, &source, "Codex", "new-name").is_err());
    let draft = store.data.join("drafts").join("a".repeat(32)).join("cart");
    fs::create_dir_all(&draft)?;
    fs::write(draft.join("SKILL.md"), "test")?;
    let s = store
        .inventory()?
        .into_iter()
        .find(|s| s["slug"] == "cart")
        .unwrap();
    source["id"] = s["id"].clone();
    source["path"] = s["locations"][0]["path"].clone();
    source["targetIdentity"] = s["locations"][0]["targetIdentity"].clone();
    let r = targets(&store, &source, "Codex", "cart")?;
    assert_eq!(r["draft"], "verified");
    assert_eq!(r["state"], "free");
    fs::write(draft.join("SKILL.md"), "modified")?;
    assert_eq!(
        targets(&store, &source, "Codex", "cart")?["draft"],
        "changed"
    );
    source["files"]["SKILL.md"][1] = json!("0".repeat(64));
    assert!(targets(&store, &source, "Codex", "cart").is_err());
    assert!(!store.home.join(".codex/skills/cart").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_dangling_target_is_occupied_and_a_linked_root_is_not_probed() -> Result<()> {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".codex/skills"))?;
    let store = Store::new(home, tmp.path().join("store"))?;
    let source = row("test");
    let root = store.home.join(".codex/skills");
    symlink("missing", root.join("cart"))?;
    let r = targets(&store, &source, "Codex", "cart")?;
    assert_eq!(r["occupied"], true);
    assert_eq!(r["content"], "unknown");
    let backup = tmp.path().join("original");
    fs::rename(&root, &backup)?;
    symlink(&backup, &root)?;
    let blocked = targets(&store, &source, "Codex", "cart")?;
    assert_eq!(blocked["state"], "blocked");
    assert!(blocked["occupied"].is_null());
    assert!(root.join("cart").is_symlink());
    Ok(())
}
