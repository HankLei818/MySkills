//! The agent, not MySkills, owns login, model selection and transport.
//! Launch only a rediscovered binary. Never send inputs via shell or argv.
use super::{
    Finding, Packet,
    discovery::{self, Agent, Kind},
    parse,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value as V;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

mod process;
mod receipt;

const LIMIT: u64 = 2 * 1024 * 1024;

/// Validate discovery and bind approval to the installed executable without
/// starting it. Neither its path nor the user's home directory is persisted.
pub fn executable_id(agent: &Agent) -> Result<String> {
    let home = std::env::home_dir().context("未找到用户目录")?;
    if !discovery::discover(&home).contains(agent) {
        return Err(ConnectionFailure::Missing).context("本机 Agent 已变化，请重新检测");
    }
    let path = agent
        .path
        .canonicalize()
        .map_err(|_| ConnectionFailure::Missing)?;
    let meta = path.metadata().map_err(|_| ConnectionFailure::Missing)?;
    let mut h = Sha256::new();
    h.update(agent.kind.name());
    for p in [&agent.path, &path] {
        h.update([0]);
        h.update(p.as_os_str().as_encoded_bytes());
    }
    h.update(meta.len().to_le_bytes());
    h.update(
        meta.modified()
            .map_err(|_| ConnectionFailure::Missing)?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| ConnectionFailure::Missing)?
            .as_nanos()
            .to_le_bytes(),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        h.update(meta.dev().to_le_bytes());
        h.update(meta.ino().to_le_bytes());
        h.update(meta.mode().to_le_bytes());
        h.update(meta.ctime().to_le_bytes());
        h.update(meta.ctime_nsec().to_le_bytes());
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Machine-readable status for recovery actions. No provider output is retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionFailure {
    Login,
    Missing,
    Transport,
}
impl std::fmt::Display for ConnectionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Login => "登录失效",
            Self::Missing => "未检测到命令行工具",
            Self::Transport => "连接失败",
        })
    }
}
impl std::error::Error for ConnectionFailure {}

fn expired(name: &str) -> anyhow::Error {
    anyhow::Error::new(ConnectionFailure::Login).context(format!(
        "{name} 登录已失效，请在 {name} 中重新登录，再点「测试连接」。"
    ))
}

fn args(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Codex => &[
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--ignore-user-config",
            "--no-read-memories",
            "--no-subagents",
            "--sandbox",
            "read-only",
            "--web-search",
            "disabled",
            "--disable",
            "shell_tool",
            "--disable",
            "unified_exec",
            "--disable",
            "plugins",
            "--disable",
            "apps",
            "--disable",
            "hooks",
            "--color",
            "never",
            "--json",
            "-",
        ],
        // Keep the normal FreeHand runtime, including the user's global instructions and tools.
        Kind::FreeHand => &["-p", "-", "--json"],
        Kind::Pi => &[
            "--print",
            "--no-tools",
            "--no-mcp",
            "--no-extensions",
            "--no-skills",
            "--no-prompt-templates",
            "--no-context-files",
            "--no-session",
            "--no-approve",
            "--offline",
        ],
    }
}

fn extract(kind: Kind, raw: &str) -> Result<String> {
    let mut answer = String::new();
    let mut complete = false;
    if kind == Kind::Pi {
        answer = raw.trim().to_owned();
        complete = true;
    } else {
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            let event: V = serde_json::from_str(line)
                .map_err(|_| anyhow::anyhow!("无法解析 {} 输出，请检查命令行版本", kind.name()))?;
            let event_type = event["type"].as_str();
            if event_type == Some("turn.failed")
                || (event_type == Some("result") && event["status"] != "done")
            {
                check_diagnostic(kind.name(), &event["error"].to_string())?;
            }
            match (kind, event_type) {
                (Kind::FreeHand, Some("result")) => {
                    if event["status"] != "done" {
                        check_diagnostic(
                            "FreeHand",
                            event["summary"].as_str().unwrap_or_default(),
                        )?;
                    }
                    ensure!(
                        event["status"] == "done",
                        "FreeHand 任务未完成，请检查登录、模型和工具授权"
                    );
                    answer = event["summary"].as_str().unwrap_or_default().trim().into();
                    complete = true;
                }
                (Kind::Codex, Some("turn.failed")) => {
                    bail!("Codex 请求失败，请检查本机登录状态和可用额度")
                }
                (Kind::Codex, Some("turn.started")) => {
                    answer.clear();
                    complete = false;
                }
                (Kind::Codex, Some("item.started" | "item.updated" | "item.completed")) => {
                    let item = &event["item"];
                    match item["type"].as_str() {
                        Some("agent_message")
                            if event_type == Some("item.completed")
                                && (item["phase"].is_null() || item["phase"] == "final_answer") =>
                        {
                            answer = item["text"].as_str().unwrap_or_default().trim().into();
                        }
                        Some(
                            "command_execution" | "file_change" | "mcp_tool_call" | "web_search"
                            | "collab_tool_call" | "dynamic_tool_call" | "tool_call"
                            | "function_call" | "custom_tool_call",
                        ) => bail!("检测到工具调用，结果已丢弃"),
                        _ => {}
                    }
                }
                (Kind::Codex, Some("turn.completed")) => complete = true,
                _ => {}
            }
        }
    }
    ensure!(
        complete && !answer.is_empty(),
        "{} 没有返回完整答复，请检查本机登录和模型",
        kind.name()
    );
    ensure!(answer.len() <= 65536, "答复过长，请缩小范围重试");
    Ok(answer)
}

