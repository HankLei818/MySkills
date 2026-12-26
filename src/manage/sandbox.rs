//! Private working copies, outside discovery and deployment. Only the exact
//! original, unmodified working copy can be discarded by the application.
use super::*;
use crate::{access, recovery::move_new, store::meta};
use adoption::{indexed, matches_index, private_root, stamp};
use rusqlite::{TransactionBehavior, params};
use upgrade::{verify_dir, writer};

const ROOT: &str = ".sandboxes";

pub(crate) fn scoped(store: &Store, config: &Value, location: &Value) -> bool {
    let path = Path::new(text(&location["path"]));
    let target = Path::new(text(&location["target"]));
    let registered = |p: &Path| {
        config["roots"].as_array().into_iter().flatten().any(|r| {
            p.starts_with(text(r)) && access::enabled(config, &format!("folder|{}", text(r)))
        })
    };
    let allowed = if location["scope"] == "登记" {
        registered(path)
    } else {
        access::enabled(config, &format!("skills|{}", text(&location["agent"])))
    };
    if !allowed {
        return false;
    }

    // Validate the indexed target before source() probes the filesystem. A
    // personal link can outlive permission to inspect its physical directory.
    let drafts = store.data.join("drafts");
    let project = store.home.join("Projects");
    if !access::enabled(config, "project")
        && (matches!(text(&location["scope"]), "项目" | "源码")
            || [path, target]
                .iter()
                .any(|p| p.starts_with(&project) && !p.starts_with(&drafts) && !registered(p)))
    {
        return false;
    }
    if path != target && !registered(target) {
        if target.starts_with(drafts) {
            return access::enabled(config, "skills|草稿");
        }
        for (agent, folder) in ROOTS.iter().copied().chain([
            ("共享目录", ".agents/skills"),
            ("Codex", ".codex/product-factory"),
        ]) {
            if target.starts_with(store.home.join(folder)) {
                return access::enabled(config, &format!("skills|{agent}"));
            }
        }
        if config["disabledRoots"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|r| target.starts_with(text(r)))
        {
            return false;
        }
    }
    true
}

pub fn sandbox(store: &Store, s: &Value) -> Result<Value> {
    let _guard = writer(store)?;
    let actual = indexed(store, text(&s["id"]))?;
    matches_index(s, &actual)?;
    let config = store.config()?;
    let loc = &actual["locations"][0];
    ensure!(
        scoped(store, &config, loc),
        "原位置已停用，请重新核对读取范围"
    );
    let source = source(&actual)?;
    ensure!(
        !store.data.starts_with(&source) && !source.starts_with(store.data.join(ROOT)),
        "原包与隔离区重叠"
    );
    let root = private_root(store, ROOT)?;
    let id = unique();
    let dest = root.join(&id);
    let temp = tempfile::tempdir_in(&root)?;
    let copy = temp.path().join("copy");
    let version = text(&actual["version"]);
    copy_verified(&source, &copy, version)?;
    let identity = identity(&copy)?;
    verify_dir(&copy, &identity, version)?;
    ensure!(
        store.config()? == config && fingerprint(&source) == version,
        "来源或读取范围已变化，请重扫"
    );
    let record = json!({"op":id,"id":actual["id"],"slug":actual["slug"],"path":dest,
        "version":version,"time":now(),"identity":identity,"tree":stamp(&copy)?});
    let mut db = store.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO meta(key,data) VALUES (?,?)",
        params![format!("sandbox:{id}"), record.to_string()],
    )?;
    move_new(&copy, &dest)?;
    verify_dir(&dest, &identity, version)?;
    tx.commit()?;
    Ok(record)
}

pub fn sandboxes(store: &Store) -> Result<Vec<Value>> {
    let db = store.db()?;
    let mut query =
        db.prepare("SELECT data FROM meta WHERE key GLOB 'sandbox:*' ORDER BY rowid DESC")?;
    let mut copies = Vec::new();
    for row in query.query_map([], |r| r.get::<_, String>(0))? {
        copies.push(serde_json::from_str(&row?)?);
    }
    Ok(copies)
}

pub fn discard_sandbox(store: &Store, preview: &Value) -> Result<()> {
    let _guard = writer(store)?;
    let id = text(&preview["op"]);
    ensure!(
        id.len() == 20 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "隔离副本编号无效"
    );
    let key = format!("sandbox:{id}");
    let mut db = store.db()?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved = meta(&tx, &key, Value::Null)?;
    ensure!(saved == *preview, "隔离副本记录已变动，请重新核对");
    let root = store.data.join(ROOT);
    let path = root.join(id);
    ensure!(
        path == Path::new(text(&saved["path"])) && path.canonicalize()? == path,
        "隔离目录或路径已变化，已保留文件"
    );
    let check = |p: &Path| -> Result<()> {
        verify_dir(p, text(&saved["identity"]), text(&saved["version"]))?;
        ensure!(
            stamp(p)? == saved["tree"],
            "副本文件或权限已变化，已保留你的改动"
        );
        Ok(())
    };
    check(&path)?;
    tx.execute("DELETE FROM meta WHERE key=?", [&key])?;
    let retired = root.join(format!(".discard-{}", unique()));
    move_new(&path, &retired)?;
    if let Err(error) = check(&retired).and_then(|_| tx.commit().map_err(Into::into)) {
        move_new(&retired, &path)
            .with_context(|| format!("副本有变化，保留在 {}", retired.display()))?;
        return Err(error);
    }
    fs::remove_dir_all(&retired)
        .with_context(|| format!("清理未完成，保留在 {}", retired.display()))?;
    Ok(())
}
