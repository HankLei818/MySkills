//! Replace only a previously installed, independent snapshot. Live directories are
//! moved intact, so rollback restores their original identity and permissions.
use super::*;
use crate::{
    recovery::{begin_commit, ensure_independent},
    store::Progress,
};
use anyhow::bail;
use rusqlite::{Connection, OptionalExtension};
use std::{io::Write, sync::atomic::Ordering};

mod impact;
pub use impact::{TrialImpact, trial_impact};

#[derive(Clone)]
pub struct Upgrade {
    pub(crate) prior: Value,
    pub(crate) candidate: Value,
    target_identity: String,
    operation: String,
}

impl Upgrade {
    /// This runs while drawing the preview: inspect the index only, no disk scan.
    pub fn preview(skills: &[Value], ops: &[Value], draft: &Value, agent: &str) -> Option<Self> {
        let loc = &draft["locations"][0];
        if loc["scope"] != "草稿" || loc["link"] == true || text(&draft["version"]).is_empty() {
            return None;
        }
        let (previous, target) = impact::target(skills, draft, agent)?;
        if previous["version"] == draft["version"]
            || text(&previous["version"]).is_empty()
            || previous["locations"].as_array()?.len() != 1
            || target["link"] != false
            || target["broken"] == true
            || target["blocked"] == true
        {
            return None;
        }
        let prior = ops.iter().find(|op| {
            op["undone"] == false
                && op["historical"] != true
                && matches!(
                    op["action"].as_str(),
                    Some("安装快照" | "升级快照" | "接管快照")
                )
                && op["agent"] == agent
                && op["slug"] == draft["slug"]
                && op["path"] == previous["locations"][0]["path"]
                && op["version"] == previous["version"]
        })?;
        Some(Self {
            prior: prior.clone(),
            candidate: draft.clone(),
            target_identity: text(&target["targetIdentity"]).into(),
            operation: unique(),
        })
    }

    /// The path is reserved only after the last preflight and cancellation check.
    pub fn rollback_path(&self, store: &Store) -> PathBuf {
        store
            .data
            .join("upgrades")
            .join(&self.operation)
            .join("original")
    }
}

pub(super) fn verify_dir(path: &Path, id: &str, version: &str) -> Result<()> {
    ensure!(
        !version.is_empty() && identity(path)? == id && fingerprint(path) == version,
        "文件或目录身份已变化，已停止。请重新扫描并核对差异"
    );
    // Package fingerprints deliberately omit local caches and VCS directories.
    // An unattended upgrade must not move these untracked files out of service.
    for item in walkdir::WalkDir::new(path).min_depth(1) {
        let item = item?;
        ensure!(
            item.depth() == 1 || name(item.path()) != "SKILL.md",
            "含嵌套技能，请先核对独立来源"
        );
        ensure!(
            !matches!(
                name(item.path()),
                ".git"
                    | ".svn"
                    | ".hg"
                    | "__pycache__"
                    | ".pytest_cache"
                    | ".mypy_cache"
                    | ".DS_Store"
            ),
            "目录包含额外文件，请先核对本机变更"
        );
    }
    Ok(())
}

fn verify_instance(path: &Path, op: &Value) -> Result<()> {
    // Earlier receipts have only identity. New receipts also carry the
    // volume and file identifier on Windows, independent of creation time.
    ensure!(
        op["targetIdentity"].is_null() || op["targetIdentity"] == package_identity(path)?,
        "文件或目录身份已变化，已停止。请重新扫描并核对差异"
    );
    Ok(())
}

fn verify_snapshot(path: &Path, op: &Value) -> Result<()> {
    verify_instance(path, op)?;
    verify_dir(path, text(&op["identity"]), text(&op["version"]))
}

