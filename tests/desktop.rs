//! Exercise the shipped binary. A child's default data location always points
//! at the fixture, including when validating incomplete command lines.
use anyhow::Result;
use myskills::store::Store;
use rusqlite::Connection;
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn executable() -> std::path::PathBuf {
    std::env::var_os("MYSKILLS_TEST_APP")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_myskills").into())
        .canonicalize()
        .expect("找不到待验收的 MySkills 可执行程序")
}
fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(executable())
        .current_dir(root)
        .env("MYSKILLS_DATA", root.join("default"))
        .env_remove("MYSKILLS_CAPTURE")
        .args(args)
        .output()
        .unwrap()
}
fn report(root: &Path, args: &[&str]) -> Value {
    let out = run(root, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn refused(root: &Path, args: &[&str]) {
    let out = run(root, args);
    assert!(!out.status.success(), "{args:?}");
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("panicked"),
        "unexpected panic: {args:?}"
    );
}

#[test]
fn cli_maintenance_is_exclusive_and_requires_an_explicit_restore_destination() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for args in [
        &["--diagnostics", "--scan"][..],
        &["--snapshot", "--data", "leave alone"],
        &["--verify-snapshot", "demo", "--status"],
        &["--restore-snapshot", "demo"],
        &["--snapshot", "demo", "--snapshot", "second"],
        &["--data", "a", "--data", "b", "--status"],
        &["--data", "--status"],
        &["--restore-snapshot", "demo", "--data", ""],
    ] {
        refused(root, args);
    }
    assert!(
        String::from_utf8(run(root, &["--version"]).stdout)?.contains(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(report(root, &["--diagnostics"])["index"], "missing");
    assert_eq!(fs::read_dir(root)?.count(), 0);
    Ok(())
}

#[test]
fn losing_saved_permissions_never_defaults_to_all_personal_sources() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let folder = root.join("user/.agents/skills/hidden");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("SKILL.md"), "private")?;
    let args = ["--home", "user", "--data", "db", "--scan"];
    let store = Store::new(root.join("user"), root.join("db"))?;
    store.configure(&serde_json::json!({"days":0,"skills":false,"project":false}))?;
    assert_eq!(report(root, &args)["skills"], 0);
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    db.execute("delete from meta where key='config'", [])?;
    for key in ["config", "setup", "catalog"] {
        db.execute("delete from meta where key=?", [key])?;
        refused(root, &args);
        assert!(store.load().is_err());
        assert_eq!(
            db.query_row("select count(*) from meta where key='config'", [], |r| {
                r.get::<_, usize>(0)
            })?,
            0
        );
    }
    db.execute("delete from meta where key='last'", [])?;
    db.execute(
        "insert into logs values ('old', 'v1', '{\"id\":\"t\"}', null)",
        [],
    )?;
    refused(root, &args);
    assert_eq!(
        db.query_row("select count(*) from logs", [], |r| r.get::<_, usize>(0))?,
        1
    );
    Ok(())
}

