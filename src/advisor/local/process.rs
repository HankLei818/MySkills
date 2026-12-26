//! One bounded subprocess runner for the optional version query and the single
//! approved call. All three pipes are drained concurrently. A wrapper exiting
//! first must not leave us blocked on an inherited output descriptor.
use super::*;
use std::path::Path;

pub(super) struct Output {
    pub raw: String,
    pub success: bool,
    pub started: i64,
    pub elapsed: u64,
}

pub(super) fn command(agent: &Agent, home: &Path, dir: &Path, flags: &[&str]) -> Result<Command> {
    let mut cmd = Command::new(&agent.path);
    cmd.args(flags)
        .current_dir(dir)
        .env("PATH", discovery::child_path(home)?)
        .env("PWD", dir)
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    Ok(cmd)
}

pub(super) fn capture(
    mut cmd: Command,
    name: &'static str,
    input: Option<&str>,
    stop: &AtomicBool,
    timeout: Duration,
) -> Result<Output> {
    ensure!(!stop.load(Ordering::Relaxed), "操作已取消");
    if timeout.is_zero() {
        return Err(ConnectionFailure::Transport).context("请求超时，未发送内容");
    }
    let limit = if input.is_some() { LIMIT } else { 4096 };
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let start = Instant::now();
    let started = crate::store::now();
    let mut child = cmd
        .spawn()
        .map_err(|_| ConnectionFailure::Missing)
        .with_context(|| format!("无法启动 {name}，请重新检测"))?;
    if stop.load(Ordering::Relaxed) || start.elapsed() >= timeout {
        terminate(&mut child);
        ensure!(!stop.load(Ordering::Relaxed), "操作已取消");
        return Err(ConnectionFailure::Transport).context("启动超时，未发送内容");
    }
    let stderr = child.stderr.take().unwrap();
    let (err_tx, err_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = err_tx.send(check_stderr(name, stderr));
    });
    let mut stdout = child.stdout.take().unwrap().take(limit + 1);
    let (tx, rx) = mpsc::channel();
    let writer = input.map(|input| {
        let mut stdin = child.stdin.take().unwrap();
        let prompt = input.to_owned();
        thread::spawn(move || stdin.write_all(prompt.as_bytes()))
    });
    thread::spawn(move || {
        let mut raw = Vec::new();
        let result = stdout.read_to_end(&mut raw).map(|_| raw);
        let _ = tx.send(result);
    });
    let mut output = None;
    let mut status = None;
    let mut diagnostics = None;
    let (exit, bytes) = loop {
        if stop.load(Ordering::Relaxed) || start.elapsed() >= timeout {
            terminate(&mut child);
            ensure!(
                !stop.load(Ordering::Relaxed),
                "已停止，已发送的内容无法撤回"
            );
            return Err(ConnectionFailure::Transport)
                .with_context(|| format!("{name} 响应超时，请检查登录和网络后再试"));
        }
        if output.is_none()
            && let Ok(data) = rx.try_recv()
        {
            if data.as_ref().is_ok_and(|raw| raw.len() as u64 > limit) {
                terminate(&mut child);
                bail!("{name} 输出过大，请缩小范围重试");
            }
            output = Some(data);
        }
        if diagnostics.is_none() {
            diagnostics = err_rx.try_recv().ok();
        }
        if status.is_none() {
            match child.try_wait() {
                Ok(value) => status = value,
                Err(e) => {
                    terminate(&mut child);
                    return Err(e.into());
                }
            }
        }
        if let Some(exit) = status
            && diagnostics.is_some()
            && (!exit.success() || writer.as_ref().is_none_or(|w| w.is_finished()))
            && let Some(bytes) = output.take()
        {
            break (exit, bytes?);
        }
        thread::sleep(
            timeout
                .saturating_sub(start.elapsed())
                .min(Duration::from_millis(15)),
        );
    };
    if exit.success() {
        ensure!(
            writer.is_none_or(|w| w.join().is_ok_and(|r| r.is_ok())),
            "未能完整发送请求"
        );
    }
    if !exit.success()
        && let Some(diagnostic) = diagnostics
    {
        diagnostic?;
    }
    ensure!(!stop.load(Ordering::Relaxed), "操作已取消");
    let raw = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("Agent 返回了无效文本"))?;
    Ok(Output {
        raw,
        success: exit.success(),
        started,
        elapsed: start.elapsed().as_millis() as u64,
    })
}