fn validate_live(store: &Store, op: &Value) -> Result<PathBuf> {
    installation::allowed(store, text(&op["agent"]))?;
    let id = text(&op["op"]);
    ensure!(safe_slug(id) && op["undone"] == false, "安装回执不可用");
    let db = store.db()?;
    let raw: String = db
        .query_row("SELECT data FROM ops WHERE id=?", [id], |r| r.get(0))
        .context("安装回执不存在")?;
    ensure!(
        serde_json::from_str::<Value>(&raw)? == *op,
        "回执已变化，请重新预览"
    );
    let path = location(store, text(&op["agent"]), text(&op["slug"]))?;
    ensure!(
        path == Path::new(text(&op["path"]))
            && path.canonicalize()? == path
            && op.get("parentIdentity").is_none_or(|id| path
                .parent()
                .is_some_and(|p| identity(p).is_ok_and(|value| *id == value))),
        "安装目录或上级位置已变化"
    );
    ensure_independent(store, &path)?;
    verify_snapshot(&path, op)?;
    if op["action"] == "接管快照" {
        adoption::validate_backup(store, op, &path)?;
    }
    Ok(path)
}

fn snapshots(store: &Store, id: &str) -> Result<PathBuf> {
    let root = store.data.join("upgrades");
    ensure!(
        safe_slug(id) && !linked_if_present(&root)?,
        "升级快照位置不可信"
    );
    fs::create_dir_all(&root)?;
    ensure!(root.canonicalize()? == root, "升级快照目录已变化");
    let dir = root.join(id);
    ensure!(!linked_if_present(&dir)?, "快照位置已被替换");
    Ok(dir)
}

fn reserve_move(src: &Path, dst: &Path) -> Result<()> {
    crate::recovery::move_new(src, dst).context("目标已占用或无法在同一磁盘移入快照")
}

pub(super) struct WriterGuard(fs::File);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        // A concurrent fork can keep a duplicate descriptor alive until exec.
        // Release the lock on scope exit even if ours isn't the last handle.
        let _ = self.0.unlock();
    }
}

pub(super) fn writer(store: &Store) -> Result<WriterGuard> {
    let path = store.data.join("upgrade.lock");
    ensure!(!linked_if_present(&path)?, "升级锁不可为软链");
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock()
        .context("另一次安装、升级或恢复仍在进行，请稍后重试")?;
    Ok(WriterGuard(file))
}

fn swap(
    live: &Path,
    incoming: &Path,
    backup: &Path,
    old: &Value,
    new: &Value,
    complete: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let root = live.parent().context("目标无上级目录")?;
    let parent = identity(root)?;
    let check_parent = || -> Result<()> {
        ensure!(
            root.canonicalize()? == root && identity(root)? == parent,
            "目标上级目录已变化"
        );
        Ok(())
    };
    let check_incoming = |p: &Path| verify_snapshot(p, new);
    check_incoming(incoming)?;
    check_parent()?;
    verify_instance(live, old)?;
    ensure!(identity(live)? == text(&old["identity"]), "原目录已替换");
    reserve_move(live, backup)?;
    let mut moved = false;
    let result = (|| {
        // Keep the live location unavailable for only the two renames. Verify both
        // payloads after the switch and restore the original if either changed.
        ensure!(
            identity(backup)? == text(&old["identity"]),
            "旧版目录已变化"
        );
        check_parent()?;
        reserve_move(incoming, live)?;
        moved = true;
        verify_snapshot(backup, old)?;
        check_incoming(live)?;
        complete()
    })();
    if let Err(error) = result {
        let rollback = (|| -> Result<()> {
            check_parent()?;
            if moved {
                check_incoming(live)?;
                reserve_move(live, incoming)?;
            }
            reserve_move(backup, live)
        })();
        if let Err(revert) = rollback {
            bail!(
                "切换中止（{error}），原位置不可安全恢复（{revert}）。原目录保留在 {}",
                backup.display()
            );
        }
        return Err(error).context("切换未完成，已恢复原目录");
    }
    Ok(())
}

pub fn upgrade(store: &Store, plan: &Upgrade) -> Result<Value> {
    upgrade_with_progress(store, plan, &Progress::default())
}

