//! Adoption records an existing personal installation without moving or writing
//! that installation. Its first receipt can authorize an upgrade, never removal.
use super::*;
use crate::{
    recovery::{ensure_independent, move_new},
    store::meta,
};
use rusqlite::params;
use sha2::{Digest, Sha256};
use upgrade::{verify_dir, writer};
use walkdir::WalkDir;

pub(super) fn indexed(store: &Store, id: &str) -> Result<Value> {
    let catalog = meta(&store.db()?, "catalog", json!([]))?;
    catalog
        .as_array()
        .context("技能索引无效")?
        .iter()
        .find(|s| s["id"] == id)
        .cloned()
        .context("找不到此前扫描的技能，请重新扫描")
}

pub(super) fn matches_index(skill: &Value, actual: &Value) -> Result<()> {
    ensure!(
        ["id", "slug", "version", "locations"]
            .iter()
            .all(|k| actual[*k] == skill[*k])
            && !text(&skill["version"]).is_empty(),
        "位置或版本与索引不同，请重新扫描"
    );
    Ok(())
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::owned;

#[cfg(unix)]
fn owned(_: &Path, meta: &fs::Metadata) -> Result<[u64; 2]> {
    use std::os::unix::fs::MetadataExt;
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: the POSIX effective uid query takes no pointers or parameters.
    ensure!(
        meta.uid() == unsafe { geteuid() },
        "目录或文件不属于当前用户"
    );
    ensure!(
        meta.is_dir() || meta.nlink() == 1,
        "存在硬链接，请先核对其他引用"
    );
    Ok([meta.dev(), meta.ino()])
}

#[cfg(not(any(unix, windows)))]
fn owned(_: &Path, _: &fs::Metadata) -> Result<[u64; 2]> {
    anyhow::bail!("此平台暂时无法验证个人目录归属，请保留独立副本")
}

// Fingerprints cover portable contents. This second stamp also binds local
// permissions, file identities and empty directories to the user's preview.
pub(super) fn stamp(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    for (i, entry) in WalkDir::new(path)
        .follow_root_links(false)
        .sort_by_file_name()
        .into_iter()
        .enumerate()
    {
        let entry = entry?;
        let p = entry.path();
        let m = p.symlink_metadata()?;
        ensure!(
            i < 15000 && (m.is_file() || m.is_dir()) && !linked_meta(&m),
            "包内文件过多或存在链接、特殊文件"
        );
        for number in owned(p, &m)? {
            h.update(number.to_le_bytes());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            h.update(m.file_attributes().to_le_bytes());
            h.update(m.creation_time().to_le_bytes());
            h.update(m.last_write_time().to_le_bytes());
        }
        let relative = p.strip_prefix(path)?.to_str().context("文件名无法核验")?;
        h.update(relative.as_bytes());
        h.update([0, m.is_file() as u8]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            h.update(m.mode().to_le_bytes());
            h.update(m.gid().to_le_bytes());
            h.update(m.mtime().to_le_bytes());
            h.update(m.mtime_nsec().to_le_bytes());
        }
    }
    Ok(format!("{:x}", h.finalize()))
}

pub(super) fn private_root(store: &Store, kind: &str) -> Result<PathBuf> {
    let root = store.data.join(kind);
    ensure!(
        store.data.canonicalize()? == store.data && !linked_if_present(&root)?,
        "副本保存位置不可信"
    );
    if !root.try_exists()? {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&root)?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&root)?;
    }
    ensure!(
        root.is_dir() && root.canonicalize()? == root,
        "副本保存位置已变化"
    );
    owned(&root, &root.symlink_metadata()?)?;
    Ok(root)
}

fn check_unmanaged(store: &Store, path: &Path) -> Result<()> {
    let db = store.db()?;
    let pending = meta(&db, &installation::journal(path), Value::Null)?;
    ensure!(
        pending.is_null(),
        "该位置尚有未完成的安装，请先到「变更与回退」核对"
    );
    let prior: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM ops
        WHERE json_extract(data,'$.path')=? AND json_extract(data,'$.undone') IS NOT 1
        AND json_extract(data,'$.historical') IS NOT 1
        AND json_extract(data,'$.action') IN ('安装快照','接管快照','升级快照'))",
        [path.to_str().context("路径无法核验")?],
        |r| r.get(0),
    )?;
    ensure!(!prior, "该位置已有关联回执，请先核对版本及外部修改");
    Ok(())
}

