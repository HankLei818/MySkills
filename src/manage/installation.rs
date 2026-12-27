//! Only a verified directory is published, in one no-replace rename. The intent
//! and final receipt are exchanged in one SQLite transaction. On startup, no
//! file is moved until the user has confirmed the current, rechecked preview.
use super::*;
use crate::{access, recovery::move_new, store::meta};
use rusqlite::{Connection, params};
use upgrade::{found, verify_dir, writer};

pub(super) fn journal(dest: &Path) -> String {
    format!("install:{}", key(&dest.to_string_lossy()))
}

pub fn pending_installs(store: &Store) -> Result<usize> {
    Ok(store.db()?.query_row(
        "SELECT count(*) FROM meta WHERE key GLOB 'install:*'",
        [],
        |row| row.get(0),
    )?)
}

pub(super) fn allowed(store: &Store, agent: &str) -> Result<()> {
    ensure!(
        access::enabled(&store.config()?, &format!("skills|{agent}")),
        "目标来源已停用，请先在权限设置中核对"
    );
    Ok(())
}

fn stage(dest: &Path, op: &Value) -> PathBuf {
    dest.with_file_name(format!(".myskills-install-{}", text(&op["op"])))
}

fn begin(
    store: &Store,
    db: &Connection,
    dest: &Path,
    s: &Value,
    agent: &str,
    id: &str,
) -> Result<Value> {
    let mut op = json!({"op":id, "id":s["id"], "slug":s["slug"], "agent":agent,
        "version":s["version"], "path":dest, "time":now(), "undone":false, "action":"安装快照"});
    if let Some(batch) = crate::repository::migration::install_link(store, db, s, agent)? {
        op["migration"] = batch;
    }
    ensure!(
        db.execute(
            "INSERT INTO meta(key,data) VALUES (?,?)",
            params![journal(dest), op.to_string()],
        )? == 1,
        "安装意图未保存"
    );
    Ok(op)
}

fn prepare(store: &Store, db: &Connection, dest: &Path, s: &Value, op: &Value) -> Result<Value> {
    let root = dest.parent().context("目标目录不存在")?;
    if !found(root)? {
        fs::create_dir(root)?;
    }
    let parent = identity(root)?;
    let temp = stage(dest, op);
    copy_verified(&source(s)?, &temp, text(&op["version"]))?;
    ensure!(
        plan(store, s, text(&op["agent"]))? == dest && identity(root)? == parent,
        "安装位置已变化"
    );
    let mut ready = op.clone();
    ready["identity"] = json!(identity(&temp)?);
    ready["parentIdentity"] = json!(parent);
    if op.get("migration").is_some() {
        ready["targetIdentity"] = json!(package_identity(&temp)?);
        ready["parentTargetIdentity"] = json!(package_identity(root)?);
        ready["tree"] = json!(package_stamp(&temp)?);
    }
    ensure!(
        db.execute(
            "UPDATE meta SET data=? WHERE key=? AND data=?",
            params![ready.to_string(), journal(dest), op.to_string()]
        )? == 1,
        "安装意图已改变"
    );
    Ok(ready)
}

fn installed(store: &Store, op: &Value) -> Result<bool> {
    let agent = text(&op["agent"]);
    allowed(store, agent)?;
    let dest = location(store, agent, text(&op["slug"]))?;
    let root = dest.parent().context("目标目录不存在")?;
    let id = text(&op["op"]);
    ensure!(
        id.len() == 20
            && id.bytes().all(|b| b.is_ascii_hexdigit())
            && op["action"] == "安装快照"
            && op["undone"] == false
            && dest == Path::new(text(&op["path"]))
            && root.canonicalize()? == root
            && identity(root)? == op["parentIdentity"],
        "安装位置或操作记录已变化"
    );
    let temp = stage(&dest, op);
    let published = found(&dest)?;
    ensure!(published != found(&temp)?, "目标被占用或暂存副本缺失");
    let actual = if published { &dest } else { &temp };
    if op.get("migration").is_some() {
        ensure!(
            op["targetIdentity"] == package_identity(actual)?
                && op["parentTargetIdentity"] == package_identity(root)?
                && op["tree"] == package_stamp(actual)?,
            "安装位置或操作记录已变化"
        );
        crate::repository::migration::check_binding(store, op)?;
    }
    verify_dir(actual, text(&op["identity"]), text(&op["version"]))?;
    Ok(published)
}