fn candidate_source(store: &Store, plan: &Upgrade) -> Result<PathBuf> {
    let s = &plan.candidate;
    let loc = &s["locations"][0];
    ensure!(
        store.setup_state()? != "restored"
            && crate::access::enabled(&store.config()?, "skills|草稿"),
        "来源已停用，保留原位置"
    );
    let source = source(s)?;
    let drafts = store.data.join("drafts");
    let batch = source.parent().context("草稿位置无效")?;
    ensure!(
        !linked(&drafts)?
            && !linked(batch)?
            && batch.parent() == Some(&drafts)
            && source.file_name() == Some(std::ffi::OsStr::new(text(&s["slug"])))
            && s["slug"] == plan.prior["slug"]
            && loc["scope"] == "草稿"
            && loc["link"] == false
            && loc["path"] == loc["target"],
        "请选择工作台中的同名独立草稿"
    );
    ensure!(
        !text(&loc["targetIdentity"]).is_empty() && !plan.target_identity.is_empty(),
        "缺少目录身份，请重新扫描后再预览"
    );
    verify_instance(&source, loc)?;
    Ok(source)
}

pub fn upgrade_with_progress(store: &Store, plan: &Upgrade, p: &Progress) -> Result<Value> {
    p.total.store(3, Ordering::Release);
    ensure!(p.running(), "操作已取消");
    let _guard = writer(store)?;
    let s = &plan.candidate;
    let old = &plan.prior;
    let source = candidate_source(store, plan)?;
    installation::allowed(store, text(&old["agent"]))?;
    // Nothing in upgrades/ is created until consent can no longer be cancelled.
    let stage = tempfile::tempdir_in(&store.data)?;
    let candidate = stage.path().join("candidate");
    copy_verified(&source, &candidate, text(&s["version"]))?;
    p.done.store(1, Ordering::Release);
    let path = loop {
        ensure!(p.running(), "操作已取消");
        let path = validate_live(store, old)?;
        ensure!(
            package_identity(&path)? == plan.target_identity,
            "文件或目录身份已变化，已停止。请重新扫描并核对差异"
        );
        if !p.paused.load(Ordering::Acquire) {
            break path;
        }
    };
    p.done.store(2, Ordering::Release);
    let id = &plan.operation;
    let op = json!({"op":id,"action":"升级快照","id":s["id"],"slug":s["slug"],"agent":old["agent"],
        "previous":old["op"],"previousVersion":old["version"],"previousIdentity":old["identity"],
        "previousTargetIdentity":plan.target_identity,"targetIdentity":package_identity(&candidate)?,
        "version":s["version"],"identity":identity(&candidate)?,"path":path,"parentIdentity":identity(path.parent().context("未找到目标父目录")?)?,"undone":false,"time":now()});
    // A durable receipt next to both directories identifies them after a process crash.
    let mut receipt = fs::File::create_new(stage.path().join("receipt.json"))?;
    receipt.write_all(&serde_json::to_vec(&op)?)?;
    receipt.sync_all()?;
    drop(receipt);
    let paused = p.paused.load(Ordering::Acquire);
    ensure!(begin_commit(p), "操作已取消");
    // A pause during the last fsync must not revive an obsolete preview.
    installation::allowed(store, text(&old["agent"]))?;
    ensure!(
        (!paused || validate_live(store, old)? == path)
            && candidate_source(store, plan)? == source
            && fingerprint(&source) == s["version"]
            && package_identity(&path)? == plan.target_identity,
        "文件或目录身份已变化，已停止。请重新扫描并核对差异"
    );
    let dir = snapshots(store, id)?;
    reserve_move(stage.path(), &dir)?;
    // The old temporary name is now free for others to use.
    let _ = stage.keep();
    let mut prior = old.clone();
    prior["targetIdentity"] = op["previousTargetIdentity"].clone();
    swap(
        &path,
        &dir.join("candidate"),
        &dir.join("original"),
        &prior,
        &op,
        || store.save_op(&op),
    )?;
    p.done.store(3, Ordering::Release);
    Ok(op)
}

pub(super) fn restore(store: &Store, op: &Value) -> Result<()> {
    let _guard = writer(store)?;
    let path = validate_live(store, op)?;
    let dir = snapshots(store, text(&op["op"]))?;
    let old = json!({"identity":op["previousIdentity"],"version":op["previousVersion"],
        "targetIdentity":op["previousTargetIdentity"]});
    let mut done = op.clone();
    done["undone"] = json!(true);
    done["time"] = json!(now());
    swap(
        &path,
        &dir.join("original"),
        &dir.join("candidate"),
        op,
        &old,
        || store.save_op(&done),
    )
}

