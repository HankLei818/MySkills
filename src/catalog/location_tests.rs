use super::*;

fn root(home: &Path, relative: &str) -> Result<PathBuf> {
    let path = home.join(relative);
    fs::create_dir_all(&path)?;
    fs::write(path.join("SKILL.md"), "---\nname: sample\n---\n")?;
    Ok(path)
}

#[test]
fn current_scope_and_directory_identity_are_required_even_when_bytes_match() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let data = home.join("state");
    let config = json!({"project":false});
    let path = root(&home, ".codex/skills/sample")?;
    let row = scan(&home, &data, &config).0.remove(0);
    let loc = &row["locations"][0];
    assert!(scanned_locations(&home, &data, &config, [loc, loc]));
    assert!(!scanned_locations(
        &home,
        &data,
        &json!({"noDirs":["Codex"]}),
        [loc]
    ));
    let mut legacy = loc.clone();
    legacy.as_object_mut().unwrap().remove("targetIdentity");
    assert!(!scanned_locations(&home, &data, &config, [&legacy]));
    let other = home.join("somewhere-else");
    fs::create_dir_all(&other)?;
    assert!(!scanned_locations(&other, &data, &config, [loc]));
    let outside = root(&home, "old-workspace/sample")?;
    let mut forged = loc.clone();
    forged["path"] = json!(outside);
    forged["target"] = json!(outside);
    forged["targetIdentity"] = json!(crate::manage::package_identity(&outside)?);
    assert!(!scanned_locations(&home, &data, &config, [&forged]));

    fs::rename(&path, home.join("prior"))?;
    root(&home, ".codex/skills/sample")?;
    assert_eq!(fingerprint(&path), row["version"]);
    assert!(!scanned_locations(&home, &data, &config, [loc]));
    let new = scan(&home, &data, &config).0.remove(0);
    assert!(scanned_locations(
        &home,
        &data,
        &config,
        [&new["locations"][0]]
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn retargeted_link_and_revoked_shared_root_invalidate_all_aliases() -> Result<()> {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir()?;
    let home = temp.path().canonicalize()?;
    let data = home.join("state");
    let config = json!({"project":false});
    let target = root(&home, ".agents/skills/sample")?;
    let outside = root(&home, "outside/sample")?;
    let alias = home.join(".codex/skills/alias");
    fs::create_dir_all(alias.parent().unwrap())?;
    symlink(&target, &alias)?;
    let row = scan(&home, &data, &config).0.remove(0);
    let locs = row["locations"].as_array().unwrap();
    assert_eq!(locs.len(), 2);
    assert!(scanned_locations(&home, &data, &config, locs));
    let only_alias = locs.iter().find(|l| l["link"] == true).unwrap();
    assert!(!scanned_locations(
        &home,
        &data,
        &json!({"noDirs":["共享目录"]}),
        [only_alias]
    ));
    fs::remove_file(&alias)?;
    symlink(&outside, &alias)?;
    assert!(!scanned_locations(&home, &data, &config, locs));
    Ok(())
}