pub fn preview_adoption(store: &Store, actual: &Value, agent: &str) -> Result<Value> {
    installation::allowed(store, agent)?;
    let id = text(&actual["id"]);
    let s = indexed(store, id)?;
    matches_index(&s, actual)?;
    let slug = text(&s["slug"]);
    let path = location(store, agent, slug)?;
    let parent = path.parent().context("未找到安装目录")?;
    let loc = &s["locations"][0];
    ensure!(
        s["locations"].as_array().is_some_and(|v| v.len() == 1)
            && loc["scope"] == "个人"
            && loc["agent"] == agent
            && loc["link"] == false
            && loc["blocked"] == false
            && loc["broken"] == false
            && path == Path::new(text(&loc["path"]))
            && loc["target"] == loc["path"]
            && key(&path.to_string_lossy()) == id
            && !store.data.starts_with(&path)
            && path.canonicalize()? == path,
        "仅可接管该端标准个人目录中的独立副本"
    );
    owned(parent, &parent.symlink_metadata()?)?;
    check_unmanaged(store, &path)?;
    ensure_independent(store, &path)?;
    let dir_identity = identity(&path)?;
    verify_dir(&path, &dir_identity, text(&s["version"]))?;
    let (asset, instance): (String, String) = store.db()?.query_row(
        "SELECT asset,instance FROM skill_identity WHERE legacy=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    ensure!(
        actual.get("assetId").is_none_or(|v| v == &asset)
            && actual.get("instanceId").is_none_or(|v| v == &instance),
        "技能身份已变化，请先刷新"
    );
    Ok(
        json!({"id":id,"assetId":asset,"instanceId":instance,"slug":slug,"agent":agent,"path":path,
        "version":s["version"],"identity":dir_identity,"parentIdentity":identity(parent)?,"tree":stamp(&path)?,
        "backupRoot":store.data.join(".adoptions")}),
    )
}

fn backup_copy(src: &Path, dst: &Path, version: &str) -> Result<()> {
    copy_verified(src, dst, version)?;
    for entry in WalkDir::new(src).contents_first(true) {
        let entry = entry?;
        if entry.file_type().is_dir() {
            let target = dst.join(entry.path().strip_prefix(src)?);
            fs::create_dir_all(&target)?;
            fs::set_permissions(target, entry.metadata()?.permissions())?;
        }
    }
    Ok(())
}

pub fn adopt(store: &Store, preview: &Value) -> Result<Value> {
    let _guard = writer(store)?;
    let current = indexed(store, text(&preview["id"]))?;
    let agent = text(&preview["agent"]);
    ensure!(
        preview_adoption(store, &current, agent)? == *preview,
        "接管预览已变化，请重新核对"
    );
    let path = Path::new(text(&preview["path"]));
    let root = private_root(store, ".adoptions")?;
    let staging = tempfile::tempdir_in(&root)?;
    let package = staging.path().join("original");
    backup_copy(path, &package, text(&preview["version"]))?;
    let id = unique();
    let dest = root.join(&id);
    let mut op = preview.clone();
    op["op"] = json!(id);
    op["action"] = json!("接管快照");
    op["backup"] = json!(dest);
    op["backupIdentity"] = json!(identity(&package)?);
    op["backupTree"] = json!(stamp(&package)?);
    op["undone"] = json!(false);
    op["time"] = json!(now());
    ensure!(
        preview_adoption(store, &current, agent)? == *preview,
        "备份期间原版已变化，请重新核对"
    );
    let mut db = store.db()?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO ops(id,data) VALUES (?,?)",
        params![id, op.to_string()],
    )?;
    move_new(&package, &dest)?;
    validate_backup(store, &op, path)?;
    tx.commit()?;
    Ok(op)
}

pub(super) fn validate_backup(store: &Store, op: &Value, live: &Path) -> Result<()> {
    let id = text(&op["op"]);
    let backup = store.data.join(".adoptions").join(id);
    ensure!(
        id.len() == 20
            && id.bytes().all(|b| b.is_ascii_hexdigit())
            && backup == Path::new(text(&op["backup"]))
            && backup.canonicalize()? == backup
            && stamp(live)? == op["tree"]
            && stamp(&backup)? == op["backupTree"],
        "接管后的原版或备份已有变化，已停止切换"
    );
    verify_dir(&backup, text(&op["backupIdentity"]), text(&op["version"]))
}