pub(crate) fn terminate(child: &mut Child) {
    // Wrappers can leave a model or tool subprocess holding an output pipe.
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id())
        && group > 1
    {
        unsafe extern "C" {
            fn killpg(group: i32, signal: i32) -> i32;
        }
        // SAFETY: command() starts this child as leader of a new process group.
        // SIGKILL targets only its descendants, even if the wrapper has exited.
        let _ = unsafe { killpg(group, 9) };
    }
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        use std::os::windows::process::CommandExt;
        let _ = Command::new(std::path::PathBuf::from(root).join("System32/taskkill.exe"))
            .creation_flags(0x08000000)
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

// Keep credentials and provider diagnostics out of the UI. Drain even long errors
// so a CLI waiting on its stderr pipe cannot block the worker.
fn check_stderr(name: &str, mut stderr: impl Read) -> Result<()> {
    let mut sample = Vec::new();
    let _ = stderr.by_ref().take(32768).read_to_end(&mut sample);
    let _ = std::io::copy(&mut stderr, &mut std::io::sink());
    check_diagnostic(name, &String::from_utf8_lossy(&sample))
}
fn check_diagnostic(name: &str, diagnostic: &str) -> Result<()> {
    let summary = diagnostic.to_ascii_lowercase();
    if [
        "invalid_grant",
        "no api key for ",
        "no api key found for ",
        "failed to refresh oauth",
        "access token expired",
        "not logged in",
        "authentication required",
        "refresh token expired",
        "refresh token has already been used",
        "unauthorized",
        "please log in",
        "login required",
        "token_expired",
        "登录已失效",
        "请重新登录",
    ]
    .iter()
    .any(|s| summary.contains(s))
    {
        return Err(expired(name));
    }
    if ["timed out", "timeout", "请求超时"]
        .iter()
        .any(|s| summary.contains(s))
    {
        return Err(ConnectionFailure::Transport)
            .with_context(|| format!("{name} 服务请求超时，请检查网络与服务状态后重试"));
    }
    Ok(())
}

fn invoke(
    agent: &Agent,
    input: &str,
    snapshot: Option<&V>,
    quick: bool,
    stop: &AtomicBool,
    timeout: Duration,
) -> Result<String> {
    execute(agent, input, snapshot, quick, stop, timeout, false).map(|(answer, _)| answer)
}

