//! The same application code runs on both sides. The only transport is a
//! test-local Git repository. Never execute a script from the transferred tree.
use super::*;
use crate::{catalog, manage, store::Store};
use std::path::{Component, PathBuf};

mod exchange;
mod receiver;

const NAME: &str = "order-check";
const ENTRY: &str = "SKILL.md";
const SCRIPT: &str = "scripts/check.sh";
const INITIAL: &[u8] = b"# Order check\nReport the total. See [check](scripts/check.sh).\n";
const UPDATED: &[u8] =
    b"# Order check\nKeep the CSV header and report the total. See [check](scripts/check.sh).\n";
const OLD: &[u8] = b"#!/bin/sh\nprintf '%s\\n' 'order total'\n";
const LOCAL: &[u8] = b"#!/bin/sh\nprintf '%s\\n' 'order,total'\n";
const OTHER: &[u8] = b"# Order check\nKeep the original local format.\n";
const INVALID: &str = "Unexpected offline handoff state";

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
fn input(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && !catalog::linked_meta(&meta) && meta.len() <= max,
        INVALID
    );
    let bytes = fs::read(path)?;
    ensure!(bytes.len() as u64 == meta.len(), INVALID);
    Ok(bytes)
}
fn one(value: &Value) -> Result<&Value> {
    let [item] = list(value) else { bail!(INVALID) };
    Ok(item)
}

fn workspace(dir: &Path) -> Result<Store> {
    let home = dir.join("home");
    let data = dir.join("data");
    if !data.try_exists()? {
        fs::create_dir(&home)?;
        fs::create_dir(home.join(".codex"))?;
        let db = Store::new(home, data)?;
        let mut config = db.config()?;
        config["days"] = json!(0);
        config["project"] = json!(false);
        config["skills"] = json!(true);
        db.finish_setup(&config, false)?;
        Ok(db)
    } else {
        ensure!(data.join("index.sqlite3").is_file(), INVALID);
        Store::new(home, data)
    }
}

// Only the explicitly supplied scratch root may be used. Refuse unrelated
// directories, junctions and symbolic links instead of cleaning a caller's tree.
fn root(create: bool) -> Result<PathBuf> {
    let path = PathBuf::from(std::env::var_os("MYSKILLS_HANDOFF_ROOT").context(INVALID)?);
    ensure!(
        path.is_absolute()
            && path.file_name().is_some()
            && !path.components().any(|c| c == Component::ParentDir),
        INVALID
    );
    if create && !path.try_exists()? {
        fs::create_dir(&path)?;
    }
    ensure!(path.is_dir() && !linked(&path)?, INVALID);
    for dir in fs::read_dir(&path)? {
        let dir = dir?;
        ensure!(
            matches!(
                dir.file_name().to_str(),
                Some("source" | "receiver" | "exchange")
            ),
            INVALID
        );
        ensure!(dir.file_type()?.is_dir(), INVALID);
        for (i, item) in WalkDir::new(dir.path())
            .follow_root_links(false)
            .into_iter()
            .enumerate()
        {
            let meta = item?.path().symlink_metadata()?;
            ensure!(
                i < 4096 && !catalog::linked_meta(&meta) && (meta.is_dir() || meta.is_file()),
                INVALID
            );
        }
    }
    Ok(path)
}

fn packaged(root: &Path) -> Result<exchange::Packet> {
    let pinned = std::env::var("MYSKILLS_HANDOFF_SHA256")?;
    exchange::read(root, &pinned)
}

// Do not forward Git diagnostics, paths, receipt IDs or arbitrary file contents
// to CI logs. A failed stage identifies itself through the exact test name.
fn stage(action: impl FnOnce() -> Result<&'static str>) -> Result<()> {
    let result = action();
    HOST.with_borrow_mut(|host| *host = None);
    let summary = result.map_err(|_| anyhow!(INVALID))?;
    println!("{summary}");
    Ok(())
}

#[test]
fn same_host_round_trip() -> Result<()> {
    stage(|| {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let digest = exchange::export(root)?;
        let packet = exchange::read(root, &digest)?;
        ensure!(exchange::read(root, &"0".repeat(64)).is_err(), INVALID);
        receiver::receive(root, &packet)?;
        receiver::receive(root, &packet)?;
        receiver::revert(root, &packet)?;
        receiver::revert(root, &packet)?;
        receiver::verify(root, &packet)?;
        exchange::verify(root, &packet)?;
        Ok("One host, two isolated homes, one installation and one rollback.")
    })
}

#[test]
#[ignore = "Manual handoff. Export only the two generated exchange files."]
fn export_source() -> Result<()> {
    stage(|| {
        let root = root(true)?;
        let pin = exchange::export(&root)?;
        exchange::verify(&root, &exchange::read(&root, &pin)?)?;
        Ok("Two synthetic revisions verified. The exchange contains two files.")
    })
}

#[test]
#[ignore = "Manual handoff. Use a fresh receiver root and a pinned manifest."]
fn receive_and_deploy() -> Result<()> {
    stage(|| {
        let root = root(false)?;
        receiver::receive(&root, &packaged(&root)?)?;
        Ok("Verified both revisions, the merged draft and the single selected destination.")
    })
}

#[test]
#[ignore = "Manual handoff. Reopen the receiver without reinstalling."]
fn resume_and_revert() -> Result<()> {
    stage(|| {
        let root = root(false)?;
        receiver::revert(&root, &packaged(&root)?)?;
        Ok("Reopened the recorded installation and verified rollback.")
    })
}

#[test]
#[ignore = "Manual handoff. Reopen after rollback."]
fn verify_reverted() -> Result<()> {
    stage(|| {
        let root = root(false)?;
        receiver::verify(&root, &packaged(&root)?)?;
        Ok("One reverted installation, no outstanding work, other client unchanged.")
    })
}

#[test]
#[ignore = "Manual handoff. Check the pinned source independently."]
fn verify_source() -> Result<()> {
    stage(|| {
        let root = root(false)?;
        let packet = packaged(&root)?;
        exchange::verify(&root, &packet)?;
        if root.join("source").is_dir() {
            Ok("The original workspace and both source revisions are unchanged.")
        } else {
            Ok(
                "Both source revisions match the pinned exchange. No original workspace on this runner.",
            )
        }
    })
}
