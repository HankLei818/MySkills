use anyhow::Result;
use myskills::{
    catalog::{fingerprint, text},
    manage,
    store::Store,
};
use rusqlite::Connection;
use serde_json::Value;
use std::{fs, path::PathBuf};

fn fixture() -> Result<(tempfile::TempDir, Store, Value, PathBuf)> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("home");
    let root = home.join(".agents/skills/计数");
    fs::create_dir_all(root.join("scripts"))?;
    fs::create_dir_all(home.join(".codex"))?;
    fs::write(root.join("SKILL.md"), "检查计数")?;
    let script = root.join("scripts/run.sh");
    fs::write(&script, "#!/bin/sh\nexit 0\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o751))?;
    }
    let store = Store::new(home, temp.path().join("app"))?;
    let source = store.inventory()?.remove(0);
    let dest = manage::plan(&store, &source, "Codex")?;
    Ok((temp, store, source, dest))
}

fn block_receipt(store: &Store) -> Result<Connection> {
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    db.execute_batch(
        "CREATE TRIGGER deny BEFORE INSERT ON ops BEGIN SELECT RAISE(ABORT, '写入失败'); END;",
    )?;
    Ok(db)
}

#[test]
fn refused_receipt_can_be_completed_once_after_restart() -> Result<()> {
    for retry in [false, true] {
        let (_temp, store, source, dest) = fixture()?;
        let db = block_receipt(&store)?;
        assert!(manage::install(&store, &source, "Codex").is_err());
        assert_eq!(fingerprint(&dest), text(&source["version"]));
        assert!(store.load()?.changes.is_empty());
        db.execute_batch("DROP TRIGGER deny")?;
        let store = Store::new(store.home, store.data)?;
        let mut pending = manage::interrupted(&store)?;
        assert_eq!(pending.len(), 1);
        let item = pending.pop().unwrap();
        assert_eq!(item["recoverable"], true);
        if retry {
            manage::install(&store, &source, "Codex")?;
        } else {
            manage::recover_interrupted(&store, &item)?;
        }
        assert!(manage::recover_interrupted(&store, &item).is_err());
        assert!(manage::interrupted(&store)?.is_empty());
        assert!(manage::install(&store, &source, "Codex").is_err());
        let changes = store.load()?.changes;
        assert_eq!(changes.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                dest.join("scripts/run.sh").metadata()?.permissions().mode() & 0o777,
                0o751
            );
        }
        manage::undo(&store, &changes[0])?;
        assert!(!dest.exists());
    }
    Ok(())
}

#[test]
fn recovery_never_adopts_external_files_or_replaced_directory() -> Result<()> {
    for change in ["edit", "replace", "extra", "missing"] {
        let (_temp, store, source, dest) = fixture()?;
        let db = block_receipt(&store)?;
        assert!(manage::install(&store, &source, "Codex").is_err());
        db.execute_batch("DROP TRIGGER deny")?;
        let pending = manage::interrupted(&store)?.pop().unwrap();
        match change {
            "edit" => fs::write(dest.join("SKILL.md"), "外部变更")?,
            "replace" => {
                fs::rename(&dest, dest.with_file_name("original"))?;
                myskills::catalog::copy_verified(
                    &dest.with_file_name("original"),
                    &dest,
                    text(&source["version"]),
                )?;
            }
            "extra" => fs::write(dest.join(".DS_Store"), "外部")?,
            _ => fs::rename(&dest, dest.with_file_name("moved"))?,
        }
        let before = fingerprint(&dest);
        assert!(manage::recover_interrupted(&store, &pending).is_err());
        assert!(manage::install(&store, &source, "Codex").is_err());
        assert_eq!(
            manage::interrupted(&store)?.pop().unwrap()["recoverable"],
            false
        );
        assert!(store.load()?.changes.is_empty());
        assert_eq!(fingerprint(&dest), before);
    }
    Ok(())
}

#[test]
fn unrecordable_operation_cannot_touch_the_target() -> Result<()> {
    let (_temp, store, source, dest) = fixture()?;
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    db.execute_batch(
        "CREATE TRIGGER deny BEFORE INSERT ON meta BEGIN SELECT RAISE(ABORT,'无权限'); END;",
    )?;
    assert!(manage::install(&store, &source, "Codex").is_err());
    assert!(!dest.parent().unwrap().exists());
    assert!(store.load()?.changes.is_empty());
    Ok(())
}

#[test]
fn disabled_target_cannot_be_readmitted_or_adopted_on_retry() -> Result<()> {
    let (_temp, store, source, dest) = fixture()?;
    let db = block_receipt(&store)?;
    assert!(manage::install(&store, &source, "Codex").is_err());
    db.execute_batch("DROP TRIGGER deny")?;
    let pending = manage::interrupted(&store)?.pop().unwrap();
    let mut config = store.config()?;
    config["noDirs"] = serde_json::json!(["Codex"]);
    store.configure(&config)?;
    assert!(!manage::destinations(&store).contains(&"Codex"));
    let disabled = manage::interrupted(&store)?.pop().unwrap();
    assert_eq!(disabled["recoverable"], false);
    assert!(manage::recover_interrupted(&store, &pending).is_err());
    assert!(manage::install(&store, &source, "Codex").is_err());
    assert_eq!(manage::pending_installs(&store)?, 1);
    assert_eq!(fingerprint(&dest), source["version"]);
    config["noDirs"] = serde_json::json!([]);
    store.configure(&config)?;
    assert!(manage::dismiss_install(&store, &disabled).is_err());
    manage::recover_interrupted(&store, &pending)?;
    assert_eq!(manage::pending_installs(&store)?, 0);
    Ok(())
}

#[test]
fn occupied_target_after_preview_is_not_replaced_by_staged_install() -> Result<()> {
    let (_temp, store, source, dest) = fixture()?;
    let db = block_receipt(&store)?;
    assert!(manage::install(&store, &source, "Codex").is_err());
    db.execute_batch("DROP TRIGGER deny")?;
    let item = manage::interrupted(&store)?.pop().unwrap();
    let stage = dest.with_file_name(format!(".myskills-install-{}", text(&item["op"])));
    fs::rename(&dest, &stage)?;
    let before = manage::interrupted(&store)?.pop().unwrap();
    assert_eq!(before["installed"], false);
    assert!(manage::recover_interrupted(&store, &item).is_err());
    fs::create_dir(&dest)?;
    fs::write(dest.join("SKILL.md"), "第三方安装")?;
    assert!(manage::recover_interrupted(&store, &before).is_err());
    assert_eq!(fs::read_to_string(dest.join("SKILL.md"))?, "第三方安装");
    assert_eq!(fingerprint(&stage), source["version"]);
    let conflict = manage::interrupted(&store)?.pop().unwrap();
    assert_eq!(conflict["recoverable"], false);
    manage::dismiss_install(&store, &conflict)?;
    assert_eq!(fs::read_to_string(dest.join("SKILL.md"))?, "第三方安装");
    assert_eq!(fingerprint(&stage), source["version"]);
    assert!(store.load()?.changes.is_empty());
    Ok(())
}