fn execute(
    agent: &Agent,
    input: &str,
    snapshot: Option<&V>,
    quick: bool,
    stop: &AtomicBool,
    timeout: Duration,
    measured: bool,
) -> Result<(String, V)> {
    use serde_json::json;
    ensure!(!stop.load(Ordering::Relaxed), "操作已取消");
    ensure!(input.len() <= 96 * 1024, "输入过长，请缩小分析范围");
    let timer = Instant::now();
    let home = std::env::home_dir().context("未找到用户目录")?;
    let executable = executable_id(agent)?;
    let mut dir = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        dir.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let temp = dir.prefix("myskills-").tempdir()?;
    if agent.kind == Kind::FreeHand
        && let Some(snapshot) = snapshot
    {
        std::fs::write(
            temp.path().join("evidence.json"),
            serde_json::to_vec(snapshot)?,
        )?;
    }
    let name = agent.kind.name();
    let mut flags = args(agent.kind).to_vec();
    if quick && agent.kind == Kind::FreeHand {
        flags.extend(["--effort", "low"]);
    }
    if measured && agent.kind == Kind::Pi {
        flags.extend(["--mode", "json"]);
    }
    let version = if measured {
        // No prompt or project files are provided to the version probe.
        let probe = tempfile::tempdir_in(temp.path())?;
        let cmd = process::command(agent, &home, probe.path(), &["--version"])?;
        let budget = (timeout.saturating_sub(timer.elapsed()) / 3).min(Duration::from_secs(3));
        let version = process::capture(cmd, name, None, stop, budget)
            .ok()
            .filter(|o| o.success)
            .and_then(|o| receipt::cli_version(agent.kind, &o.raw));
        ensure!(!stop.load(Ordering::Relaxed), "操作已取消");
        if executable_id(agent)? != executable {
            return Err(ConnectionFailure::Missing).context("本机 Agent 已变化，请重新检测");
        }
        version
    } else {
        None
    };
    let command = process::command(agent, &home, temp.path(), &flags)?;
    let output = process::capture(
        command,
        name,
        Some(input),
        stop,
        timeout.saturating_sub(timer.elapsed()),
    )?;
    let parsed = if measured {
        receipt::parse(agent.kind, &output.raw)
    } else {
        extract(agent.kind, &output.raw).map(|answer| (answer, V::Null))
    };
    if !output.success {
        // Some CLIs report authentication errors only in structured stdout.
        if let Err(e) = parsed
            && e.downcast_ref::<ConnectionFailure>().is_some()
        {
            return Err(e);
        }
        return Err(ConnectionFailure::Transport)
            .with_context(|| format!("{name} 未能完成请求，请在终端检查登录、网络和命令行版本"));
    }
    let (answer, mut data) = parsed?;
    if measured {
        let workflow = agent.kind == Kind::FreeHand;
        ensure!(
            workflow || data["toolsObserved"] != true,
            "检测到工具调用，结果已丢弃"
        );
        let environment = if workflow {
            "freehand-ordinary-v1"
        } else {
            "protocol-isolated-text-v1"
        };
        let config = json!([name, version, flags, environment]);
        data["configDigest"] = json!(format!("{:x}", Sha256::digest(config.to_string())));
        data["cliVersion"] = json!(version);
        data["environmentId"] = json!(environment);
        data["workflow"] = json!(workflow);
        data["isolated"] = json!(!workflow);
        data["started"] = json!(output.started);
        data["elapsedMs"] = json!(output.elapsed);
    }
    Ok((answer, data))
}

pub fn run_with_timeout(
    agent: &Agent,
    input: &str,
    stop: &AtomicBool,
    timeout: Duration,
) -> Result<String> {
    ensure!(
        agent.kind != Kind::FreeHand,
        "纯文本对照需要能关闭工具的 Agent"
    );
    invoke(agent, input, None, false, stop, timeout)
}

/// A batch slot is either an isolated text call or explicitly the ordinary
/// FreeHand workflow. No diagnostic or model output belongs in the receipt.
pub fn measure(
    agent: &Agent,
    input: &str,
    stop: &AtomicBool,
    timeout: Duration,
    workflow: bool,
) -> Result<(String, V)> {
    ensure!(
        workflow == (agent.kind == Kind::FreeHand),
        "FreeHand 普通工作流与隔离文本实验不能混用"
    );
    execute(agent, input, None, false, stop, timeout, true)
}

