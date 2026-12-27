//! Reversible removal of a single installation, draft or terminal symlink.
//! A locator from the index is a hint. Validate it and the current filesystem
//! again before writing, and never use a snapshot-supplied path for deletion.
use crate::{
    catalog::{self, linked_meta, name, text},
    store::{Progress, Store, now},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::atomic::Ordering,
};
use walkdir::WalkDir;

pub mod impact;
pub mod recheck;
mod references;
pub use references::ReferenceReport;
pub(crate) use references::remember_references;

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub id: String,
    pub slug: String,
    pub agent: String,
    pub path: PathBuf,
    pub action: &'static str,
    pub problem: String,
    pub broken: bool,
    pub alternative: Option<String>,
    pub confirmed_redundant: bool,
    pub references: ReferenceReport,
    // The grant is scoped to this preview and the exact, displayed aliases.
    approved: Vec<PathBuf>,
    stamp: V,
    location: V,
    parent_identity: String,
    peers: Vec<PathBuf>,
}

impl Target {
    pub fn other_copies(&self) -> usize {
        self.peers.len().saturating_sub(1)
    }
    pub fn needs_check(&self) -> bool {
        self.stamp["version"].is_string() && !self.references.pending.is_empty()
    }

    /// Check only this preview's unresolved alias paths. Never update source
    /// preferences, and repeat the same check immediately before a move.
    pub fn check_once(&mut self, db: &Store, source: &Path) {
        if !self.needs_check() || !self.references.pending.iter().any(|p| p == source) {
            return;
        }
        let check = (|| -> Result<()> {
            let index = references::Index::read(db, &[])?;
            ensure!(
                crate::access::enabled(&index.config, &format!("skills|{}", self.agent)),
                "来源已停用，保留原位置"
            );
            if !self.approved.iter().any(|p| p == source) {
                self.approved.push(source.to_owned());
            }
            self.references = index.report(db, &self.path, &self.approved);
            ensure!(
                !self.references.pending.iter().any(|p| p == source),
                "此处权限或指向不明，请检查来源并重扫。实体已保留"
            );
            self.references.verify()?;
            verify_target(db, self)?;
            Ok(())
        })();
        self.problem = check.err().map(|e| e.to_string()).unwrap_or_default();
    }

    pub fn allowed(&self) -> bool {
        self.problem.is_empty()
    }
    pub fn is_link(&self) -> bool {
        self.stamp["raw"].is_string()
    }
    pub fn link_destination(&self) -> Option<&str> {
        self.stamp["raw"].as_str()
    }
    pub fn version(&self) -> Option<&str> {
        self.stamp["version"].as_str()
    }
}
#[derive(Default)]
pub struct Batch {
    pub done: usize,
    pub skipped: Vec<String>,
    /// Only successfully moved and verified items, in operation order.
    pub receipts: Vec<V>,
    pub cancelled: bool,
}

// A batch can be cancelled until its first write. Thereafter finish the
// batch and return every receipt, including when a late stop is requested.
pub(crate) fn begin_commit(p: &Progress) -> bool {
    if p.committing.load(Ordering::Acquire) {
        return true;
    }
    if !p.running() {
        return false;
    }
    p.committing.store(true, Ordering::Release);
    if p.stop.load(Ordering::Acquire) {
        p.committing.store(false, Ordering::Release);
        return false;
    }
    true
}

