//! Offline, non-destructive migration of a dedicated MySkills data directory.
//! A snapshot is a private local archive, never a live data directory.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

mod database;
mod files;
mod history;
pub(crate) use database::record_counts;
pub(crate) use files::{DIRS as SNAPSHOT_DIRS, root as snapshot_root};
const DATABASES: &[&str] = &["index.sqlite3", "lab.sqlite3"];
const MAX_MANIFEST: u64 = 32 * 1024 * 1024;
pub(crate) const MANIFEST: &str = "myskills-snapshot.json";
const STAGE: &str = ".myskills-stage-";

fn staged(path: &Path) -> bool {
    path.ancestors().any(|root| {
        root.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().starts_with(STAGE))
    })
}

/// Includes the payload and its descendants, even if the manifest is damaged.
pub fn is_snapshot(path: &Path) -> bool {
    staged(path)
        || path
            .ancestors()
            .any(|root| root.join(MANIFEST).symlink_metadata().is_ok())
}

fn document(inv: &files::Inventory, excluded: u64) -> Result<Value> {
    let mut doc = json!({"format":1,"application":"MySkills","restrictedOnRestore":true,
        "excluded":excluded,"entries":inv.entries});
    doc["digest"] = json!(format!("{:x}", Sha256::digest(serde_json::to_vec(&doc)?)));
    Ok(doc)
}

fn receipt(action: &str, path: &Path, inv: &files::Inventory, doc: &Value) -> Value {
    let databases: Vec<_> = DATABASES
        .iter()
        .filter(|db| inv.entries.contains_key(&format!("{db}.image")))
        .collect();
    let mut notes = vec![
        "仅含本地数据库、实验附件、草稿、恢复区和版本副本。请按私密资料保管。",
        "不迁移仓库连接、Git 凭据和缓存。恢复后须重新确认读取范围，备份计划已停用。",
        "保留部署、分发和恢复区历史。旧回执只供查阅，管理原副本需要重新接管。",
    ];
    #[cfg(windows)]
    notes.push(
        "Windows 文件继承所选父目录的访问权限。请使用仅本人可访问的本地目录，勿放入共享文件夹。",
    );
    if doc["excluded"].as_u64().unwrap_or(0) > 0 {
        notes.push("已跳过包内的 Git 配置、凭据或缓存。依赖这些内容的旧版本可能需要手动核对。");
    }
    json!({"format":1,"files":inv.files,"bytes":inv.bytes,"databases":databases,"digest":doc["digest"],
        "path":path,"notes":notes,"action":action,"restricted":true,"excluded":doc["excluded"]})
}

/// Capture only allowlisted files. SQLite never opens the source database.
/// Compare the copied bytes and a second source read before normalizing WAL.
pub fn snapshot(source: &Path, destination: &Path) -> Result<Value> {
    let src = files::root(source)?;
    ensure!(
        !is_snapshot(&src),
        "请选择原工作台的数据目录，快照只能校验或恢复"
    );
    files::publish(&src, destination, |tmp| {
        let payload = tmp.join("payload");
        files::directory(&payload)?;
        let before = files::collect(&src, Some(&payload), true)?;
        let after = files::collect(&src, None, true)?;
        ensure!(
            after.entries == before.entries && after.omitted == before.omitted,
            "读取期间源数据仍在变化，请安全退出原应用后重试"
        );
        ensure!(
            files::collect(&payload, None, true)?.entries == before.entries,
            "暂存文件与原数据不一致，未生成快照"
        );
        database::seal(&payload)?;
        database::verify(&payload)?;
        database::rehearse(&payload)?;
        let packed = files::collect(&payload, None, false)?;
        let doc = document(&packed, before.omitted)?;
        let bytes = serde_json::to_vec(&doc)?;
        ensure!(bytes.len() as u64 <= MAX_MANIFEST, "快照清单超过 32 MiB");
        let path = tmp.join(MANIFEST);
        let mut marker = files::create(&path, false)?;
        marker.write_all(&bytes)?;
        marker.sync_all()?;
        drop(marker);
        ensure!(files::manifest(&path)? == doc, "快照清单写入不完整");
        let mut report = receipt("snapshot", tmp, &packed, &doc);
        report["counts"] = database::image_counts(&payload)?;
        Ok(report)
    })
}