fn clear(db: &Connection, op: &Value) -> Result<()> {
    let dest = Path::new(text(&op["path"]));
    ensure!(
        db.execute(
            "DELETE FROM meta WHERE key=? AND data=?",
            params![journal(dest), op.to_string()]
        )? == 1,
        "安装记录已更新，请重新核对"
    );
    Ok(())
}

fn finish(store: &Store, db: &Connection, op: &Value) -> Result<()> {
    let dest = Path::new(text(&op["path"]));
    if !installed(store, op)? {
        move_new(&stage(dest, op), dest).context("目标已占用或无写入权限")?;
        ensure!(installed(store, op)?, "写入后回读失败，请核对目录");
    }
    let tx = db.unchecked_transaction()?;
    clear(&tx, op)?;
    ensure!(
        tx.execute(
            "INSERT INTO ops(id,data) VALUES (?,?)",
            params![text(&op["op"]), op.to_string()]
        )? == 1,
        "未能保存安装回执"
    );
    tx.commit()?;
    Ok(())
}

pub fn install(store: &Store, s: &Value, agent: &str) -> Result<Value> {
    let _guard = writer(store)?;
    install_locked(store, s, agent, None)
}

/// Distribution reserves its exact operation ID before installing the first
/// item. Never attach a new batch to another interrupted install.
pub(super) fn install_locked(
    store: &Store,
    s: &Value,
    agent: &str,
    reserved: Option<&str>,
) -> Result<Value> {
    allowed(store, agent)?;
    let dest = location(store, agent, text(&s["slug"]))?;
    let db = store.db()?;
    let entry = meta(&db, &journal(&dest), Value::Null)?;
    let next = "安装未完成，请到「变更与回退」核对待处理项";
    let op = if entry.is_null() {
        plan(store, s, agent)?;
        let id = reserved.map(str::to_owned).unwrap_or_else(unique);
        let op = begin(store, &db, &dest, s, agent, &id)?;
        prepare(store, &db, &dest, s, &op).context(next)?
    } else {
        // Repeating the same request may complete one pending receipt, never
        // claim another package that happens to occupy this directory.
        ensure!(
            reserved.is_none()
                && entry["identity"].is_string()
                && entry["agent"] == agent
                && entry["id"] == s["id"]
                && entry["version"] == s["version"]
                && entry["slug"] == s["slug"]
                && Path::new(text(&entry["path"])) == dest,
            "{next}"
        );
        entry
    };
    finish(store, &db, &op).context(next)?;
    Ok(op)
}

fn preview(store: &Store, op: &Value) -> Value {
    let mut item = json!({"op":op["op"], "slug":op["slug"], "path":op["path"], "agent":op["agent"],
        "version":op["version"], "receipt":key(&op.to_string()), "installation":true,
        "recoverable":false,"action":"安装待核对"});
    if !op["identity"].is_string() {
        item["reason"] = json!("准备阶段中断，尚未移入正式位置。可关闭记录后重新安装。");
    } else {
        match installed(store, op) {
            Ok(done) => {
                item["recoverable"] = json!(true);
                item["installed"] = json!(done);
                item["action"] = json!(if done {
                    "安装待补回执"
                } else {
                    "安装待完成"
                });
                item["reason"] = json!(if done {
                    "已核对正式位置和完整包指纹。只补记安装回执，不重复写文件。"
                } else {
                    "已核对暂存副本。确认后整包移入空位置，回读后登记安装回执。"
                });
            }
            Err(e) => item["reason"] = json!(format!("已保留现场，无法自动继续 · {e}")),
        }
    }
    item
}

