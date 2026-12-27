//! A completed operation is not evidence that the original issue is gone.
//! Check only the recorded entry. The receipt and catalog change together.
use super::*;
use crate::{
    access, manage,
    store::{self, Dataset, meta, write_meta},
};
use rusqlite::TransactionBehavior;

const MANUAL: &str = "cleanup_rechecks";
const STALE: &str = "记录已更新，请刷新后重试";
const DISABLED: &str = "原位置已停用，请重新核对读取范围";

fn manual(conn: &Connection) -> Result<V> {
    let records = meta(conn, MANUAL, json!({}))?;
    ensure!(records.is_object(), "已有目录索引无效");
    Ok(records)
}

pub fn list(db: &Store) -> Result<Vec<V>> {
    with_entries(db, &entries(db)?)
}

pub fn with_entries(db: &Store, entries: &[V]) -> Result<Vec<V>> {
    let mut rows = entries.to_vec();
    rows.retain(|r| r["check"].is_object() && r["historical"] != true);
    rows.extend(manual(&db.db()?)?.as_object().unwrap().values().cloned());
    rows.sort_by_key(|r| std::cmp::Reverse(r["time"].as_i64().unwrap_or(0)));
    Ok(rows)
}

/// No filesystem reads while rendering the location picker.
pub fn supported(db: &Store, loc: &V) -> bool {
    let path = Path::new(text(&loc["path"]));
    match text(&loc["scope"]) {
        "个人" => catalog::ROOTS.iter().any(|&(agent, root)| {
            loc["agent"] == agent && path.parent() == Some(db.home.join(root).as_path())
        }),
        "共享" => {
            loc["agent"] == "共享目录"
                && path.parent() == Some(db.home.join(".agents/skills").as_path())
        }
        "草稿" => loc["agent"] == "草稿",
        _ => false,
    }
}

fn parent(db: &Store, config: &V, item: &V) -> Result<String> {
    let path = Path::new(text(&item["path"]));
    let agent = text(&item["agent"]);
    ensure!(
        access::enabled(config, &format!("skills|{agent}")),
        DISABLED
    );
    if agent == "共享目录" {
        ensure!(supported(db, item) && token(name(path)), DISABLED);
        dir(&db.home)?;
        dir(&db.home.join(".agents"))?;
        dir(&db.home.join(".agents/skills"))?;
    } else {
        allowed_parent(db, path, agent)?;
    }
    parent_identity(path)
}

pub fn remember(db: &Store, ds: &Dataset, index: usize, position: usize, kind: usize) -> Result<V> {
    let s = ds.skills.get(index).context(STALE)?;
    let loc = locs(s).get(position).context(STALE)?;
    ensure!(
        kind <= 2
            && (loc["broken"] == true) == (kind == 0)
            && loc["blocked"] != true
            && supported(db, loc),
        STALE
    );
    let mut conn = db.db()?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    store::check_scope(&tx, &ds.config, ds.scope_revision)?;
    ensure!(meta(&tx, "setup", V::Null)? == "ready", DISABLED);
    let catalog = meta(&tx, "catalog", json!([]))?;
    ensure!(
        catalog.as_array().context(STALE)?.iter().any(|row| {
            row["id"] == s["id"] && row["version"] == s["version"] && locs(row).contains(loc)
        }),
        STALE
    );
    let identity = parent(db, &ds.config, loc)?;
    let mut all = manual(&tx)?;
    if let Some(existing) = all.as_object().unwrap().values().find(|r| {
        r["path"] == loc["path"]
            && r["kind"] == kind
            && r["check"]["state"] != "resolved"
            && !matches!(text(&r["check"]["after"]), "occupied" | "changed")
    }) {
        return Ok(existing.clone());
    }
    let op = uid();
    let item = json!({
        "op":op,"manual":true,"kind":kind,"item":s["id"],"slug":s["slug"],
        "path":loc["path"],"agent":loc["agent"],"scope":loc["scope"],
        "target":loc["target"],"targetIdentity":loc["targetIdentity"],
        "version":s["version"],"broken":loc["broken"],"link":loc["link"],
        "parentIdentity":identity,"time":now(),"check":{"state":"pending"}
    });
    all[&op] = item.clone();
    write_meta(&tx, MANUAL, &all)?;
    tx.commit()?;
    Ok(item)
}

// Only direct packages in approved roots can establish a repaired link.
// Reading a link destination does not grant permission to scan its contents.
fn authorized(db: &Store, config: &V, target: &Path) -> bool {
    catalog::ROOTS
        .iter()
        .copied()
        .chain([("共享目录", ".agents/skills")])
        .any(|(agent, root)| {
            if !access::enabled(config, &format!("skills|{agent}")) {
                return false;
            }
            let base = db.home.join(root);
            Some(base.as_path()) == target.parent()
                && base
                    .ancestors()
                    .take_while(|p| *p != db.home)
                    .all(|p| dir(p).is_ok())
        })
}

