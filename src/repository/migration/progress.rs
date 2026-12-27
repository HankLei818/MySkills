//! A Git fetch produces an independent draft. Only a journaled install can
//! attach a destination to it. Reopening this page never resumes a write.
use super::*;
use crate::{
    access, catalog, manage,
    store::{self, Store, meta},
};
use rusqlite::{Connection, OpenFlags, params};

const CHANGED: &str = "位置或内容已变化，保留现有文件";
const DISABLED: &str = "来源已停用，保留原位置";

#[cfg(test)]
mod tests;

// Repository-only callers do not have to create a workspace. Never create an
// empty database that could be mistaken for permission to use a restored one.
pub(in crate::repository) fn index(data: &Path, write: bool) -> Result<Option<Connection>> {
    let path = store::check_database(data, "index.sqlite3")?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let mode = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA trusted_schema=OFF")?;
    Ok(Some(db))
}
fn restored(db: &Connection) -> Result<bool> {
    let setup = meta(db, "setup", Value::Null)?;
    Ok(setup == "restored"
        || (setup != "ready" && !meta(db, "migration:workspace", Value::Null)?.is_null()))
}

pub(in crate::repository) fn restricted(data: &Path) -> Result<bool> {
    index(data, false)?.as_ref().map_or(Ok(false), restored)
}
fn draft_key(id: &str) -> String {
    format!("migration:draft:{id}")
}

/// Persist the expected identity *before* the exclusive rename. On a crash the
/// directory either verifies or remains explicitly unresolved, never reissued.
pub(in crate::repository) fn publish(
    data: &Path,
    repo: &Value,
    item: &mut Value,
    staged: &Path,
    merged: bool,
) -> Result<()> {
    let batch = field(item, "batch").to_owned();
    let slug = field(item, "slug").to_owned();
    ensure!(
        portable::portable_id(&batch) && portable::valid_slug(&slug),
        CHANGED
    );
    let drafts = data.join("drafts");
    ensure!(!linked(&drafts)? && !linked(staged)?, CHANGED);
    let live = drafts.canonicalize()?.join(&batch);
    let path = live.join(&slug);
    let source = staged.join(&slug);
    let id = catalog::key(&path.to_string_lossy());
    item["path"] = json!(path);
    item["id"] = json!(id);
    item["targetIdentity"] = json!(manage::package_identity(&source)?);
    let Some(mut db) = index(data, true)? else {
        return Ok(crate::recovery::move_new(staged, &live)?);
    };
    let version = catalog::fingerprint(&source);
    ensure!(!version.is_empty(), CHANGED);
    let record = json!({"op":batch,"repo":repo["id"],"key":item["key"],"slug":slug,
        "draftId":id,"time":store::now(),"item":item,"version":version,"merged":merged,
        "workspaceIdentity":manage::package_identity(data)?, "tree":manage::package_stamp(&source)?});
    let key = draft_key(&id);
    let encoded = record.to_string();
    let tx = db.transaction()?;
    ensure!(
        !restored(&tx)? && access::enabled(&store::read_config(&tx)?, "skills|草稿"),
        DISABLED
    );
    tx.execute(
        "INSERT INTO meta(key,data) VALUES(?, ?)",
        params![key, encoded],
    )?;
    tx.commit()?;
    if let Err(e) = crate::recovery::move_new(staged, &live) {
        db.execute(
            "DELETE FROM meta WHERE key=? AND data=?",
            params![key, encoded],
        )?;
        return Err(e.into());
    }
    Ok(())
}

fn own_workspace(store: &Store, receipt: &Value) -> Result<()> {
    ensure!(
        receipt["historical"] != true
            && portable::portable_id(field(receipt, "op"))
            && portable::valid_slug(field(receipt, "slug"))
            && receipt["workspaceIdentity"] == manage::package_identity(&store.data)?,
        CHANGED
    );
    Ok(())
}

fn draft_valid(store: &Store, config: &Value, receipt: &Value) -> Result<()> {
    ensure!(access::enabled(config, "skills|草稿"), DISABLED);
    own_workspace(store, receipt)?;
    let item = &receipt["item"];
    let drafts = store.data.join("drafts");
    let parent = drafts.join(field(receipt, "op"));
    let path = parent.join(field(receipt, "slug"));
    ensure!(
        item["id"] == receipt["draftId"]
            && item["batch"] == receipt["op"]
            && item["slug"] == receipt["slug"]
            && item["key"] == receipt["key"]
            && item["id"] == catalog::key(&path.to_string_lossy())
            && Path::new(field(item, "path")) == path
            && !linked(&drafts)?
            && !linked(&parent)?
            && item["targetIdentity"] == manage::package_identity(&path)?
            && path.canonicalize()? == path
            && receipt["tree"] == manage::package_stamp(&path)?
            && !field(receipt, "version").is_empty()
            && receipt["version"] == catalog::fingerprint(&path),
        CHANGED
    );
    Ok(())
}