pub(super) fn interrupted(store: &Store) -> Result<Vec<Value>> {
    let db = store.db()?;
    let mut stmt =
        db.prepare("SELECT key,data FROM meta WHERE key GLOB 'install:*' ORDER BY rowid DESC")?;
    let mut items = Vec::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (k, raw) = row?;
        let op: Value = serde_json::from_str(&raw)?;
        ensure!(
            k == journal(Path::new(text(&op["path"]))),
            "安装意图与目标不一致"
        );
        items.push(preview(store, &op));
    }
    Ok(items)
}

fn checked(store: &Store, db: &Connection, item: &Value) -> Result<Value> {
    let path = Path::new(text(&item["path"]));
    let op = meta(db, &journal(path), Value::Null)?;
    ensure!(
        !op.is_null() && preview(store, &op) == *item,
        "安装状态已变化，请重新核对"
    );
    Ok(op)
}

pub(super) fn recover(store: &Store, item: &Value) -> Result<()> {
    let _guard = writer(store)?;
    ensure!(item["recoverable"] == true, "未能核验，请先检查文件");
    let db = store.db()?;
    finish(store, &db, &checked(store, &db, item)?)
}

/// With explicit confirmation, retire only an untrusted or incomplete intent.
/// Never erase an unverified file, even if it is in our staging directory.
pub fn dismiss_install(store: &Store, item: &Value) -> Result<()> {
    let _guard = writer(store)?;
    ensure!(item["recoverable"] == false, "此安装可以继续，请重新核对");
    let db = store.db()?;
    clear(&db, &checked(store, &db, item)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_at_each_publication_boundary() -> Result<()> {
        for step in 0..=5 {
            let tmp = tempfile::tempdir()?;
            let home = tmp.path().join("home");
            let package = home.join(".agents/skills/example");
            fs::create_dir_all(&package)?;
            fs::write(package.join("SKILL.md"), "example")?;
            fs::create_dir_all(home.join(".codex"))?;
            let store = Store::new(home, tmp.path().join("app"))?;
            let s = store.inventory()?.remove(0);
            let dest = plan(&store, &s, "Codex")?;
            let db = store.db()?;
            let op = begin(&store, &db, &dest, &s, "Codex", &unique())?;
            let temp = stage(&dest, &op);
            match step {
                0 => (), // Only the durable intent exists.
                1 => fs::create_dir(dest.parent().unwrap())?,
                2 => {
                    fs::create_dir_all(&temp)?;
                    fs::write(temp.join("partial"), "interrupted")?;
                }
                _ => {
                    let ready = prepare(&store, &db, &dest, &s, &op)?;
                    if step >= 4 {
                        move_new(&temp, &dest)?;
                    }
                    if step == 5 {
                        assert!(installed(&store, &ready)?);
                    }
                }
            }
            drop(db);
            let store = Store::new(store.home, store.data)?;
            assert_eq!(pending_installs(&store)?, 1);
            let item = interrupted(&store)?.pop().unwrap();
            assert_eq!(dest.exists(), step >= 4);
            if step < 3 {
                assert!(recover(&store, &item).is_err());
                dismiss_install(&store, &item)?;
                assert!(!dest.exists());
                if step == 2 {
                    assert_eq!(fs::read_to_string(temp.join("partial"))?, "interrupted");
                }
                install(&store, &s, "Codex")?;
            } else {
                assert_eq!(item["installed"], step >= 4);
                assert!(dismiss_install(&store, &item).is_err());
                recover(&store, &item)?;
                assert!(!temp.exists());
            }
            assert_eq!(store.load()?.changes.len(), 1);
            assert_eq!(pending_installs(&store)?, 0);
            assert_eq!(fingerprint(&dest), s["version"]);
        }
        Ok(())
    }
}
