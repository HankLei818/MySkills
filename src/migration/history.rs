//! A restore can share both home and filesystem identities with a live workspace.
//! Preserving a receipt must never transfer control over the live installation.
use super::*;
use crate::catalog::{key, text};
use rusqlite::Connection;

pub(super) fn archive(db: &Connection, data: &Path) -> Result<()> {
    crate::manage::archive_distributions(db)?;
    let mut q =
        db.prepare("SELECT key,data FROM meta WHERE key GLOB 'install:*' ORDER BY rowid")?;
    let intents = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (journal, raw) in intents {
        let intent: Value = serde_json::from_str(&raw)?;
        let id = key(&format!("{journal}\0{raw}"));
        let entry = json!({"op":intent["op"], "id":intent["id"], "slug":intent["slug"],
            "path":intent["path"], "agent":intent["agent"], "version":intent["version"],
            "time":intent["time"], "action":"安装中断", "journal":journal, "intent":intent});
        db.execute(
            "INSERT INTO ops VALUES(?,?)",
            [format!("history:{id}"), entry.to_string()],
        )?;
    }
    db.execute("DELETE FROM meta WHERE key GLOB 'install:*'", [])?;
    // An upgrade interrupted between swaps may have a file receipt only.
    // Read from the private staging copy, never from paths named in receipts.
    let upgrades = data.join("upgrades");
    if upgrades.try_exists()? {
        for dir in fs::read_dir(upgrades)? {
            let dir = dir?;
            let id = dir.file_name();
            let id = id.to_str().context("无法识别升级快照")?;
            let path = dir.path().join("receipt.json");
            if id.len() != 20
                || !id.bytes().all(|b| b.is_ascii_hexdigit())
                || !dir.file_type()?.is_dir()
                || !path.try_exists()?
            {
                continue;
            }
            ensure!(path.metadata()?.len() <= 64 * 1024, "升级回执过大");
            let mut op: Value = serde_json::from_slice(&fs::read(path)?)?;
            ensure!(
                op["op"] == id && op["action"] == "升级快照",
                "升级回执与目录不符"
            );
            if text(&op["previous"]).is_empty() {
                continue;
            }
            op["action"] = json!("升级中断");
            db.execute(
                "INSERT OR IGNORE INTO ops VALUES(?,?)",
                [id, &op.to_string()],
            )?;
        }
    }
    // A null active flag is deliberately distinct from both an active receipt
    // and an actual rollback, even to older clients that do not know historical.
    db.execute(
        "UPDATE ops SET data=json_set(data, '$.historical',json('true'),
        '$.wasUndone', json(coalesce(data->'$.wasUndone',data->'$.undone')), '$.undone',NULL)
        WHERE json_type(data)='object'",
        [],
    )?;
    db.execute(
        "DELETE FROM meta WHERE key IN ('cleanup_rechecks','migration:workspace')",
        [],
    )?;
    // Never use saved paths or device identities to control a restored copy.
    db.execute(
        "UPDATE meta SET data=json_set(json_remove(data,'$.item','$.workspaceIdentity'),
            '$.historical',json('true')) WHERE key GLOB 'migration:draft:*'",
        [],
    )?;
    let receipts: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema
        WHERE type='table' AND name='recovery_receipts')",
        [],
        |r| r.get(0),
    )?;
    if receipts {
        db.execute(
            "UPDATE recovery_receipts SET data=json_set(data,'$.historical',json('true'))",
            [],
        )?;
    }
    Ok(())
}