/// Called under the ordinary installation lock. Link only the exact local
/// draft. A copied catalog entry, a replaced parent or an old receipt is inert.
pub(crate) fn install_link(
    store: &Store,
    db: &Connection,
    skill: &Value,
    agent: &str,
) -> Result<Option<Value>> {
    let id = field(skill, "id");
    let receipt = meta(db, &draft_key(id), Value::Null)?;
    if receipt.is_null() {
        return Ok(None);
    }
    ensure!(!restored(db)?, DISABLED);
    draft_valid(store, &store::read_config(db)?, &receipt)?;
    let loc = &skill["locations"][0];
    ensure!(
        skill["version"] == receipt["version"]
            && skill["slug"] == receipt["slug"]
            && receipt["draftId"] == id
            && loc["agent"] == "草稿"
            && loc["path"] == receipt["item"]["path"]
            && loc["target"] == loc["path"]
            && loc["targetIdentity"] == receipt["item"]["targetIdentity"],
        CHANGED
    );
    let active: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM ops WHERE json_extract(data,'$.migration')=? AND
          json_extract(data,'$.agent')=? AND json_extract(data,'$.undone') IS NOT 1)",
        params![field(&receipt, "op"), agent],
        |r| r.get(0),
    )?;
    ensure!(!active, "同名位置已占用，保留原有文件");
    Ok(Some(receipt["op"].clone()))
}

pub(crate) fn check_binding(store: &Store, op: &Value) -> Result<()> {
    let db = store.db()?;
    ensure!(!restored(&db)?, DISABLED);
    let receipt = meta(&db, &draft_key(field(op, "id")), Value::Null)?;
    own_workspace(store, &receipt)?;
    ensure!(
        op["migration"] == receipt["op"]
            && op["id"] == receipt["draftId"]
            && op["version"] == receipt["version"]
            && op["slug"] == receipt["slug"],
        CHANGED
    );
    Ok(())
}

fn paired(store: &Store, config: &Value, receipt: &Value, op: &Value) -> Result<()> {
    own_workspace(store, receipt)?;
    let agent = field(op, "agent");
    ensure!(
        op["migration"] == receipt["op"]
            && op["historical"] != true
            && op["action"] == "安装快照"
            && op["id"] == receipt["draftId"]
            && op["slug"] == receipt["slug"]
            && op["version"] == receipt["version"]
            && !field(op, "version").is_empty()
            && access::enabled(config, &format!("skills|{agent}")),
        CHANGED
    );
    let target = manage::location(store, agent, field(op, "slug"))?;
    let parent = target.parent().context(CHANGED)?;
    ensure!(
        Path::new(field(op, "path")) == target
            && parent.canonicalize()? == parent
            && op["parentTargetIdentity"] == manage::package_identity(parent)?
            && op["targetIdentity"] == manage::package_identity(&target)?
            && op["tree"] == manage::package_stamp(&target)?
            && op["version"] == catalog::fingerprint(&target),
        CHANGED
    );
    Ok(())
}

// Also enforce this on the generic history/rollback route.
pub(crate) fn verify_live(store: &Store, db: &Connection, op: &Value) -> Result<()> {
    if op.get("migration").is_some() {
        ensure!(!restored(db)?, DISABLED);
        let record = meta(db, &draft_key(field(op, "id")), Value::Null)?;
        paired(store, &store::read_config(db)?, &record, op)?;
    }
    Ok(())
}

// Keep one latest operation per draft and destination. A pending installation
// blocks a repeat even when publication happened immediately before a crash.
fn linked_ops(db: &Connection) -> Result<HashMap<String, BTreeMap<String, Value>>> {
    let mut grouped = HashMap::<String, BTreeMap<String, Value>>::new();
    for (sql, pending) in [
        (
            "SELECT id,data FROM ops WHERE json_extract(data,'$.migration') IS NOT NULL ORDER BY rowid",
            false,
        ),
        (
            "SELECT key,data FROM meta WHERE key GLOB 'install:*' ORDER BY rowid",
            true,
        ),
    ] {
        let mut st = db.prepare(sql)?;
        let mut rows = st.query([])?;
        while let Some(row) = rows.next()? {
            let mut op: Value = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let Some(batch) = op["migration"].as_str().map(str::to_owned) else {
                continue;
            };
            if pending || row.get::<_, String>(0)? != field(&op, "op") {
                op["pending"] = json!(true)
            }
            grouped
                .entry(batch)
                .or_default()
                .insert(field(&op, "agent").to_owned(), op);
        }
    }
    Ok(grouped)
}