fn locs(s: &V) -> &[V] {
    s["locations"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn dir(p: &Path) -> Result<()> {
    let meta = p.symlink_metadata()?;
    ensure!(
        meta.is_dir() && !linked_meta(&meta) && p.canonicalize()? == p,
        "父目录已更改或指向其他位置"
    );
    Ok(())
}

fn ensure_dir(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    dir(path)
}

fn token(part: &str) -> bool {
    !part.starts_with('.')
        && !part.is_empty()
        && !part.contains(['/', '\\', ':', '\0'])
        && !part.chars().any(|c| c.is_control())
        && Path::new(part)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// Only one immediate personal installation or one workbench draft can move.
/// A linked ancestor is not an installation link even when catalog.link is true.
fn allowed_parent(db: &Store, path: &Path, agent: &str) -> Result<()> {
    let parent = path.parent().context("位置无父目录")?;
    ensure!(
        path.is_absolute() && token(name(path)) && path == parent.join(name(path)),
        "安装位置无效"
    );
    let base = if agent == "草稿" {
        let base = db.data.join("drafts");
        ensure!(
            parent.parent() == Some(&base) && token(name(parent)),
            "草稿位置不匹配"
        );
        dir(&base)?;
        db.data.as_path()
    } else {
        ensure!(
            catalog::ROOTS
                .iter()
                .any(|(a, r)| *a == agent && db.home.join(r) == parent),
            "仅可移除 Agent 个人目录的直接入口"
        );
        db.home.as_path()
    };
    for ancestor in parent.ancestors() {
        dir(ancestor)?;
        if ancestor == base {
            return Ok(());
        }
    }
    bail!("超出个人目录范围")
}

fn identity(meta: &fs::Metadata) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(format!("{:?}", meta.created()?))
    }
}

// The portable fingerprint deliberately ignores local caches and VCS files.
// Removal must also notice edits to that material; never move a checkout.
fn tree_stamp(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    for (i, entry) in WalkDir::new(path)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .enumerate()
    {
        let child = entry?;
        let p = child.path();
        let meta = p.symlink_metadata()?;
        ensure!(i < 15000, "目录过大，请手动核对");
        ensure!(
            !linked_meta(&meta) && (meta.is_dir() || meta.is_file()),
            "含内部链接或特殊文件"
        );
        ensure!(
            !matches!(name(p), ".git" | ".svn" | ".hg"),
            "源码检出目录受保护"
        );
        ensure!(
            p == path.join("SKILL.md") || name(p) != "SKILL.md",
            "含嵌套技能，请先拆分"
        );
        hash.update(
            p.strip_prefix(path)?
                .to_str()
                .context("无法核对文件名")?
                .as_bytes(),
        );
        hash.update(identity(&meta)?.as_bytes());
        hash.update(meta.len().to_le_bytes());
        hash.update(
            meta.modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .to_le_bytes(),
        );
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn stamp(path: &Path) -> Result<V> {
    let meta = path.symlink_metadata()?;
    let identity = identity(&meta)?;
    if meta.is_symlink() {
        let dest = path.read_link()?;
        let raw = dest.to_str().context("无法记录链接目标")?;
        return Ok(json!({"identity":identity,"raw":raw}));
    }
    ensure!(
        meta.is_dir() && !linked_meta(&meta),
        "非普通目录或未知目录联接"
    );
    let tree = tree_stamp(path)?;
    let version = catalog::fingerprint(path);
    ensure!(!version.is_empty(), "无法核对完整包指纹");
    Ok(json!({"identity":identity,"tree":tree,"version":version}))
}

fn eligible(db: &Store, version: &V, l: &V, path: &Path) -> Result<V> {
    ensure!(
        matches!(text(&l["scope"]), "个人" | "草稿"),
        "{}来源受保护",
        text(&l["scope"])
    );
    ensure!(l["blocked"] != true, "未授权来源");
    let agent = text(&l["agent"]);
    ensure!((agent == "草稿") == (l["scope"] == "草稿"), "来源已改变");
    allowed_parent(db, path, agent)?;
    if l["broken"] != true {
        let target = Path::new(text(&l["target"]));
        ensure!(
            path.canonicalize()? == target
                && l["targetIdentity"] == crate::manage::package_identity(target)?,
            "位置已替换或内容已改变"
        );
    }
    let state = stamp(path)?;
    if state["raw"].is_string() {
        ensure!(agent != "草稿" && l["link"] == true, "链接类型已更改");
        let target = match path.canonicalize() {
            Ok(target) => {
                ensure!(l["broken"] != true, "链接已修复，请重新扫描");
                target
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && l["broken"] == true => {
                path.read_link()?
            }
            Err(_) => bail!("链接状态已改变或权限不足"),
        };
        ensure!(target == Path::new(text(&l["target"])), "链接指向已改变");
    } else {
        ensure!(
            l["link"] != true && l["broken"] != true && path == Path::new(text(&l["target"])),
            "位置或链接类型已改变"
        );
        ensure!(&state["version"] == version, "文件内容已改变，请重新扫描");
    }
    Ok(state)
}

fn parent_identity(path: &Path) -> Result<String> {
    crate::manage::package_identity(path.parent().context("位置无父目录")?)
}

// The recorded path alone cannot identify a directory recreated in place.
// Revalidate both the leaf (including a repaired link) and its destination.
fn verify_target(db: &Store, t: &Target) -> Result<()> {
    ensure!(
        db.setup_state()? != "restored" && crate::manage::scoped(db, &db.config()?, &t.location),
        "来源已停用，保留原位置"
    );
    let expected_id = if t.broken {
        text(&t.location["path"])
    } else {
        text(&t.location["target"])
    };
    ensure!(
        t.id == catalog::key(expected_id)
            && t.path == Path::new(text(&t.location["path"]))
            && t.agent == text(&t.location["agent"])
            && t.broken == (t.location["broken"] == true),
        "位置或链接类型已改变"
    );
    allowed_parent(db, &t.path, &t.agent)?;
    ensure!(
        parent_identity(&t.path)? == t.parent_identity,
        "父目录已更改或指向其他位置"
    );
    ensure!(
        eligible(db, &t.stamp["version"], &t.location, &t.path)? == t.stamp,
        "位置已替换或内容已改变"
    );
    Ok(())
}

fn peer_paths(skills: &[V], slug: &str, version: &V) -> Vec<PathBuf> {
    skills
        .iter()
        .filter(|s| s["slug"] == slug && &s["version"] == version)
        .filter_map(|s| locs(s).first())
        .filter(|l| l["blocked"] != true && l["broken"] != true)
        .map(|l| PathBuf::from(text(&l["target"])))
        .collect()
}

/// Preview does no writes. Blocked rows remain visible with a reason.
pub fn preview(db: &Store, skills: &[V], ids: &[String]) -> Vec<Target> {
    let ids = ids.iter().map(String::as_str).collect::<HashSet<_>>();
    let mut rows = vec![];
    let index = (|| -> Result<references::Index> {
        ensure!(db.setup_state()? != "restored", "来源已停用，保留原位置");
        references::Index::read(db, skills)
    })();
    for skill in skills.iter().filter(|s| ids.contains(text(&s["id"]))) {
        let slug = text(&skill["slug"]);
        for l in locs(skill) {
            let path = PathBuf::from(text(&l["path"]));
            let agent = text(&l["agent"]);
            let mut stamp = V::Null;
            let mut parent = String::new();
            let mut references = ReferenceReport::default();
            let check = (|| -> Result<()> {
                let index = index.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
                ensure!(
                    references::selected(db, &index.config, l, &path)
                        && crate::manage::scoped(db, &index.config, l),
                    "来源已停用，保留原位置"
                );
                stamp = eligible(db, &skill["version"], l, &path)?;
                parent = parent_identity(&path)?;
                if !stamp["raw"].is_string() {
                    references = index.report(db, &path, &[]);
                    references.verify()?;
                    ensure!(locs(skill).len() == 1, "多条入口指向此目录，请先核对引用");
                }
                Ok(())
            })();
            let problem = check.err().map(|e| e.to_string()).unwrap_or_default();
            let action = if l["link"] == true {
                "解除链接"
            } else if agent == "草稿" {
                "删除草稿"
            } else {
                "卸载副本"
            };
            let peers = if stamp["version"].is_string() {
                peer_paths(skills, slug, &stamp["version"])
            } else {
                vec![]
            };
            let broken = l["broken"] == true;
            let alternative = if broken {
                skills
                    .iter()
                    .filter(|s| s["slug"] == slug && !text(&s["version"]).is_empty())
                    .flat_map(locs)
                    .filter(|l| l["broken"] != true && l["blocked"] != true)
                    .min_by_key(|l| l["scope"] != "共享")
                    .map(|l| text(&l["path"]).to_owned())
            } else {
                None
            };
            rows.push(Target {
                id: text(&skill["id"]).to_owned(),
                slug: slug.to_owned(),
                agent: agent.to_owned(),
                path,
                action,
                problem,
                broken,
                alternative,
                confirmed_redundant: false,
                references,
                approved: vec![],
                stamp,
                location: l.clone(),
                parent_identity: parent,
                peers,
            })
        }
    }
    rows
}

pub fn removes_group(item: &Target, selected: &HashSet<PathBuf>) -> bool {
    item.peers.len() > 1 && item.peers.iter().all(|p| selected.contains(p))
}

struct Inventory {
    skills: Vec<V>,
    index: references::Index,
}

fn references(db: &Store) -> Result<Inventory> {
    references_with_progress(db, &Progress::default())
}

fn references_with_progress(db: &Store, p: &Progress) -> Result<Inventory> {
    let conf = db.config()?;
    let (skills, errors) = catalog::scan(&db.home, &db.data, &conf);
    ensure!(begin_commit(p), "操作已取消");
    // A reference discovered during a failed removal also needs to survive
    // narrowing the scope before the next regular inventory.
    let mut conn = db.db()?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure!(
        crate::store::meta(&tx, "config", conf.clone())? == conf,
        "读取范围已改变，请重新核对"
    );
    remember_references(&tx, &skills)?;
    tx.commit()?;
    ensure!(errors.is_empty(), "目录读取不完整，请重扫后再试");
    let index = references::Index::read(db, &skills)?;
    ensure!(index.config == conf, "读取范围已改变，请重新核对");
    Ok(Inventory { skills, index })
}

fn independent<'a>(
    db: &Store,
    inventory: &'a Inventory,
    path: &Path,
    approved: &[PathBuf],
) -> Result<&'a V> {
    let target = path.to_str().context("无效路径")?;
    let item = inventory
        .skills
        .iter()
        .find(|s| locs(s).iter().any(|l| l["path"] == target))
        .context("目录未登记或已改变")?;
    inventory.index.report(db, path, approved).verify()?;
    ensure!(
        locs(item).len() == 1 && locs(item)[0]["target"] == target && locs(item)[0]["link"] != true,
        "发现其他引用或目录已被替换"
    );
    Ok(item)
}

pub fn ensure_independent(store: &Store, path: &Path) -> Result<()> {
    let current = references(store)?;
    independent(store, &current, path, &[])?;
    Ok(())
}

fn connect(db: &Store) -> Result<Connection> {
    let conn = db.db()?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS recovery_receipts (id TEXT PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS cleanup_kept (id TEXT PRIMARY KEY)",
    )?;
    Ok(conn)
}

pub fn keep(db: &Store, keys: &[String]) -> Result<()> {
    let mut conn = connect(db)?;
    let tx = conn.transaction()?;
    if keys.is_empty() {
        tx.execute("DELETE FROM cleanup_kept", [])?;
    } else {
        for key in keys {
            tx.execute("INSERT OR IGNORE INTO cleanup_kept VALUES (?)", [key])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Re-open one suggestion without disturbing unrelated keep decisions.
pub fn unkeep(db: &Store, key: &str) -> Result<()> {
    connect(db)?.execute("DELETE FROM cleanup_kept WHERE id = ?", [key])?;
    Ok(())
}

#[test]
fn reopening_one_suggestion_preserves_unrelated_decisions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Store::new(dir.path().into(), dir.path().join("app"))?;
    keep(&db, &["a".into(), "b".into()])?;
    unkeep(&db, "a")?;
    assert_eq!(kept(&db)?, HashSet::from(["b".into()]));
    Ok(())
}

pub fn kept(db: &Store) -> Result<HashSet<String>> {
    // The home screen must not initialize recovery tables in new workspaces.
    let conn = db.db()?;
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='cleanup_kept')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(HashSet::new());
    }
    let mut stmt = conn.prepare("SELECT id FROM cleanup_kept")?;
    Ok(stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

// std::fs::rename may replace an existing entry, including a symlink, between
// checking and moving. Use the OS no-replace operation and fail closed on EXDEV.
#[cfg(unix)]
pub(crate) fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let old = CString::new(from.as_os_str().as_bytes())?;
    let dest = CString::new(to.as_os_str().as_bytes())?;
    #[cfg(target_os = "macos")]
    let code = {
        unsafe extern "C" {
            fn renamex_np(
                from: *const std::ffi::c_char,
                to: *const std::ffi::c_char,
                flags: u32,
            ) -> i32;
        }
        // SAFETY: both C strings stay alive for the call. RENAME_EXCL = 4.
        unsafe { renamex_np(old.as_ptr(), dest.as_ptr(), 4) }
    };
    #[cfg(target_os = "linux")]
    let code = {
        unsafe extern "C" {
            fn renameat2(
                a: i32,
                from: *const std::ffi::c_char,
                b: i32,
                to: *const std::ffi::c_char,
                flags: u32,
            ) -> i32;
        }
        // SAFETY: valid paths, AT_FDCWD = -100, RENAME_NOREPLACE = 1.
        unsafe { renameat2(-100, old.as_ptr(), -100, dest.as_ptr(), 1) }
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let code = {
        let _ = (old, dest);
        -1
    };
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub(crate) fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both paths remain NUL terminated for the call. MoveFileW cannot replace.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn uid() -> String {
    catalog::key(&format!(
        "{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    ))
}
fn storage(db: &Store, item: &V) -> Result<PathBuf> {
    let id = text(&item["op"]);
    ensure!(
        id.len() == 20 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "无效的恢复编号"
    );
    let path = Path::new(text(&item["path"]));
    ensure!(token(name(path)), "无效的安装名称");
    let parent = db.data.join("recovery");
    dir(&db.data)?;
    dir(&parent)?;
    dir(&parent.join(id))?;
    Ok(parent.join(id).join(name(path)))
}

fn transfer(db: &Store, conn: &Connection, t: &Target, install: Option<&str>) -> Result<V> {
    let id = uid();
    let root = db.data.join("recovery");
    dir(&db.data)?;
    ensure_dir(&root)?;
    fs::create_dir(root.join(&id))?;
    let mut rec = json!({"op":id,"slug":t.slug,"path":t.path,"agent":t.agent,"stamp":t.stamp,
        "parentIdentity":t.parent_identity,"targetIdentity":t.location["targetIdentity"],"target":t.location["target"],
        "action":t.action,"time":now(),"item":t.id,"state":"saved","installOp":install,"broken":t.broken,
        "redundant":install.is_none() && t.confirmed_redundant && t.other_copies()>0 && !t.is_link()});
    if install.is_none() {
        rec["check"] = json!({"state":"pending"});
    }
    let dest = storage(db, &rec)?;
    // Journal first. On interruption only receipts with an actual payload
    // appear in the recovery bin. The destination was reserved exclusively.
    if let Err(error) = conn.execute(
        "INSERT INTO recovery_receipts VALUES (?,?)",
        params![id, rec.to_string()],
    ) {
        let _ = fs::remove_dir(root.join(&id));
        return Err(error.into());
    }
    let moved = (|| -> Result<()> {
        verify_target(db, t)?;
        move_new(&t.path, &dest).context("移入失败，需位于同一磁盘且有写权限")?;
        Ok(())
    })();
    if let Err(e) = moved {
        let _ = conn.execute("DELETE FROM recovery_receipts WHERE id=?", [&id]);
        let _ = fs::remove_dir(root.join(&id));
        return Err(e);
    }
    ensure!(
        stamp(&dest)? == t.stamp,
        "移动后核验有差异，已保留恢复区副本，请手动核对"
    );
    Ok(rec)
}

pub fn remove(db: &Store, targets: &[Target]) -> Result<Batch> {
    remove_with_progress(db, targets, &Progress::default())
}

pub fn remove_with_progress(db: &Store, targets: &[Target], p: &Progress) -> Result<Batch> {
    let mut result = Batch::default();
    p.total.store(targets.len(), Ordering::Release);
    if !p.running() {
        result.cancelled = true;
        return Ok(result);
    }
    let selected = targets
        .iter()
        .filter(|t| t.allowed())
        .map(|t| t.path.clone())
        .collect::<HashSet<_>>();
    let current = targets
        .iter()
        .any(|t| t.allowed() && !t.is_link())
        .then(|| references_with_progress(db, p));
    if !begin_commit(p) {
        result.cancelled = true;
        return Ok(result);
    }
    let conn = connect(db)?;
    for t in targets {
        let action = (|| -> Result<V> {
            ensure!(t.allowed(), "{}", t.problem);
            ensure!(!removes_group(t, &selected), "同组全选，请至少保留一份");
            if !t.is_link() {
                let inventory = current
                    .as_ref()
                    .context("缺少安装记录")?
                    .as_ref()
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let skill = independent(db, inventory, &t.path, &t.approved)?;
                ensure!(
                    skill["id"] == t.id && skill["version"] == t.stamp["version"],
                    "位置或内容已变化"
                );
                let peers = peer_paths(&inventory.skills, &t.slug, &t.stamp["version"]);
                ensure!(
                    t.peers.len() == peers.len() && t.peers.iter().all(|p| peers.contains(p)),
                    "同组来源有变化，请重新预览"
                );
                ensure!(
                    peers.len() < 2
                        || peers.iter().any(|p| !selected.contains(p)
                            && catalog::fingerprint(p) == t.stamp["version"]),
                    "未找到可保留的副本"
                );
            }
            transfer(db, &conn, t, None)
        })();
        match action {
            Ok(receipt) => result.receipts.push(receipt),
            Err(e) => result
                .skipped
                .push(format!("{} / {} · {e}", t.agent, t.slug)),
        }
        p.done.fetch_add(1, Ordering::Release);
    }
    result.done = result.receipts.len();
    Ok(result)
}

pub fn undo_install(db: &Store, op: &V) -> Result<()> {
    ensure!(
        op["undone"] == false && op["action"] == "安装快照",
        "没有有效的安装回执"
    );
    let conn = connect(db)?;
    let old: String =
        conn.query_row("SELECT data FROM ops WHERE id=?", [text(&op["op"])], |r| {
            r.get(0)
        })?;
    ensure!(serde_json::from_str::<V>(&old)? == *op, "安装回执已改变");
    crate::repository::migration::verify_live(db, &conn, op)?;
    let inventory = references(db)?;
    let path = Path::new(text(&op["path"]));
    let skill = independent(db, &inventory, path, &[])?;
    let t = preview(db, &inventory.skills, &[text(&skill["id"]).to_owned()])
        .pop()
        .context("未找到安装位置")?;
    ensure!(
        t.allowed()
            && !t.is_link()
            && t.stamp["identity"] == op["identity"]
            && t.stamp["version"] == op["version"]
            && t.agent == op["agent"]
            && name(path) == text(&op["slug"]),
        "位置或内容已变化，保留现有文件"
    );
    transfer(db, &conn, &t, Some(text(&op["op"])))?;
    let mut done = op.clone();
    done["undone"] = json!(true);
    done["time"] = json!(now());
    db.save_op(&done)
}

/// Older releases stored installation rollbacks by the original operation ID.
fn import_legacy(db: &Store, conn: &Connection) -> Result<()> {
    let mut sql =
        conn.prepare("SELECT data FROM ops WHERE id NOT IN (SELECT id FROM recovery_receipts)")?;
    let ops = sql
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for raw in ops {
        let Ok(mut op) = serde_json::from_str::<V>(&raw) else {
            continue;
        };
        if op["undone"] != true || op["action"] != "安装快照" || op["identity"].is_null() {
            continue;
        }
        let Ok(path) = storage(db, &op) else { continue };
        let Ok(saved) = stamp(&path) else { continue };
        if saved["identity"] != op["identity"]
            || saved["version"] != op["version"]
            || !saved["version"].is_string()
        {
            continue;
        }
        op["stamp"] = saved;
        op["installOp"] = op["op"].clone();
        op["state"] = json!("saved");
        op["action"] = json!("回退副本");
        conn.execute(
            "INSERT OR IGNORE INTO recovery_receipts VALUES (?,?)",
            params![text(&op["op"]), op.to_string()],
        )?;
    }
    Ok(())
}

pub fn entries(db: &Store) -> Result<Vec<V>> {
    let conn = connect(db)?;
    import_legacy(db, &conn)?;
    let mut query=conn.prepare("SELECT data FROM recovery_receipts WHERE json_extract(data,'$.state')='saved' ORDER BY rowid DESC")?;
    let mut out = vec![];
    for result in query.query_map([], |r| r.get::<_, String>(0))? {
        let item: V = serde_json::from_str(&result?)?;
        if let Ok(path) = storage(db, &item)
            && path.symlink_metadata().is_ok()
        {
            out.push(item)
        }
    }
    Ok(out)
}

fn verify_record(conn: &Connection, item: &V) -> Result<()> {
    ensure!(
        item["historical"] != true,
        "迁入的恢复记录只供查阅，请在原工作台核对"
    );
    let raw: String = conn.query_row(
        "SELECT data FROM recovery_receipts WHERE id=?",
        [text(&item["op"])],
        |r| r.get(0),
    )?;
    ensure!(
        item["state"] == "saved" && serde_json::from_str::<V>(&raw)? == *item,
        "记录已更新，请刷新后重试"
    );
    Ok(())
}

fn check_saved(db: &Store, conn: &Connection, item: &V) -> Result<PathBuf> {
    verify_record(conn, item)?;
    let path = storage(db, item)?;
    ensure!(
        stamp(&path)? == item["stamp"],
        "恢复区内容发生改变，保留现场"
    );
    Ok(path)
}

fn close_record(tx: rusqlite::Transaction<'_>, item: &V, state: &str, saved: &Path) -> Result<()> {
    let mut rec = item.clone();
    rec["state"] = json!(state);
    rec["finished"] = json!(now());
    // Undoing an install deactivates its original receipt. Only an exact
    // in-place restore of that same snapshot may enable future upgrades.
    if state == "restored"
        && let Some(id) = item["installOp"].as_str()
    {
        tx.execute(
            "UPDATE ops SET data=json_set(data,'$.undone',json('false'),'$.time',?1)
             WHERE id=?2 AND json_extract(data,'$.op')=?2
               AND json_extract(data,'$.action')='安装快照'
               AND json_extract(data,'$.undone')=1
               AND json_extract(data,'$.agent')=?3
               AND json_extract(data,'$.path')=?4
               AND json_extract(data,'$.identity')=?5
               AND json_extract(data,'$.version')=?6
               AND json_extract(data,'$.slug')=?7",
            params![
                now(),
                id,
                text(&item["agent"]),
                text(&item["path"]),
                text(&item["stamp"]["identity"]),
                text(&item["stamp"]["version"]),
                name(saved)
            ],
        )?;
    }
    tx.execute(
        "UPDATE recovery_receipts SET data=? WHERE id=?",
        params![rec.to_string(), text(&item["op"])],
    )?;
    tx.commit()?;
    if let Some(parent) = saved.parent() {
        let _ = fs::remove_dir(parent);
    }
    Ok(())
}

pub fn restore(db: &Store, item: &V, as_draft: bool) -> Result<()> {
    restore_with_progress(db, item, as_draft, &Progress::default())
}

// A verification may finish while the worker is paused. Do not hold a write
// lock during that wait. Hold it from the final receipt check through close.
fn start_change<'a>(
    db: &Store,
    conn: &'a mut Connection,
    item: &V,
    p: &Progress,
) -> Result<(rusqlite::Transaction<'a>, PathBuf)> {
    p.total.fetch_max(1, Ordering::Release);
    ensure!(
        p.committing.load(Ordering::Acquire) || p.running(),
        "操作已取消"
    );
    let saved = check_saved(db, conn, item)?;
    ensure!(begin_commit(p), "操作已取消");
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    verify_record(&tx, item)?;
    ensure!(
        storage(db, item)? == saved && stamp(&saved)? == item["stamp"],
        "恢复区内容发生改变，保留现场"
    );
    Ok((tx, saved))
}

pub fn restore_with_progress(db: &Store, item: &V, as_draft: bool, p: &Progress) -> Result<()> {
    let mut conn = db.db()?;
    let (tx, saved) = start_change(db, &mut conn, item, p)?;
    let config = crate::store::read_config(&tx)?;
    ensure!(
        crate::store::meta(&tx, "setup", V::Null)? != "restored"
            && if as_draft {
                crate::access::enabled(&config, "skills|草稿")
            } else {
                crate::manage::scoped(db, &config, item)
            },
        "来源已停用，保留原位置"
    );
    let original = PathBuf::from(text(&item["path"]));
    let dest = if as_draft {
        ensure!(item["stamp"]["raw"].is_null(), "链接不能作为草稿恢复");
        let parent = db.data.join("drafts");
        ensure_dir(&parent)?;
        let tmp = parent.join(uid());
        fs::create_dir(&tmp)?;
        tmp.join(name(&saved))
    } else {
        allowed_parent(db, &original, text(&item["agent"]))?;
        if let Some(identity) = item.get("parentIdentity") {
            // import_legacy reuses the installation ID. These receipts record
            // the installer's identity (creation time on Windows), whereas
            // transfer allocates a new ID and records the volume and file ID.
            let current = if item["action"] == "回退副本" && item["installOp"] == item["op"] {
                crate::manage::identity(original.parent().context("位置无父目录")?)?
            } else {
                parent_identity(&original)?
            };
            ensure!(identity == &current, "父目录已更改或指向其他位置");
        }
        if let Some(raw) = item["stamp"]["raw"].as_str() {
            // Resolve relative links from their eventual installation, never
            // from the recovery folder. A broken link must not silently grant
            // access to a new target that appeared after it was removed.
            let target = original.parent().context("链接位置无效")?.join(raw);
            let expected = match target.canonicalize() {
                Ok(p) => {
                    ensure!(
                        item["broken"] != true
                            && item["item"] == catalog::key(&p.to_string_lossy()),
                        "链接目标已改变，已保留恢复区副本"
                    );
                    if let Some(identity) = item.get("targetIdentity") {
                        ensure!(
                            identity == &crate::manage::package_identity(&p)?,
                            "链接目标已改变，已保留恢复区副本"
                        );
                    }
                    catalog::key(&p.to_string_lossy())
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    catalog::key(&original.to_string_lossy())
                }
                Err(e) => return Err(e.into()),
            };
            ensure!(item["item"] == expected, "链接目标已改变，已保留恢复区副本");
        }
        original
    };
    move_new(&saved, &dest).context("无法还原，原位置可能被占用或不可写，未覆盖")?;
    ensure!(stamp(&dest)? == item["stamp"], "已移回，内容需要重新检查");
    close_record(
        tx,
        item,
        if as_draft { "draft" } else { "restored" },
        &saved,
    )?;
    p.done.fetch_add(1, Ordering::Release);
    Ok(())
}

pub fn purge(db: &Store, item: &V) -> Result<()> {
    purge_with_progress(db, item, &Progress::default())
}

pub fn purge_with_progress(db: &Store, item: &V, p: &Progress) -> Result<()> {
    let mut conn = db.db()?;
    let (tx, path) = start_change(db, &mut conn, item, p)?;
    if item["stamp"]["raw"].is_string() {
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTypeExt;
            if path.symlink_metadata()?.file_type().is_symlink_dir() {
                fs::remove_dir(&path)?
            } else {
                fs::remove_file(&path)?
            }
        }
        #[cfg(not(windows))]
        fs::remove_file(&path)?;
    } else {
        fs::remove_dir_all(&path)?;
    }
    close_record(tx, item, "purged", &path)?;
    p.done.fetch_add(1, Ordering::Release);
    Ok(())
}