pub fn analyze(
    agent: &Agent,
    packet: &Packet,
    quick: bool,
    stop: &AtomicBool,
) -> Result<Vec<Finding>> {
    let input = format!(
        "{}\n{}",
        packet.instructions_for(agent.kind == Kind::FreeHand),
        packet.snapshot
    );
    let raw = invoke(
        agent,
        &input,
        Some(&packet.snapshot),
        quick,
        stop,
        Duration::from_secs(if agent.kind == Kind::FreeHand {
            360
        } else {
            180
        }),
    )?;
    parse(packet, &raw)
}
pub fn probe(agent: &Agent, stop: &AtomicBool) -> Result<()> {
    let reply = invoke(
        agent,
        "Reply with exactly MY_SKILLS_OK. Do not use tools.",
        None,
        false,
        stop,
        // FreeHand's ordinary invocation loads the user's tools and global instructions.
        Duration::from_secs(if agent.kind == Kind::FreeHand {
            180
        } else {
            60
        }),
    )?;
    ensure!(
        reply == "MY_SKILLS_OK",
        "{} 未按测试指令响应，请检查默认模型或全局指令",
        agent.kind.name()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_recovery_is_driven_by_diagnostics_not_model_text() {
        for (kind, raw) in [
            (
                Kind::Codex,
                r#"{"type":"turn.failed","error":{"message":"Unauthorized: private details"}}"#,
            ),
            (
                Kind::FreeHand,
                r#"{"type":"result","status":"error","error":"invalid_grant: private details"}"#,
            ),
        ] {
            let err = extract(kind, raw).unwrap_err();
            assert_eq!(
                err.downcast_ref::<ConnectionFailure>(),
                Some(&ConnectionFailure::Login)
            );
            assert!(!format!("{err:?}").contains("private details"));
        }
        assert_eq!(
            extract(
                Kind::FreeHand,
                r#"{"type":"result","status":"done","summary":"please log in"}"#
            )
            .unwrap(),
            "please log in"
        );
        assert!(
            extract(
                Kind::Codex,
                r#"{"type":"turn.failed","error":{"message":"rate limit"}}"#
            )
            .unwrap_err()
            .downcast_ref::<ConnectionFailure>()
            .is_none()
        );
    }
    #[test]
    fn private_diagnostics_only_indicate_authentication_status() {
        let login = check_stderr("Pi", &b"OAuth refresh failed: invalid_grant"[..]).unwrap_err();
        assert_eq!(
            login.downcast_ref::<ConnectionFailure>(),
            Some(&ConnectionFailure::Login)
        );
        let network = check_stderr("Pi", &b"connection timed out"[..]).unwrap_err();
        assert_eq!(
            network.downcast_ref::<ConnectionFailure>(),
            Some(&ConnectionFailure::Transport)
        );
        let input = vec![b'x'; 128 * 1024];
        let mut bytes = &input[..];
        assert!(check_stderr("Pi", &mut bytes).is_ok());
        assert!(bytes.is_empty());
    }
    #[test]
    fn native_failed_summary_never_echoes_diagnostics_or_misreads_success() {
        for (summary, kind) in [
            ("request timed out: private", ConnectionFailure::Transport),
            ("invalid_grant private", ConnectionFailure::Login),
        ] {
            let mut row = serde_json::json!({"type":"result","status":"error","summary":summary});
            let err = extract(Kind::FreeHand, &row.to_string()).unwrap_err();
            assert_eq!(err.downcast_ref::<ConnectionFailure>(), Some(&kind));
            assert!(!format!("{err:#}").contains("private"));
            row["status"] = V::from("done");
            assert_eq!(extract(Kind::FreeHand, &row.to_string()).unwrap(), summary);
        }
    }
    #[test]
    fn native_freehand_only_accepts_completed_summary() {
        let raw = r#"{"type":"session","path":"secret"}
{"type":"text","delta":"ignored"}
{"type":"tool_call","name":"read"}
{"type":"result","status":"done","summary":"answer"}"#;
        assert_eq!(extract(Kind::FreeHand, raw).unwrap(), "answer");
        assert!(extract(Kind::FreeHand, &raw.replace("done", "error")).is_err());
        assert_eq!(args(Kind::FreeHand), &["-p", "-", "--json"]);
    }
    #[test]
    fn codex_requires_final_message_and_completion() {
        let raw = r#"{"type":"item.completed","item":{"type":"agent_message","phase":"commentary","text":"wait"}}
{"type":"item.completed","item":{"type":"agent_message","phase":"final_answer","text":"answer"}}
{"type":"turn.completed"}"#;
        assert_eq!(extract(Kind::Codex, raw).unwrap(), "answer");
        for bad in [
            raw.replace("turn.completed", "turn.failed"),
            raw.replace("final_answer", "commentary"),
            raw.replace("agent_message", "command_execution"),
            raw.replace("turn.completed", "turn.started"),
        ] {
            assert!(extract(Kind::Codex, &bad).is_err());
        }
        assert_eq!(extract(Kind::Pi, " pi\n").unwrap(), "pi");
        assert!(extract(Kind::Pi, &"x".repeat(65537)).is_err());
    }
    #[test]
    fn refuses_external_commands_and_uncontrolled_trials() {
        let agent = Agent {
            kind: Kind::FreeHand,
            path: "not-an-agent".into(),
        };
        let stop = AtomicBool::new(false);
        assert!(run_with_timeout(&agent, "", &stop, Duration::ZERO).is_err());
        assert!(probe(&agent, &stop).is_err());
        stop.store(true, Ordering::Relaxed);
        assert!(
            probe(&agent, &stop)
                .unwrap_err()
                .to_string()
                .contains("取消")
        );
    }
}