fn row(store: &Store, config: &Value, receipt: &Value, op: &Value, historical: bool) -> Value {
    let stage = if historical || op["historical"] == true {
        "historical"
    } else if op.is_null() {
        if draft_valid(store, config, receipt).is_ok() {
            "retrieved"
        } else {
            "changed"
        }
    } else if op["pending"] == true
        || op["id"] != receipt["draftId"]
        || op["slug"] != receipt["slug"]
    {
        "changed"
    } else if op["undone"] == true {
        "reverted"
    } else if op["undone"] == false && paired(store, config, receipt, op).is_ok() {
        "deployed"
    } else {
        "changed"
    };
    let mut result = json!({"op":receipt["op"],"repo":receipt["repo"],"key":receipt["key"],
        "slug":receipt["slug"],"draftId":receipt["draftId"],"merged":receipt["merged"]==true,
        "agent":field(op,"agent"),"stage":stage,"undoOp":(stage=="deployed").then_some(&op["op"]),
        "time":op.get("time").unwrap_or(&receipt["time"])});
    if stage != "historical" {
        result["item"] = receipt["item"].clone();
    }
    result
}

/// Read the current counts and compare with the immutable restore receipt.
/// Restricted and imported histories never dereference any path from the old host.
pub fn progress(store: &Store) -> Result<Value> {
    let mut db = index(&store.data, false)?.context("缺少本机索引")?;
    let tx = db.transaction()?;
    let restricted = restored(&tx)?;
    let workspace = meta(&tx, "migration:workspace", Value::Null)?;
    let lab = crate::lab::database::read(&store.data, Duration::from_secs(5))?;
    let mut result = crate::migration::record_counts(&tx, lab.as_ref())?;
    let config = if restricted {
        Value::Null
    } else {
        store::read_config(&tx)?
    };
    let mut draft_rows = vec![];
    {
        let mut st = tx.prepare(
            "SELECT key,data FROM meta WHERE key GLOB 'migration:draft:*' ORDER BY rowid DESC",
        )?;
        let mut rows = st.query([])?;
        while let Some(row) = rows.next()? {
            let mut receipt: Value = serde_json::from_str(&row.get::<_, String>(1)?)?;
            if row.get::<_, String>(0)? != draft_key(field(&receipt, "draftId")) {
                receipt["historical"] = json!(true);
            }
            draft_rows.push(receipt);
        }
    }
    let ops = if draft_rows.is_empty() {
        HashMap::new()
    } else {
        linked_ops(&tx)?
    };
    tx.commit()?;
    let mut rows = vec![];
    for receipt in draft_rows {
        let historical =
            restricted || receipt["historical"] == true || own_workspace(store, &receipt).is_err();
        match ops.get(field(&receipt, "op")) {
            Some(agents) => {
                for op in agents.values() {
                    rows.push(row(store, &config, &receipt, op, historical))
                }
            }
            None => rows.push(row(store, &config, &receipt, &Value::Null, historical)),
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r["time"].as_i64()));
    result["restricted"] = json!(restricted);
    result["workspace"] = workspace;
    result["receipts"] = Value::Array(rows);
    Ok(result)
}

/// Reuse the installation rollback lock, no-replace transfer and authentic
/// operation check. A caller cannot pair one receipt with another destination.
pub fn rollback(store: &Store, op: &str, undo_op: &str) -> Result<()> {
    ensure!(portable::portable_id(op), CHANGED);
    let db = store.db()?;
    ensure!(!restored(&db)?, DISABLED);
    let raw: String = db.query_row("SELECT data FROM ops WHERE id=?", [undo_op], |r| r.get(0))?;
    let install: Value = serde_json::from_str(&raw)?;
    ensure!(
        install["op"] == undo_op
            && install["migration"] == op
            && install["action"] == "安装快照"
            && install["undone"] == false
            && install["historical"] != true,
        CHANGED
    );
    drop(db);
    manage::undo(store, &install)
}