#[derive(PartialEq)]
struct Observation(&'static str, Option<V>);

fn observe(db: &Store, config: &V, item: &V) -> Result<Observation> {
    if parent(db, config, item)? != item["parentIdentity"] {
        return Ok(Observation("changed", None));
    }
    let path = Path::new(text(&item["path"]));
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Observation("missing", None)),
        Err(e) => return Err(e.into()),
    };
    if item["manual"] != true || item["link"] != linked_meta(&meta) {
        return Ok(Observation("occupied", None));
    }
    let target = match path.canonicalize() {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound && item["broken"] == true => {
            return Ok(Observation("broken", None));
        }
        Err(e) => return Err(e.into()),
    };
    if linked_meta(&meta) {
        ensure!(authorized(db, config, &target), DISABLED);
    }
    if item["broken"] == true {
        if let Some(row) = catalog::inspect_location(
            config,
            path,
            text(&item["agent"]),
            text(&item["scope"]),
            &target,
        ) && row["slug"] == item["slug"]
            && row["locations"][0]["link"] == true
        {
            return Ok(Observation("repaired", Some(row)));
        }
    } else if !text(&item["version"]).is_empty()
        && item["target"] == json!(target)
        && item["targetIdentity"] == manage::package_identity(&target)?
        && item["version"] == catalog::fingerprint(&target)
    {
        return Ok(Observation("unchanged", None));
    }
    Ok(Observation("changed", None))
}

fn patch(tx: &Connection, item: &V, replacement: Option<&V>, at: i64) -> Result<()> {
    let mut rows: Vec<V> = serde_json::from_value(meta(tx, "catalog", json!([]))?)?;
    let mut edited = false;
    for row in &mut rows {
        let Some(loc) = locs(row).iter().find(|l| l["path"] == item["path"]) else {
            continue;
        };
        if replacement.is_some_and(|r| r["id"] == row["id"] && &r["locations"][0] == loc) {
            return Ok(());
        }
        ensure!(
            row["id"] == item["item"]
                && loc["agent"] == item["agent"]
                && loc["broken"] == item["broken"]
                && loc["target"] == item["target"]
                && loc["targetIdentity"] == item["targetIdentity"]
                && (item["manual"] != true || item["version"] == row["version"]),
            STALE
        );
        row["locations"]
            .as_array_mut()
            .context(STALE)?
            .retain(|l| l["path"] != item["path"]);
        edited = true;
    }
    rows.retain(|s| !locs(s).is_empty());
    if let Some(new) = replacement {
        let added = &new["locations"][0];
        if let Some(row) = rows.iter_mut().find(|r| r["id"] == new["id"]) {
            ensure!(
                row["version"] == new["version"]
                    && row["slug"] == new["slug"]
                    && locs(row)
                        .iter()
                        .all(|l| l["targetIdentity"] == added["targetIdentity"]),
                STALE
            );
            row["locations"]
                .as_array_mut()
                .context(STALE)?
                .push(added.clone());
        } else {
            let mut row = new.clone();
            row["observedSince"] = json!(at);
            rows.push(row);
            rows.sort_by(|a, b| text(&a["id"]).cmp(text(&b["id"])));
        }
        edited = true;
    }
    if edited {
        Store::publish_catalog(tx, &rows, at)?;
        store::invalidate_scans(tx)?;
    }
    Ok(())
}

fn validate(db: &Store, conn: &Connection, item: &V) -> Result<()> {
    ensure!(meta(conn, "setup", V::Null)? == "ready", DISABLED);
    ensure!(
        item["historical"] != true
            && matches!(text(&item["check"]["state"]), "pending" | "unresolved")
            && (item["state"] == "saved"
                || !matches!(text(&item["check"]["after"]), "changed" | "occupied")),
        STALE
    );
    if item["manual"] == true {
        ensure!(manual(conn)?[text(&item["op"])] == *item, STALE);
    } else {
        check_saved(db, conn, item)?;
    }
    Ok(())
}

pub fn run(db: &Store, item: &V, p: &Progress) -> Result<V> {
    p.total.store(2, Ordering::Release);
    ensure!(p.running(), "操作已取消");
    let mut conn = db.db()?;
    validate(db, &conn, item)?;
    let config = store::read_config(&conn)?;
    let observation = observe(db, &config, item)?;
    p.done.store(1, Ordering::Release);
    ensure!(p.running(), "操作已取消");
    let tx = loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        validate(db, &tx, item)?;
        ensure!(
            store::read_config(&tx)? == config && observation == observe(db, &config, item)?,
            STALE
        );
        if p.paused.load(Ordering::Acquire) {
            drop(tx);
            ensure!(p.running(), "操作已取消");
            continue;
        }
        break tx;
    };
    ensure!(begin_commit(p), "操作已取消");
    let Observation(after, row) = observation;
    let at = now();
    let state = if matches!(after, "missing" | "repaired") {
        patch(&tx, item, row.as_ref(), at)?;
        "resolved"
    } else {
        "unresolved"
    };
    let mut updated = item.clone();
    updated["check"] = json!({"state":state, "after":after, "at":at});
    let op = text(&item["op"]);
    if item["manual"] == true {
        let mut all = manual(&tx)?;
        all[op] = updated.clone();
        write_meta(&tx, MANUAL, &all)?;
    } else {
        tx.execute(
            "UPDATE recovery_receipts SET data=? WHERE id=?",
            params![updated.to_string(), op],
        )?;
    }
    tx.commit()?;
    p.done.store(2, Ordering::Release);
    Ok(updated)
}
