//! Re-exec the test under a disposable HOME so discovery and CLI execution
//! exercise the same trust checks as production. Never invoke an installed CLI.
#![cfg(unix)]
use anyhow::Result;
use myskills::advisor::{
    discovery::{Agent, Kind},
    local::{ConnectionFailure, executable_id, measure},
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
const LIMIT: Duration = Duration::from_secs(4);

fn stub(kind: Kind, version: &str, code: &str) -> Result<Agent> {
    let path = std::env::home_dir()
        .unwrap()
        .join(".local/bin")
        .join(kind.name().to_ascii_lowercase());
    let script = format!(
        "#!/bin/sh\nset -eu\nif [ \"$1\" = --version ]; then {version}; exit 0; fi\ntest ! -f evidence.json\ntext=$(cat)\n{code}\n"
    );
    fs::write(&path, script)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    Ok(Agent { kind, path })
}

#[test]
fn measured_cli_roundtrip() -> Result<()> {
    let Some(home) = std::env::var_os("MYSKILLS_MEASUREMENT_TEST") else {
        let root = tempfile::tempdir()?;
        let home = root.path().canonicalize()?.join("isolated-home");
        fs::create_dir_all(home.join(".local/bin"))?;
        let run = Command::new(std::env::current_exe()?)
            .args(["--exact", "measured_cli_roundtrip", "--nocapture"])
            .env("HOME", &home)
            .env("MYSKILLS_MEASUREMENT_TEST", &home)
            .output()?;
        assert!(
            run.status.success(),
            "{} {}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        return Ok(());
    };
    assert_eq!(std::env::home_dir().unwrap().as_os_str(), home);
    assert!(std::path::Path::new(&home).starts_with(std::env::temp_dir().canonicalize()?));
    let stop = AtomicBool::new(false);
    let codex = stub(
        Kind::Codex,
        "echo 'codex-cli 0.180.0-alpha.5.1'",
        r#"
case "$*" in *"--ignore-user-config"*"--disable shell_tool"*"--json -"*) ;; *) exit 11;; esac
case "$text" in firstinput|secondinput) ;; *) exit 12;; esac
echo '{"type":"thread.started","thread_id":"private-thread"}'
echo '{"type":"turn.started","model":"gpt-test"}'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"private-answer","phase":"final_answer"}}'
echo '{"type":"turn.completed","usage":{"input_tokens":12,"output_tokens":5,"cached_input_tokens":3,"cost_usd":0.002}}'
"#,
    )?;
    let digest = executable_id(&codex)?;
    assert_eq!(digest.len(), 64);
    assert!(measure(&codex, "firstinput", &stop, LIMIT, true).is_err());
    let (answer, meta) = measure(&codex, "firstinput", &stop, LIMIT, false)?;
    assert_eq!(answer, "private-answer");
    assert_eq!(meta["cliVersion"], "0.180.0-alpha.5.1");
    assert_eq!(meta["modelActual"], "gpt-test");
    assert_eq!(meta["tokens"], 17);
    assert_eq!(meta["inputTokens"], 12);
    assert_eq!(meta["outputTokens"], 5);
    assert_eq!(meta["cached"], 3);
    assert_eq!(meta["costUsd"], 0.002);
    assert_eq!(meta["toolsObserved"], false);
    assert!(meta["elapsedMs"].as_u64().is_some() && meta["started"].as_i64().unwrap() > 0);
    assert_eq!(meta["configDigest"].as_str().unwrap().len(), 64);
    for private in [
        "private-",
        "firstinput",
        "--disable",
        home.to_str().unwrap(),
    ] {
        assert!(!meta.to_string().contains(private));
    }
    let (_, again) = measure(&codex, "secondinput", &stop, LIMIT, false)?;
    assert_eq!(again["configDigest"], meta["configDigest"]);
    assert_eq!(again["environmentId"], meta["environmentId"]);
    let pi = stub(
        Kind::Pi,
        "echo 1.10.0",
        r#"
case "$*" in *"--no-tools"*"--no-mcp"*"--no-extensions"*"--no-skills"*"--no-session"*"--mode json"*) ;; *) exit 12;; esac
echo '{"type":"message_update","usage":{"input":100,"output":100}}'
echo '{"type":"message_end","message":{"role":"assistant","model":"pi-test","stopReason":"stop","content":[{"type":"thinking","thinking":"private-reasoning"},{"type":"text","text":"private-answer"}],"usage":{"input":2,"output":3,"cacheRead":5,"cacheWrite":1,"totalTokens":11,"cost":{"total":0.123}}}}'
echo '{"type":"agent_end","messages":[]}'
"#,
    )?;
    let (answer, pi_meta) = measure(&pi, "firstinput", &stop, LIMIT, false)?;
    assert_eq!(answer, "private-answer");
    assert_eq!(pi_meta["modelActual"], "pi-test");
    assert_eq!(pi_meta["tokens"], 11);
    assert_eq!(pi_meta["inputTokens"], 8);
    assert_eq!(pi_meta["cached"], 5);
    assert_eq!(pi_meta["environmentId"], meta["environmentId"]);
    assert_ne!(pi_meta["configDigest"], meta["configDigest"]);
    assert!(!pi_meta.to_string().contains("private-"));
    let freehand = stub(
        Kind::FreeHand,
        "echo 'freehand 0.1.6'",
        r#"
test "$*" = "-p - --json"
echo '{"type":"session","path":"/private/session","version":"0.1.6"}'
echo '{"type":"tool_start","args":{"text":"private-tool"}}'
echo '{"type":"result","status":"done","summary":"please log in","session":"private-session","model":"freehand-test","usage":{"input_tokens":18,"output_tokens":7,"cached_tokens":4,"tool_calls":1}}'
"#,
    )?;
    assert!(measure(&freehand, "hello", &stop, LIMIT, false).is_err());
    let (answer, workflow) = measure(&freehand, "hello", &stop, LIMIT, true)?;
    assert_eq!(answer, "please log in");
    assert_eq!(workflow["modelActual"], "freehand-test");
    assert_eq!(workflow["tokens"], 25);
    assert_eq!(workflow["toolsObserved"], true);
    assert_eq!(workflow["isolated"], false);
    assert_ne!(workflow["environmentId"], meta["environmentId"]);
    assert!(!workflow.to_string().contains("private-"));
    let codex = stub(
        Kind::Codex,
        "echo 'secret version message 42.44.55'",
        r#"
echo '{"type":"turn.started","model":"sk-private-secret-id-12345"}'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"output_tokens=888"}}'
echo '{"type":"turn.completed"}'
"#,
    )?;
    assert_ne!(digest, executable_id(&codex)?);
    let (_, unknown) = measure(&codex, "firstinput", &stop, LIMIT, false)?;
    for key in [
        "cliVersion",
        "modelActual",
        "tokens",
        "inputTokens",
        "outputTokens",
        "cached",
        "costUsd",
    ] {
        assert_eq!(
            unknown.get(key),
            Some(&serde_json::Value::Null),
            "missing {key}"
        );
    }
    let tool = stub(
        Kind::Codex,
        "echo 1.0.0",
        r#"
echo '{"type":"item.started","item":{"type":"command_execution"}}'
echo '{"type":"item.completed","item":{"type":"agent_message","text":"ignored"}}'
echo '{"type":"turn.completed"}'
"#,
    )?;
    assert!(
        measure(&tool, "firstinput", &stop, LIMIT, false)
            .unwrap_err()
            .to_string()
            .contains("工具")
    );
    let failed = stub(
        Kind::Pi,
        "echo 1.2.0",
        r#"
echo '{"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"invalid_grant private-detail"}}'
echo '{"type":"agent_end","messages":[]}'
"#,
    )?;
    let error = measure(&failed, "firstinput", &stop, LIMIT, false).unwrap_err();
    assert_eq!(
        error.downcast_ref::<ConnectionFailure>(),
        Some(&ConnectionFailure::Login)
    );
    assert!(!format!("{error:#}").contains("private-detail"));
    let denied = stub(
        Kind::Pi,
        "echo 1.10.0",
        "echo 'No API key for test/provider private-detail' >&2; exit 1",
    )?;
    let error = measure(&denied, "firstinput", &stop, LIMIT, false).unwrap_err();
    assert_eq!(
        error.downcast_ref::<ConnectionFailure>(),
        Some(&ConnectionFailure::Login)
    );
    assert!(!format!("{error:#}").contains("private-detail"));
    let timeout = stub(
        Kind::Codex,
        "echo 1.0.0",
        r#"echo '{"type":"turn.failed","error":{"message":"request timed out private-detail"}}'; exit 1"#,
    )?;
    let error = measure(&timeout, "firstinput", &stop, LIMIT, false).unwrap_err();
    assert!(error.to_string().contains("超时"));
    assert!(!format!("{error:#}").contains("private-detail"));
    let replaced = stub(
        Kind::Codex,
        "echo 1.0.0; chmod 755 \"$0\"",
        "touch \"$HOME/sent\"; exit 1",
    )?;
    let err = measure(&replaced, "firstinput", &stop, LIMIT, false).unwrap_err();
    assert_eq!(
        err.downcast_ref::<ConnectionFailure>(),
        Some(&ConnectionFailure::Missing)
    );
    assert!(!std::path::Path::new(&home).join("sent").exists());
    // The wrapper has exited, but the grandchild still holds the output pipes.
    let slow = stub(Kind::Codex, "echo 1.0.0", "sleep 8 & exit 0")?;
    let start = Instant::now();
    let error = measure(
        &slow,
        "firstinput",
        &stop,
        Duration::from_millis(250),
        false,
    )
    .unwrap_err();
    assert_eq!(
        error.downcast_ref::<ConnectionFailure>(),
        Some(&ConnectionFailure::Transport)
    );
    assert!(error.to_string().contains("超时") && start.elapsed() < Duration::from_secs(3));
    let slow = stub(Kind::Codex, "sleep 8", "exit 88")?;
    let start = Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(120));
            stop.store(true, Ordering::Relaxed);
        });
        let error = measure(&slow, "firstinput", &stop, LIMIT, false).unwrap_err();
        assert!(error.to_string().contains("取消") || error.to_string().contains("停止"));
    });
    assert!(start.elapsed() < Duration::from_secs(3));
    Ok(())
}