#[test]
fn shipped_binary_round_trip_does_not_grant_the_original_scan_scope() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let home = root.join("家 目录");
    let skill = home.join(".agents/skills/blue");
    fs::create_dir_all(&skill)?;
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: blue\ndescription: offline\n---\nprivate-content",
    )?;
    let first = report(root, &["--data", "数据 甲", "--home", "家 目录", "--scan"]);
    assert_eq!(first["skills"], 1);
    let diag = report(root, &["--diagnostics", "--data", "数据 甲"]);
    assert_eq!(diag["index"], "ok");
    assert!(
        !["private-content", "blue", "数据 甲"]
            .iter()
            .any(|s| diag.to_string().contains(s))
    );
    let snap = report(root, &["--snapshot", "本机 快照", "--data", "数据 甲"]);
    let verify = report(root, &["--verify-snapshot", "本机 快照"]);
    assert_eq!(snap["digest"], verify["digest"]);
    refused(root, &["--status", "--data", "本机 快照/payload/nested"]);
    assert!(!root.join("本机 快照/payload/nested").exists());
    let restored = report(
        root,
        &["--restore-snapshot", "本机 快照", "--data", "工作台 乙"],
    );
    assert_eq!(restored["digest"], snap["digest"]);
    assert_eq!(restored["restricted"], true);
    refused(
        root,
        &["--home", "家 目录", "--data", "工作台 乙", "--scan"],
    );
    refused(
        root,
        &["--data", "数据 甲", "--restore-snapshot", "本机 快照"],
    );
    let target = Store::new(home, root.join("工作台 乙"))?;
    assert_eq!(target.setup_state()?, "restored");
    let ds = target.load()?;
    assert_eq!(ds.skills[0]["locations"][0]["blocked"], true);
    assert_eq!(ds.config["days"], 0);
    assert_eq!(ds.config["skills"], false);
    assert_eq!(
        report(root, &["--data", "数据 甲", "--status"])["skills"],
        1
    );
    assert_eq!(
        report(root, &["--verify-snapshot", "本机 快照"])["digest"],
        snap["digest"]
    );
    assert!(!root.join("default").exists());
    Ok(())
}

#[test]
fn damaged_or_unrelated_database_gets_no_silent_replacement() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let state = root.join("index");
    fs::create_dir(&state)?;
    let path = state.join("index.sqlite3");
    let bad = b"not a database - secret-id";
    fs::write(&path, bad)?;
    assert_eq!(
        report(root, &["--data", "index", "--diagnostics"])["index"],
        "damaged"
    );
    refused(root, &["--data", "index", "--status"]);
    assert_eq!(fs::read(&path)?, bad);
    fs::remove_file(&path)?;
    Connection::open(&path)?
        .execute_batch("CREATE TABLE unrelated(value); INSERT INTO unrelated VALUES(17)")?;
    let before = fs::read(&path)?;
    refused(root, &["--data", "index", "--status"]);
    assert_eq!(fs::read(&path)?, before);
    Connection::open(&path)?.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY, data TEXT)")?;
    let before = fs::read(&path)?;
    refused(root, &["--data", "index", "--status"]);
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}

#[test]
fn missing_index_with_orphaned_journals_is_not_reinitialized() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let state = root.join("state");
    let store = Store::new(root.to_owned(), state.clone())?;
    let index = state.join("index.sqlite3");
    fs::rename(&index, state.join("original"))?;
    assert!(store.load().is_err());
    assert!(!index.exists());
    for suffix in ["wal", "shm", "journal"] {
        let path = state.join(format!("index.sqlite3-{suffix}"));
        fs::write(&path, "orphaned")?;
        refused(root, &["--data", "state", "--status"]);
        assert!(!index.exists());
        assert_eq!(fs::read_to_string(&path)?, "orphaned");
        fs::remove_file(path)?;
    }
    Ok(())
}

#[test]
fn sqlite_auxiliary_files_cannot_alias_another_private_file() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let data = root.join("state");
    let original = root.join("separate");
    fs::write(&original, "must stay untouched")?;
    Store::new(root.to_owned(), data.clone())?;
    for suffix in ["wal", "shm", "journal"] {
        let sidecar = data.join(format!("index.sqlite3-{suffix}"));
        fs::hard_link(&original, &sidecar)?;
        refused(root, &["--data", "state", "--status"]);
        assert_eq!(fs::read_to_string(&original)?, "must stay untouched");
        fs::remove_file(sidecar)?;
    }
    Ok(())
}