pub(super) fn found(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn record(db: &Connection, id: &str) -> Result<Option<Value>> {
    let raw: Option<String> = db
        .query_row("SELECT data FROM ops WHERE id=?", [id], |r| r.get(0))
        .optional()?;
    raw.map(|s| serde_json::from_str(&s).map_err(Into::into))
        .transpose()
}

struct Pending {
    item: Value,
    live: PathBuf,
    prior: Value,
    opposite: Value,
    saved: PathBuf,
    spare: PathBuf,
    installed: bool,
}

fn inspect(store: &Store, db: &Connection, dir: &Path) -> Result<Option<Pending>> {
    let id = name(dir);
    ensure!(
        id.len() == 20
            && id.bytes().all(|b| b.is_ascii_hexdigit())
            && dir.canonicalize()? == dir
            && !linked(dir)?,
        "快照目录不可信"
    );
    let receipt = dir.join("receipt.json");
    let meta = receipt.symlink_metadata()?;
    ensure!(
        meta.is_file() && !linked_meta(&meta) && meta.len() <= 64 * 1024,
        "回执不是有效文件"
    );
    let op: Value = serde_json::from_slice(&fs::read(receipt)?)?;
    ensure!(
        op["action"] == "升级快照" && op["op"] == id && op["undone"] == false,
        "回执不属于当前快照"
    );
    let recorded = record(db, id)?;
    if let Some(saved) = &recorded {
        if saved["undone"] == true || saved["historical"] == true {
            return Ok(None);
        }
        ensure!(*saved == op, "回执与本地记录不一致");
    }
    // A committed upgrade normally leaves only original/. An unfinished
    // rollback has already moved the upgraded copy back to candidate/.
    let rollback = recorded.is_some();
    let (saved, spare) = if rollback {
        (dir.join("candidate"), dir.join("original"))
    } else {
        (dir.join("original"), dir.join("candidate"))
    };
    if !found(&saved)? {
        return Ok(None);
    }
    let mut prev = record(db, text(&op["previous"]))?.context("未找到原版本安装记录")?;
    ensure!(
        prev["undone"] == false
            && matches!(
                prev["action"].as_str(),
                Some("升级快照" | "安装快照" | "接管快照")
            )
            && prev["identity"] == op["previousIdentity"]
            && prev["version"] == op["previousVersion"]
            && ["agent", "slug", "path"].iter().all(|k| prev[*k] == op[*k]),
        "旧版安装回执不一致"
    );
    let live = location(store, text(&op["agent"]), text(&op["slug"]))?;
    let parent = live.parent().context("目标父目录不可用")?;
    let parent_id = identity(parent)?;
    ensure!(
        live == Path::new(text(&op["path"]))
            && parent.canonicalize()? == parent
            && op.get("parentIdentity").is_none_or(|v| v == &parent_id),
        "安装目录已经变化"
    );
    let installed = found(&live)?;
    ensure!(
        installed != found(&spare)?,
        "原位置被占用或快照不完整，已隔离"
    );
    if !op["previousTargetIdentity"].is_null() {
        ensure!(
            prev["targetIdentity"].is_null()
                || prev["targetIdentity"] == op["previousTargetIdentity"],
            "旧版安装回执不一致"
        );
        prev["targetIdentity"] = op["previousTargetIdentity"].clone();
    }
    let (prior, opposite) = if rollback { (&op, &prev) } else { (&prev, &op) };
    verify_snapshot(&saved, prior)?;
    verify_snapshot(if installed { &live } else { &spare }, opposite)?;
    let item = json!({"op":id,"slug":op["slug"],"agent":op["agent"],"path":live,"recoverable":true,
        "action":if rollback{"回滚中断"}else{"升级中断"},
        "reason":if installed{"版本已切换但回执未提交。可恢复切换前的版本。"}else{"安装位置暂空。可将已核验的原版本放回。"},
        "version":prior["version"],"installed":installed,"receipt":key(&op.to_string()),"parent":parent_id});
    Ok(Some(Pending {
        item,
        live,
        prior: prior.clone(),
        opposite: opposite.clone(),
        saved,
        spare,
        installed,
    }))
}

/// Inspect persisted receipts only. Never move a directory when starting the app.
pub fn interrupted(store: &Store) -> Result<Vec<Value>> {
    let root = store.data.join("upgrades");
    if !found(&root)? {
        return Ok(vec![]);
    }
    ensure!(
        !linked(&root)? && root.canonicalize()? == root,
        "升级快照位置不可信"
    );
    let db = Connection::open_with_flags(
        store.data.join("index.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut result = vec![];
    for entry in fs::read_dir(root)? {
        let dir = entry?.path();
        if name(&dir).starts_with('.') {
            continue;
        }
        match inspect(store, &db, &dir) {
            Ok(Some(p)) => result.push(p.item),
            Ok(None) => (),
            Err(err) => result.push(json!({
                "op": name(&dir), "slug": "快照待核对", "path": dir, "action": "无法自动恢复",
                "reason": format!("未通过核验，已保留文件 · {err}"), "recoverable": false,
            })),
        }
    }
    Ok(result)
}

/// The caller must obtain explicit confirmation of this exact preview.
pub fn recover_interrupted(store: &Store, item: &Value) -> Result<()> {
    let _guard = writer(store)?;
    let id = text(&item["op"]);
    ensure!(
        item["recoverable"] == true && safe_slug(id),
        "此记录不可自动恢复"
    );
    let dir = store.data.join("upgrades").join(id);
    let check = || {
        inspect(store, &store.db()?, &dir)?
            .filter(|p| p.item == *item)
            .context("快照或位置已发生变化，请重新核对")
    };
    let p = check()?;
    if p.installed {
        ensure_independent(store, &p.live)?;
        let p = check()?;
        swap(
            &p.live,
            &p.saved,
            &p.spare,
            &p.opposite,
            &p.prior,
            || Ok(()),
        )
    } else {
        reserve_move(&p.saved, &p.live)?;
        verify_snapshot(&p.live, &p.prior)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn trial() -> Result<(tempfile::TempDir, Store, Value, Upgrade)> {
        let dir = tempfile::tempdir()?;
        let home = dir.path().join("home");
        let package = home.join(".agents/skills/test");
        fs::create_dir_all(&package)?;
        fs::create_dir_all(home.join(".codex"))?;
        let store = Store::new(home, dir.path().join("data"))?;
        fs::write(package.join("SKILL.md"), "original")?;
        let base = store.inventory()?.remove(0);
        let installed = install(&store, &base, "Codex")?;
        let id = draft(&store, "test", "revised", Some(&base))?;
        let skills = store.inventory()?;
        let draft = skills.iter().find(|s| s["id"] == id).unwrap();
        assert!(Upgrade::preview(&skills, &[], draft, "Codex").is_none());
        assert!(
            Upgrade::preview(&skills, std::slice::from_ref(&installed), &base, "Codex").is_none()
        );
        let plan =
            Upgrade::preview(&skills, std::slice::from_ref(&installed), draft, "Codex").unwrap();
        Ok((dir, store, installed, plan))
    }

    #[test]
    fn cancellation_during_preflight_discards_the_prepared_copy_and_receipt() -> Result<()> {
        use std::time::{Duration, Instant};
        let (_tmp, store, installed, plan) = trial()?;
        let dirs = || {
            entries(&store.data)
                .into_iter()
                .filter(|p| p.is_dir())
                .collect::<std::collections::BTreeSet<_>>()
        };
        let before = dirs();
        let p = Progress::default();
        p.stop.store(true, Ordering::Release);
        assert!(upgrade_with_progress(&store, &plan, &p).is_err());
        assert_eq!(p.done.load(Ordering::Acquire), 0);
        assert_eq!(dirs(), before);
        p.stop.store(false, Ordering::Release);
        // Delay the reference check until the disposable copy is complete.
        let gate = store.db()?;
        gate.execute_batch("BEGIN IMMEDIATE")?;
        std::thread::scope(|scope| -> Result<()> {
            let job = scope.spawn(|| upgrade_with_progress(&store, &plan, &p));
            let deadline = Instant::now() + Duration::from_secs(4);
            while p.done.load(Ordering::Acquire) == 0
                && !job.is_finished()
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            let copied = p.done.load(Ordering::Acquire);
            p.stop.store(true, Ordering::Release);
            gate.execute_batch("ROLLBACK")?;
            let error = job.join().unwrap().unwrap_err();
            assert_eq!(copied, 1);
            assert!(error.to_string().contains("操作已取消"), "{error}");
            Ok(())
        })?;
        assert!(!p.committing.load(Ordering::Acquire));
        assert_eq!(dirs(), before);
        assert!(!plan.rollback_path(&store).exists());
        assert_eq!(
            fingerprint(Path::new(text(&installed["path"]))),
            installed["version"]
        );
        assert_eq!(store.load()?.changes.len(), 1);
        Ok(())
    }

    #[test]
    fn revoked_draft_or_installation_cannot_use_an_open_preview() -> Result<()> {
        let (_tmp, store, installed, plan) = trial()?;
        let live = Path::new(text(&installed["path"]));
        let mut config = store.config()?;
        for scope in ["草稿", "Codex"] {
            config["noDirs"] = json!([scope]);
            store.finish_setup(&config, false)?;
            let error = upgrade(&store, &plan).unwrap_err();
            assert!(error.to_string().contains("停用"), "{error}");
            assert!(!plan.rollback_path(&store).exists());
            assert_eq!(fingerprint(live), installed["version"]);
        }
        Ok(())
    }

    #[test]
    fn a_legacy_upgrade_still_rolls_back_using_its_original_identity() -> Result<()> {
        let (_tmp, store, installed, plan) = trial()?;
        let mut receipt = upgrade(&store, &plan)?;
        for field in ["targetIdentity", "previousTargetIdentity"] {
            receipt.as_object_mut().unwrap().remove(field).unwrap();
        }
        store.save_op(&receipt)?;
        let dir = snapshots(&store, text(&receipt["op"]))?;
        fs::write(dir.join("receipt.json"), receipt.to_string())?;
        assert!(interrupted(&store)?.is_empty());
        undo(&store, &receipt)?;
        let live = Path::new(text(&installed["path"]));
        assert_eq!(identity(live)?, installed["identity"]);
        assert_eq!(fingerprint(live), installed["version"]);
        Ok(())
    }

    #[test]
    fn replacing_either_directory_with_equal_bytes_expires_the_plan() -> Result<()> {
        for draft in [true, false] {
            let (_tmp, store, installed, plan) = trial()?;
            let live = Path::new(text(&installed["path"]));
            let original = store.load()?;
            let before = trial_impact(&original.skills, &plan.candidate, "Codex").unwrap();
            let folder = if draft {
                source(&plan.candidate)?
            } else {
                live.into()
            };
            let backup = store.home.join("previous");
            fs::rename(&folder, &backup)?;
            copy_verified(&backup, &folder, &fingerprint(&backup))?;
            assert_ne!(package_identity(&backup)?, package_identity(&folder)?);
            assert!(upgrade(&store, &plan).is_err());
            assert_eq!(fingerprint(&folder), fingerprint(&backup));
            assert_eq!(fingerprint(live), installed["version"]);
            assert!(!plan.rollback_path(&store).exists());
            let refreshed = store.inventory()?;
            let candidate = refreshed
                .iter()
                .find(|s| s["id"] == plan.candidate["id"])
                .unwrap();
            let after = trial_impact(&refreshed, candidate, "Codex").unwrap();
            assert_ne!(before.key, after.key);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn sharing_is_by_physical_directory_and_rollback_uses_the_previewed_path() -> Result<()> {
        let (_tmp, store, installed, initial) = trial()?;
        let live = Path::new(text(&installed["path"]));
        let other = store.home.join(".claude/skills/test");
        fs::create_dir_all(other.parent().unwrap())?;
        std::os::unix::fs::symlink(live, &other)?;
        let shared = store.inventory()?;
        let impact = trial_impact(&shared, &initial.candidate, "Codex").unwrap();
        assert!(impact.shared);
        assert_eq!(impact.agents, ["Claude Code", "Codex"]);
        assert_eq!(impact.target, live);
        assert!(
            Upgrade::preview(
                &shared,
                std::slice::from_ref(&installed),
                &initial.candidate,
                "Codex"
            )
            .is_none()
        );
        assert!(upgrade(&store, &initial).is_err());
        fs::remove_file(&other)?;
        copy_verified(live, &other, text(&installed["version"]))?;
        let untouched = package_identity(&other)?;
        let independent = store.inventory()?;
        let selected = trial_impact(&independent, &initial.candidate, "Codex").unwrap();
        assert!(!selected.shared);
        assert_eq!(selected.agents, ["Codex"]);
        assert_ne!(selected.key, impact.key);
        let plan = Upgrade::preview(
            &independent,
            std::slice::from_ref(&installed),
            &initial.candidate,
            "Codex",
        )
        .unwrap();
        let backup = plan.rollback_path(&store);
        assert_eq!(plan.clone().rollback_path(&store), backup);
        assert!(!backup.exists());
        let receipt = upgrade(&store, &plan)?;
        assert_eq!(
            backup,
            store
                .data
                .join("upgrades")
                .join(text(&receipt["op"]))
                .join("original")
        );
        assert_eq!(fingerprint(&backup), installed["version"]);
        assert_eq!(fingerprint(live), initial.candidate["version"]);
        assert_eq!(package_identity(&other)?, untouched);
        assert_eq!(fingerprint(&other), installed["version"]);
        undo(&store, &receipt)?;
        assert_eq!(fingerprint(live), installed["version"]);
        assert_eq!(package_identity(&other)?, untouched);
        Ok(())
    }

    // Reproduce process exit before the receipt commit, after either rename.
    fn interrupt(store: &Store, op: &Value, rollback: bool, second_move: bool) -> Result<()> {
        let live = Path::new(text(&op["path"]));
        let dir = snapshots(store, text(&op["op"]))?;
        if !rollback {
            store
                .db()?
                .execute("DELETE FROM ops WHERE id = ?", [text(&op["op"])])?;
        }
        if rollback || !second_move {
            reserve_move(live, &dir.join("candidate"))?;
        }
        if rollback && second_move {
            reserve_move(&dir.join("original"), live)?;
        }
        Ok(())
    }

    #[test]
    fn writer_unlocks_after_use_even_while_a_duplicate_handle_survives() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let store = Store::new(tmp.path().into(), tmp.path().join("data"))?;
        let guard = writer(&store)?;
        let inherited = guard.0.try_clone()?;
        assert!(writer(&store).is_err());
        drop(guard);
        let next = writer(&store)?;
        drop(inherited);
        assert!(writer(&store).is_err());
        drop(next);
        Ok(())
    }

    #[test]
    fn both_switch_points_recover_the_version_before_the_interruption() -> Result<()> {
        for rollback in [false, true] {
            for second_move in [false, true] {
                let (_tmp, store, installed, plan) = trial()?;
                let op = upgrade(&store, &plan)?;
                assert!(interrupted(&store)?.is_empty());
                interrupt(&store, &op, rollback, second_move)?;
                let live = Path::new(text(&op["path"]));
                let dir = snapshots(&store, text(&op["op"]))?;
                let mut rows = interrupted(&store)?;
                assert_eq!(rows.len(), 1);
                let item = rows.pop().unwrap();
                assert_eq!(
                    item["action"],
                    if rollback {
                        "回滚中断"
                    } else {
                        "升级中断"
                    }
                );
                assert_eq!(live.exists(), second_move);
                let (prior, other, extra) = if rollback {
                    (&op, &installed, "original")
                } else {
                    (&installed, &op, "candidate")
                };
                assert_eq!(item["version"], prior["version"]);
                assert_eq!(item["recoverable"], true);
                recover_interrupted(&store, &item)?;
                assert_eq!(identity(live)?, prior["identity"]);
                assert_eq!(fingerprint(live), prior["version"]);
                assert_eq!(identity(&dir.join(extra))?, other["identity"]);
                assert!(interrupted(&store)?.is_empty());
                assert!(recover_interrupted(&store, &item).is_err());
                undo(&store, prior)?;
            }
        }
        Ok(())
    }

    #[test]
    fn recovery_preserves_new_files_and_rejects_stale_confirmation() -> Result<()> {
        let (_tmp, store, _installed, plan) = trial()?;
        let op = upgrade(&store, &plan)?;
        interrupt(&store, &op, false, false)?;
        let live = Path::new(text(&op["path"]));
        let item = interrupted(&store)?.pop().unwrap();
        let lock = writer(&store)?;
        assert!(recover_interrupted(&store, &item).is_err());
        drop(lock);
        let mut forged = item.clone();
        forged["version"] = json!("edited");
        assert!(recover_interrupted(&store, &forged).is_err());
        assert!(!live.exists());
        fs::create_dir(live)?;
        fs::write(live.join("SKILL.md"), "new copy")?;
        let conflict = interrupted(&store)?.pop().unwrap();
        assert_eq!(conflict["recoverable"], false);
        assert!(recover_interrupted(&store, &conflict).is_err());
        assert!(recover_interrupted(&store, &item).is_err());
        assert_eq!(fs::read_to_string(live.join("SKILL.md"))?, "new copy");
        let saved = snapshots(&store, text(&op["op"]))?.join("original");
        assert_eq!(identity(&saved)?, op["previousIdentity"]);
        Ok(())
    }

    #[test]
    fn upgrade_prevents_stale_writes_and_rolls_back_exactly() -> Result<()> {
        let (_tmp, store, installed, plan) = trial()?;
        let root = Path::new(text(&installed["path"]));
        let file = root.join("SKILL.md");
        fs::create_dir(root.join(".git"))?;
        assert!(upgrade(&store, &plan).is_err());
        fs::remove_dir(root.join(".git"))?;
        fs::write(&file, "edited")?;
        assert!(upgrade(&store, &plan).is_err());
        assert_eq!(fs::read_to_string(&file)?, "edited");
        fs::write(&file, "original")?;
        let op = upgrade(&store, &plan)?;
        assert_eq!(fs::read_to_string(&file)?, "revised");
        assert!(upgrade(&store, &plan).is_err());
        assert!(undo(&store, &installed).is_err());
        fs::write(&file, "edited after")?;
        assert!(undo(&store, &op).is_err());
        fs::write(&file, "revised")?;
        undo(&store, &op)?;
        assert_eq!(fs::read_to_string(&file)?, "original");
        assert_eq!(identity(root)?, installed["identity"]);
        assert!(undo(&store, &op).is_err());
        undo(&store, &installed)?;
        assert!(!file.exists());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn upgrade_excludes_new_references_and_changed_draft() -> Result<()> {
        let (_tmp, store, installed, plan) = trial()?;
        let root = Path::new(text(&installed["path"]));
        let extra = store.home.join(".claude/skills");
        fs::create_dir_all(&extra)?;
        std::os::unix::fs::symlink(root, extra.join("test"))?;
        assert!(upgrade(&store, &plan).is_err());
        fs::remove_file(extra.join("test"))?;
        fs::write(source(&plan.candidate)?.join("SKILL.md"), "edited")?;
        assert!(upgrade(&store, &plan).is_err());
        assert_eq!(fs::read_to_string(root.join("SKILL.md"))?, "original");
        Ok(())
    }
    #[test]
    fn failure_to_save_receipt_restores_original_and_keeps_candidate() -> Result<()> {
        let (_tmp, store, installed, plan) = trial()?;
        let root = Path::new(text(&installed["path"]));
        let candidate = source(&plan.candidate)?;
        let incoming = json!({"identity":identity(&candidate)?,"version":fingerprint(&candidate)});
        let backup = store.data.join("original");
        assert!(
            swap(root, &candidate, &backup, &installed, &incoming, || bail!(
                "unavailable"
            ))
            .is_err()
        );
        assert_eq!(identity(root)?, installed["identity"]);
        assert_eq!(identity(&candidate)?, incoming["identity"]);
        fs::create_dir(&backup)?;
        assert!(swap(root, &candidate, &backup, &installed, &incoming, || Ok(())).is_err());
        assert_eq!(identity(root)?, installed["identity"]);
        Ok(())
    }
}
