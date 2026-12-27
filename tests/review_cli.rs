//! Offline review accepts a file or standard input and must stay outside
//! normal application startup, including on invalid input.
use myskills::share;
use serde_json::Value;
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn run(dir: &Path, arguments: &[impl AsRef<OsStr>], bytes: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_myskills"))
        .current_dir(dir)
        .env("MYSKILLS_HOME", dir.join("home"))
        .env("MYSKILLS_DATA", dir.join("data"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.stderr.is_empty());
    assert!(!dir.join("data").exists() && !dir.join("home").exists());
    output
}

fn summary(out: Output, code: i32) -> Value {
    assert_eq!(out.status.code(), Some(code));
    let line = String::from_utf8(out.stdout).unwrap();
    assert_eq!(line.lines().count(), 1);
    assert!(!line.contains("CONFIDENTIAL") && !line.contains("shipping"));
    let value: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(value["exitCode"], code);
    value
}

#[test]
fn an_empty_workspace_can_check_relative_paths_and_streams_with_the_same_result() {
    let fixture = serde_json::from_str::<Value>(share::sample()).unwrap();
    let mut regressed = fixture.clone();
    let mut extra = regressed["results"][4].clone();
    extra["side"] = Value::from("candidate");
    regressed["results"].as_array_mut().unwrap().push(extra);
    let mut fixed = regressed.clone();
    fixed["results"][3]["outcome"] = Value::from("pass");
    let input = "CONFIDENTIAL 复核 例 1.json";
    for (doc, code) in [
        (fixture, 2),
        (regressed, 1),
        (fixed, 0),
        (Value::from("CONFIDENTIAL"), 3),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let raw = serde_json::to_vec(&doc).unwrap();
        let streamed = summary(run(dir.path(), &["--check-report", "-"], &raw), code);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        fs::write(dir.path().join(input), &raw).unwrap();
        let from_file = summary(run(dir.path(), &["--check-report", input], &[]), code);
        let expected = share::inspect(&raw).markdown();
        for rendered in [
            run(dir.path(), &["--check-report", input, "--markdown"], &[]),
            run(dir.path(), &["--check-report", "-", "--markdown"], &raw),
        ] {
            assert_eq!(rendered.status.code(), Some(code));
            assert_eq!(rendered.stdout, expected.as_bytes());
            assert!(!expected.contains("CONFIDENTIAL"));
        }
        assert_eq!(from_file, streamed);
        assert_eq!(streamed, share::inspect(&raw).summary());
        assert_eq!(fs::read(dir.path().join(input)).unwrap(), raw);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn malformed_invocations_never_start_scans_or_fall_back_to_other_commands() {
    let dir = tempfile::tempdir().unwrap();
    for (i, args) in [
        &["--check-report"][..],
        &["--check-report", "CONFIDENTIAL"],
        &["--check-report", "--version"],
        &["--scan", "--check-report", "-"],
        &["--check-report", "-", "--check-report", "-"],
        &["--check-report", "-", "--data", "CONFIDENTIAL"],
        &["--home", "CONFIDENTIAL", "--check-report", "-"],
    ]
    .into_iter()
    .enumerate()
    {
        let v = summary(run(dir.path(), args, &[]), 3);
        assert_eq!(
            v["issues"][0]["code"],
            if i == 1 { "unreadable" } else { "usage" }
        );
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn markdown_is_an_output_choice_for_a_single_offline_check_only() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        &["--markdown"][..],
        &["--check-report", "-", "--markdown", "--markdown"],
        &[
            "--home",
            "CONFIDENTIAL",
            "--check-report",
            "-",
            "--markdown",
        ],
    ] {
        let out = run(dir.path(), args, &[]);
        assert_eq!(out.status.code(), Some(3));
        let note = String::from_utf8(out.stdout).unwrap();
        assert!(note.starts_with("## MySkills review") && note.contains("usage"));
        assert!(!note.contains("CONFIDENTIAL"));
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn an_oversize_report_is_distinct_from_bad_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let name = "oversize.json";
    let bytes = vec![b' '; share::MAX_BYTES + 1];
    fs::write(dir.path().join(name), &bytes).unwrap();
    for output in [
        run(dir.path(), &["--check-report", name], &[]),
        run(dir.path(), &["--check-report", "-"], &bytes),
    ] {
        assert_eq!(summary(output, 3)["issues"][0]["code"], "limit");
    }
    assert_eq!(
        summary(run(dir.path(), &["--check-report", "-"], b"{"), 3)["issues"][0]["code"],
        "syntax"
    );
}

#[cfg(unix)]
#[test]
fn non_unicode_report_paths_are_not_rendered_or_lost() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let name = OsStr::from_bytes(b"CONFIDENTIAL-\xff.json");
    let args = [OsStr::new("--check-report"), name];
    let missing = summary(run(dir.path(), &args, &[]), 3);
    assert_eq!(missing["issues"][0]["code"], "unreadable");

    // APFS rejects this byte sequence at file creation. Linux also exercises
    // the success path with a real file whose name cannot be shown as UTF-8.
    #[cfg(target_os = "linux")]
    {
        fs::write(dir.path().join(name), share::sample()).unwrap();
        let output = run(dir.path(), &args, &[]);
        assert_eq!(summary(output, 2)["regressions"], serde_json::json!([2]));
    }
}

#[test]
fn both_public_examples_use_the_same_cases_and_change_only_the_second_outcome() {
    let dir = tempfile::tempdir().unwrap();
    let original = include_bytes!("../examples/review/regression.json");
    let fixed = include_bytes!("../examples/review/fixed.json");
    let mut doc: Value = serde_json::from_slice(original).unwrap();
    let result = doc["results"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["number"] == 2 && r["side"] == "candidate")
        .unwrap();
    assert_eq!(result["outcome"], "fail");
    result["outcome"] = Value::from("pass");
    assert_eq!(doc, serde_json::from_slice::<Value>(fixed).unwrap());
    for (data, code, regressions) in [
        (original.as_slice(), 1, serde_json::json!([2])),
        (fixed.as_slice(), 0, serde_json::json!([])),
    ] {
        let report = summary(run(dir.path(), &["--check-report", "-"], data), code);
        assert_eq!(report["regressions"], regressions);
        assert_eq!(report["counts"]["cases"], 3);
        assert_eq!(report["counts"]["improved"], 1);
        assert_eq!(report["issues"], serde_json::json!([]));
    }
}