#[test]
fn invalid_json_shapes_are_diagnostic_errors_instead_of_panics() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let store = Store::new(root.to_owned(), root.join("user"))?;
    store.configure(&serde_json::json!({"days":0,"skills":false,"project":false}))?;
    let db = Connection::open(store.data.join("index.sqlite3"))?;
    for (key, bad) in [
        ("last", "3"),
        ("last", "[]"),
        ("config", "false"),
        ("config", "[]"),
        ("catalog", "[true]"),
        ("labels", r#"{"example":[]}"#),
    ] {
        db.execute("insert or replace into meta values(?,?)", [key, bad])?;
        refused(root, &["--data", "user", "--status"]);
        db.execute("delete from meta where key=?", [key])?;
        if key == "config" {
            store.configure(&serde_json::json!({"days":0,"skills":false,"project":false}))?;
        }
    }
    for bad in ["12", "[]", r#"{"id":"case","events":{},"time":1}"#] {
        db.execute(
            "insert or replace into logs values('only-file','s',?,NULL)",
            [bad],
        )?;
        refused(root, &["--data", "user", "--status"]);
        assert_eq!(
            db.query_row("select info from logs", [], |r| r.get::<_, String>(0))?,
            bad
        );
    }
    Ok(())
}

/// Explicit opt-in. Starts real native windows, captures only each app's own
/// framebuffer and checks that light/dark and error screens actually render.
/// The same fixture runs on macOS, Windows and either Linux display protocol.
#[test]
#[ignore = "requires a running native desktop"]
fn packaged_desktop_smoke() -> Result<()> {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let exe = executable();
    let skill = root.join("本机 用户/.agents/skills/demo");
    let logs = root.join("本机 用户/.freehand/sessions/demo/log");
    fs::create_dir_all(&skill)?;
    fs::create_dir_all(&logs)?;
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: demo\ndescription: 离线验收\n---\ncheck",
    )?;
    fs::write(logs.join("journal.jsonl"),[
        r#"{"kind":"user","text":"demo"}"#,
        r#"{"kind":"model_call","model":"demo-model"}"#,
        r#"{"kind":"tool_call","tool":"bash","args":{"command":"cat ~/.agents/skills/demo/SKILL.md"}}"#,
        r#"{"kind":"tool_result","exit_code":0,"output":"ok"}"#,
    ].join("\n")+"\n")?;
    let mut count = 0;
    let launch = |data: &str| {
        let mut cmd = Command::new(&exe);
        cmd.current_dir(root)
            .env("MYSKILLS_DATA", root.join("isolated-default"))
            .env_remove("MYSKILLS_CAPTURE")
            .args(["--home", "本机 用户", "--data", data]);
        cmd
    };
    let damaged = root.join("损坏样本");
    fs::create_dir(&damaged)?;
    fs::write(damaged.join("index.sqlite3"), "damaged fixture")?;
    let mut frames = std::collections::HashSet::new();
    let mut scan_before = None;
    for (data, view, dark, compact) in [
        ("首次", "welcome", false, true),
        ("首次", "snapshots", true, true),
        ("扫描", "home", false, false),
        ("扫描", "home", true, true),
        ("扫描", "replay", true, true),
        ("扫描", "tasks", false, true),
        ("扫描", "evaluate", false, true),
        ("扫描", "privacy", true, false),
        ("扫描", "snapshots", false, true),
        ("损坏样本", "home", true, true),
    ] {
        if data == "扫描" && scan_before.is_none() {
            let result = launch(data).arg("--scan").output()?;
            assert!(result.status.success());
            let before: Value = serde_json::from_slice(&result.stdout)?;
            assert_eq!(before["skills"], 1);
            assert_eq!(before["sessions"], 1);
            assert_eq!(before["events"], 1);
            scan_before = Some(before);
        }
        let path = root.join(format!("frame-{count}.ppm"));
        let start = Instant::now();
        let mut cmd = launch(data);
        cmd.env("MYSKILLS_CAPTURE", &path)
            .env("MYSKILLS_THEME", if dark { "dark" } else { "light" })
            .args(["--view", view, "--no-scan"]);
        if compact {
            cmd.arg("--compact");
        }
        let mut child = cmd.spawn()?;
        loop {
            if let Some(status) = child.try_wait()? {
                assert!(status.success(), "{view} failed: {status}");
                break;
            }
            if start.elapsed() > Duration::from_secs(45) {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!("window did not close after capture: {view}");
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let bytes = fs::read(&path)?;
        let mut parts = bytes.splitn(4, |c| *c == b'\n');
        assert_eq!(parts.next(), Some(b"P6".as_slice()));
        let size = std::str::from_utf8(parts.next().unwrap())?
            .split_whitespace()
            .map(str::parse::<usize>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        assert_eq!(parts.next(), Some(b"255".as_slice()));
        let pixels = parts.next().unwrap();
        assert_eq!(size.len(), 2);
        assert!(
            size[0] >= 640 && size[1] >= 420,
            "undersized window {size:?}"
        );
        assert_eq!(pixels.len(), size[0] * size[1] * 3);
        let mut values = [0usize; 256];
        for pixel in pixels.chunks_exact(3).step_by(8) {
            values[pixel[1] as usize] += 1;
        }
        let mode = values.iter().enumerate().max_by_key(|(_, n)| *n).unwrap().0;
        assert_eq!(mode < 128, dark, "wrong theme {data} {view}");
        assert!(
            values.iter().filter(|v| **v > 1).count() > 35,
            "blank frame {view}"
        );
        if view == "welcome" {
            // A full-sized background can obscure a button that still receives clicks.
            // Sample the recovery link, away from the logo and theme toggle.
            let w = size[0];
            let ink = (12 * w / 960..44 * w / 960)
                .flat_map(|y| (759 * w / 960..875 * w / 960).map(move |x| (y * w + x) * 3))
                .filter(|&i| pixels[i + 1].abs_diff(mode as u8) > 48)
                .count();
            assert!(ink > 24, "snapshot recovery link hidden at {size:?}");
        }
        use sha2::Digest;
        assert!(
            frames.insert(sha2::Sha256::digest(&bytes)),
            "duplicate frame {view}"
        );
        count += 1;
        println!(
            "window {count} {data} {view} {size:?} dark={dark} {:.3}s",
            start.elapsed().as_secs_f64()
        );
    }
    assert_eq!(frames.len(), 10);
    let status = launch("扫描").arg("--status").output()?;
    assert_eq!(
        serde_json::from_slice::<Value>(&status.stdout)?,
        scan_before.unwrap()
    );
    assert_eq!(
        fs::read_to_string(damaged.join("index.sqlite3"))?,
        "damaged fixture"
    );
    assert!(!root.join("isolated-default").exists());
    Ok(())
}

#[test]
fn compare_installs_by_id_without_reading_unselected_paths_or_printing_bodies() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for (client, body) in [(".codex", "HIDDEN-A"), (".freehand", "HIDDEN-B")] {
        let location = root.join(client).join("skills/probe");
        fs::create_dir_all(&location)?;
        fs::write(
            location.join("SKILL.md"),
            "---\nname: probe\ndescription: test\n---\nprivate-content",
        )?;
        fs::write(location.join("tool.sh"), body)?;
    }
    let home = root.to_str().unwrap();
    let base = ["--home", home];
    let options = [
        base.as_slice(),
        &["--scan", "--capabilities", "--skill", "probe"],
    ]
    .concat();
    let snapshot = report(root, &options);
    let ids = snapshot["agents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["entryLocations"][0]["skillId"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids.len(), 2);
    let compare = ["--home", home, "--compare-packages", ids[0], ids[1]];
    let diff = report(root, &compare);
    assert_eq!(diff["relation"], "different");
    assert_eq!(diff["unchanged"], 1);
    assert_eq!(diff["changes"][0]["path"], "tool.sh");
    assert_eq!(diff["changes"][0]["contentChanged"], true);
    for token in [home, "private-content", "HIDDEN-", "hash", "SKILL.md"] {
        assert!(!diff.to_string().contains(token));
    }
    refused(root, &["--compare-packages", home, ids[1]]);
    refused(root, &["--compare-packages", ids[0]]);
    refused(root, &["--compare-packages", ids[0], ids[1], "--scan"]);
    fs::write(root.join(".codex/skills/probe/tool.sh"), "HIDDEN-B")?;
    refused(root, &compare);
    Ok(())
}