fn inspect(root: &Path, dest: Option<&Path>, expected: Option<&str>) -> Result<Value> {
    for entry in fs::read_dir(root)? {
        ensure!(
            matches!(entry?.file_name().to_str(), Some(MANIFEST | "payload")),
            "快照根目录出现未登记文件"
        );
    }
    let doc = files::manifest(&root.join(MANIFEST))?;
    if let Some(digest) = expected {
        ensure!(doc["digest"] == digest, "快照已更换，请重新校验并核对摘要");
    }
    let payload = root.join("payload");
    let inv = files::collect(&payload, dest, false)?;
    let excluded = doc["excluded"].as_u64().context("无法识别快照清单")?;
    ensure!(
        document(&inv, excluded)? == doc,
        "快照清单、内容或执行权限发生变化，请使用完整快照"
    );
    if let Some(tmp) = dest {
        ensure!(
            files::collect(tmp, None, false)?.entries == inv.entries,
            "暂存数据与快照不一致，未恢复"
        );
    }
    database::verify(dest.unwrap_or(&payload))?;
    if dest.is_none() {
        database::rehearse(&payload)?;
    }
    let mut report = receipt(
        if dest.is_some() { "restore" } else { "verify" },
        root,
        &inv,
        &doc,
    );
    report["counts"] = database::image_counts(dest.unwrap_or(&payload))?;
    Ok(report)
}

/// Check the complete manifest and rehearse permission and history migration.
pub fn verify(snapshot: &Path) -> Result<Value> {
    inspect(&files::root(snapshot)?, None, None)
}

/// Restore to a new sibling location without replacing any existing entry.
pub fn restore(snapshot: &Path, destination: &Path) -> Result<Value> {
    restore_inner(snapshot, destination, None)
}

/// Bind a restore to a previous preview, including all bytes copied to staging.
pub fn restore_checked(
    snapshot: &Path,
    destination: &Path,
    expected_digest: &str,
) -> Result<Value> {
    ensure!(
        expected_digest.len() == 64 && expected_digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "快照摘要格式错误"
    );
    restore_inner(snapshot, destination, Some(expected_digest))
}

fn restore_inner(snapshot: &Path, destination: &Path, expected: Option<&str>) -> Result<Value> {
    let root = files::root(snapshot)?;
    files::publish(&root, destination, |tmp| {
        let report = inspect(&root, Some(tmp), expected)?;
        database::activate(tmp, &report)?;
        Ok(report)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_checks_existing_archives_even_when_the_manifest_matches() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let archive = root.join("旧快照");
        let payload = archive.join("payload");
        fs::create_dir_all(&payload)?;
        let image = payload.join("index.sqlite3.image");
        let db = rusqlite::Connection::open(&image)?;
        crate::store::ensure_index_tables(&db)?;
        crate::store::write_meta(&db, "distribution:bad", &json!({"rows":[false]}))?;
        drop(db);
        let original = fs::read(&image)?;
        let doc = document(&files::collect(&payload, None, false)?, 0)?;
        fs::write(archive.join(MANIFEST), serde_json::to_vec(&doc)?)?;
        assert!(
            verify(&archive)
                .unwrap_err()
                .to_string()
                .contains("恢复预演")
        );
        let dest = root.join("验证副本");
        assert!(restore(&archive, &dest).is_err());
        assert!(!dest.exists());
        assert_eq!(fs::read(&image)?, original);
        Ok(())
    }

    #[test]
    fn migration_abort_and_destination_claim_leave_no_partial_publication() -> Result<()> {
        let base = tempfile::tempdir()?;
        let src = base.path().join("source");
        fs::create_dir(&src)?;
        let src = files::root(&src)?;
        let dest = base.path().join("dest");
        let aborted = files::publish(&src, &dest, |dir| {
            fs::write(dir.join("partial"), "not complete")?;
            anyhow::bail!("模拟中断")
        });
        assert_eq!(aborted.unwrap_err().to_string(), "模拟中断");
        assert!(!dest.exists());
        assert_eq!(fs::read_dir(base.path())?.count(), 1);
        let claimed = files::publish(&src, &dest, |dir| {
            fs::write(dir.join("complete"), "complete")?;
            fs::create_dir(&dest)?;
            Ok(json!({}))
        });
        let error = claimed.unwrap_err();
        assert!(dest.is_dir(), "unexpected failure before claim: {error:#}");
        assert!(fs::read_dir(&dest)?.next().is_none());
        fs::remove_dir(&dest)?;
        files::publish(&src, &dest, |dir| {
            fs::write(dir.join("complete"), "complete")?;
            Ok(json!({}))
        })?;
        assert_eq!(fs::read_to_string(dest.join("complete"))?, "complete");
        Ok(())
    }
}
