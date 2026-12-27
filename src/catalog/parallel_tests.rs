use super::*;
use std::{
    fs::OpenOptions,
    sync::atomic::{AtomicUsize, Ordering},
};

fn package(root: &Path, name: &str) -> Result<PathBuf> {
    let dir = root.join(name);
    fs::create_dir_all(dir.join("assets"))?;
    fs::write(
        dir.join("SKILL.md"),
        "---\nname: report\ndescription: Tables\n---\n",
    )?;
    fs::write(dir.join("assets/rows"), name)?;
    Ok(dir)
}

fn inventory(home: &Path) -> Vec<Value> {
    let (rows, issues) = scan(home, &home.join("data"), &json!({"project":false}));
    assert!(issues.is_empty());
    rows
}

#[test]
fn parallel_and_serial_fingerprints_match_in_catalog_order() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let base = home.join(".codex/skills");
    for i in 0..16 {
        package(&base, &format!("file-{i:02}"))?;
    }
    // A package failure must remain local. It must not hide the rest of the catalog.
    fs::write(base.join("file-11/.env"), "fixture")?;
    let mut rows = inventory(&home);
    assert_eq!(rows.len(), 16);
    assert!(
        rows.windows(2)
            .all(|w| text(&w[0]["id"]) < text(&w[1]["id"]))
    );
    assert_eq!(rows.iter().filter(|s| s["version"] == "").count(), 1);
    for row in &rows {
        let version = fingerprint(&source(row)?);
        assert_eq!(row["version"], version);
        assert_eq!(row["locations"][0]["version"], version);
    }
    let workers = Mutex::new(HashSet::new());
    let calls = AtomicUsize::new(0);
    let baseline = rows.clone();
    fill_versions(&mut rows, |path| {
        workers.lock().unwrap().insert(thread::current().id());
        calls.fetch_add(1, Ordering::Relaxed);
        fingerprint(path)
    });
    assert_eq!(calls.into_inner(), 16);
    assert!((1..=4).contains(&workers.into_inner().unwrap().len()));
    assert_eq!(rows, baseline);
    let current = thread::current().id();
    fill_versions(&mut rows[..7], |path| {
        assert_eq!(thread::current().id(), current);
        fingerprint(path)
    });
    assert_eq!(rows, baseline);

    // Do not trust the previous version, even if the path, size and mtime are unchanged.
    let file = base.join("file-04/assets/rows");
    let modified = file.metadata()?.modified()?;
    fs::write(&file, "file-XX")?;
    OpenOptions::new()
        .write(true)
        .open(&file)?
        .set_modified(modified)?;
    let updated = inventory(&home);
    assert_eq!(rows.iter().zip(&updated).filter(|(a, b)| a != b).count(), 1);
    let changed = updated
        .iter()
        .find(|row| row["locations"][0]["path"] == json!(base.join("file-04")))
        .unwrap();
    assert_eq!(changed["version"], fingerprint(&base.join("file-04")));
    Ok(())
}

#[cfg(unix)]
#[test]
fn links_share_one_read_but_independent_copies_are_checked_separately() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let shared = package(&home.join(".agents/skills"), "report")?;
    let base = home.join(".codex/skills");
    let independent = package(&base, "report")?;
    for i in 0..10 {
        symlink(&shared, base.join(format!("alias-{i}")))?;
    }
    let outside = package(&home.join("outside"), "report")?;
    symlink(&outside, base.join("blocked"))?;
    symlink(home.join("missing"), base.join("broken"))?;
    let mut rows = inventory(&home);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows.iter().filter(|r| r["version"] == "").count(), 2);
    let calls = Mutex::new(Vec::new());
    fill_versions(&mut rows, |path| {
        calls.lock().unwrap().push(path.to_owned());
        fingerprint(path)
    });
    let visited = calls.into_inner().unwrap();
    assert_eq!(visited.len(), 2);
    assert!(visited.contains(&shared) && visited.contains(&independent));
    let aliases = rows
        .iter()
        .find(|r| r["locations"].as_array().unwrap().len() == 11)
        .unwrap();
    assert_eq!(aliases["version"], fingerprint(&independent));
    assert!(
        aliases["locations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|loc| loc["version"] == aliases["version"])
    );
    fs::set_permissions(
        independent.join("assets/rows"),
        fs::Permissions::from_mode(0o700),
    )?;
    assert_ne!(fingerprint(&independent), aliases["version"]);
    let changed = inventory(&home);
    assert_eq!(rows.iter().zip(&changed).filter(|(a, b)| a != b).count(), 1);

    // Simulate retargeting after discovery and before a queued worker starts.
    fs::rename(&shared, home.join("retired"))?;
    symlink(&outside, &shared)?;
    fill_versions(&mut rows, |path| {
        assert_eq!(path, independent);
        fingerprint(path)
    });
    assert_eq!(rows.iter().filter(|r| r["version"] == "").count(), 3);
    Ok(())
}

#[test]
fn preview_and_disabled_sources_do_not_publish_versions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let data = home.join("data");
    let base = home.join(".codex/skills");
    for i in 0..10 {
        package(&base, &format!("demo-{i}"))?;
    }
    package(&home.join(".pi/agent/skills"), "other")?;
    let config = json!({"project": false, "noDirs":["Pi"]});
    let (preview, issues) = collect(&home, &data, &mut Tracker::new(&config, &Value::Null), true);
    assert!(issues.is_empty());
    assert_eq!(preview.len(), 10);
    assert!(preview.iter().all(|row| row.get("version").is_none()
        && row.get("desc").is_none()
        && row.get("locations").is_none()));
    let (full, issues) = scan(&home, &data, &config);
    assert!(issues.is_empty());
    assert_eq!(full.len(), preview.len());
    for (row, estimate) in full.iter().zip(&preview) {
        assert_eq!(row["id"], estimate["id"]);
        assert_ne!(row["version"], "");
        assert_eq!(row["locations"][0]["agent"], "Codex");
    }
    Ok(())
}

#[test]
fn actual_entry_name_comes_from_the_directory_and_exact_case_wins() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let dir = home.join(".codex/skills/report");
    fs::create_dir_all(&dir)?;
    let alt = dir.join("skill.md");
    let exact = dir.join("SKILL.md");
    fs::write(
        &alt,
        "---\nname: lower\ndescription: Alternate spelling\n---",
    )?;
    let rows = inventory(&home);
    assert_eq!(rows.len(), 1);
    assert!(has_entry(&dir));
    assert_eq!(rows[0]["locations"][0]["entryName"], "skill.md");
    assert_eq!(rows[0]["slug"], "lower");
    if exact.exists() {
        // Force a real case change on APFS even if a direct case-only rename is a no-op.
        fs::rename(&alt, dir.join("moving"))?;
        fs::rename(dir.join("moving"), &exact)?;
    }
    fs::write(
        &exact,
        "---\nname: canonical\ndescription: Preferred spelling\n---",
    )?;
    let rows = inventory(&home);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["locations"][0]["entryName"], "SKILL.md");
    assert_eq!(rows[0]["slug"], "canonical");
    let names = [alt, exact.clone()];
    assert_eq!(entry_in(&names), Some(&exact));
    Ok(())
}
