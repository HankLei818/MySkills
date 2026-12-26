//! Only anonymous HTTPS passes this boundary. Local filtering and matching
//! never enter this module. The branch and repository are the only inputs.
use super::*;

fn command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear();
    // Keep system executables and trust roots, never credentials, proxies,
    // extra HTTP headers, client keys, Git config or user-selected helpers.
    for name in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "PATHEXT",
        "TMP",
        "TEMP",
        "TMPDIR",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "GIT_SSL_CAINFO",
        "GIT_SSL_CAPATH",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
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
    cmd.current_dir(cwd)
        .env("HOME", cwd)
        .env("USERPROFILE", cwd)
        .env("XDG_CONFIG_HOME", cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", cwd.join("no-user-config"))
        .env(
            "GIT_ALLOW_PROTOCOL",
            if cfg!(test) { "file" } else { "https" },
        )
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .args([
            "-c",
            "credential.helper=",
            "-c",
            "core.askPass=",
            "-c",
            "http.extraHeader=",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "http.followRedirects=false",
            "-c",
            "http.sslVerify=true",
            "-c",
            "fetch.fsckObjects=true",
            "-c",
            "fetch.recurseSubmodules=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "core.fsmonitor=false",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn transfer(cwd: &Path, args: &[&str], stop: &AtomicBool) -> Result<String> {
    active(stop)?;
    #[cfg(test)]
    let (url, local) = super::super::fixtures::route(args)?.context("只允许本地模拟仓库")?;
    #[cfg(test)]
    let args = args
        .iter()
        .map(|v| if *v == url { local.as_str() } else { *v })
        .collect::<Vec<_>>();
    let mut output = tempfile::tempfile()?;
    let mut cmd = command(cwd);
    let mut child = cmd
        .stdout(output.try_clone()?)
        .args(args)
        .spawn()
        .context("未找到 Git，请先检查本机安装")?;
    let start = Instant::now();
    let mut last_size = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                ensure!(
                    status.success(),
                    "读取公开仓库失败。请检查网络、地址及分支，私有仓库请改用备份同步。"
                );
                break;
            }
            Err(_) => {
                crate::advisor::local::terminate(&mut child);
                bail!("仓库读取中断，请重试");
            }
            Ok(None) => {}
        }
        let large = last_size.elapsed() >= Duration::from_millis(200) && {
            last_size = Instant::now();
            !within_limit(cwd)
        };
        if stop.load(Ordering::Relaxed) || large || start.elapsed() > Duration::from_secs(60) {
            crate::advisor::local::terminate(&mut child);
            active(stop)?;
            ensure!(!large, "仓库超过 128 MiB 或对象过多，请选择较小的来源");
            bail!("公开仓库读取超时，已停止。可继续使用本机推荐");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    active(stop)?;
    ensure!(
        within_limit(cwd) && output.metadata()?.len() <= 4096,
        "仓库过大或分支返回异常"
    );
    output.rewind()?;
    let mut out = String::new();
    output.read_to_string(&mut out)?;
    Ok(out)
}
fn within_limit(cwd: &Path) -> bool {
    let mut bytes = 0u64;
    for (i, item) in WalkDir::new(cwd.join("objects"))
        .follow_links(false)
        .into_iter()
        .enumerate()
    {
        let Ok(item) = item else { return false };
        let Ok(meta) = item.metadata() else {
            return false;
        };
        bytes = bytes.saturating_add(meta.len());
        if i > 20000 || bytes > 128 * 1024 * 1024 {
            return false;
        }
    }
    true
}
pub(super) fn head(cwd: &Path, source: &Source, stop: &AtomicBool) -> Result<String> {
    verify_destination(cwd, &source.repo, false)?;
    let reference = format!("refs/heads/{}", source.branch());
    let result = transfer(
        cwd,
        &["ls-remote", "--refs", source.url(), &reference],
        stop,
    )?;
    let (oid, name) = result
        .trim_end()
        .split_once('\t')
        .context("未找到指定公开分支")?;
    ensure!(
        name == reference && oid.len() == 40 && oid.bytes().all(|c| c.is_ascii_hexdigit()),
        "远端分支身份异常"
    );
    Ok(oid.to_owned())
}
pub(super) fn read(cwd: &Path, source: &Source, stop: &AtomicBool) -> Result<String> {
    active(stop)?;
    git(cwd, &["init", "--bare", "--template="])?;
    let oid = head(cwd, source, stop)?;
    transfer(
        cwd,
        &[
            "fetch",
            "--quiet",
            "--no-tags",
            "--depth=1",
            "--no-recurse-submodules",
            "--no-auto-maintenance",
            source.url(),
            &format!("refs/heads/{}", source.branch()),
        ],
        stop,
    )?;
    ensure!(
        git(cwd, &["rev-parse", "FETCH_HEAD"])? == oid,
        "读取时分支已更新，请重新查询"
    );
    Ok(oid)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn community_does_not_inherit_user_credentials_or_follow_redirects() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let cmd = command(tmp.path());
        let args = cmd
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        for option in [
            "http.followRedirects=false",
            "credential.helper=",
            "http.extraHeader=",
            "core.askPass=",
            "http.sslVerify=true",
        ] {
            assert!(args.iter().any(|arg| arg == option));
        }
        let vars = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                v.map(|value| (k.to_string_lossy().into_owned(), value.to_owned()))
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(vars["HOME"], tmp.path().as_os_str());
        assert_eq!(vars["GIT_CONFIG_NOSYSTEM"], "1");
        assert_eq!(vars["GIT_ALLOW_PROTOCOL"], "file");
        assert_eq!(vars["GIT_TERMINAL_PROMPT"], "0");
        for key in [
            "GH_TOKEN",
            "GITLAB_TOKEN",
            "GIT_ASKPASS",
            "HTTP_PROXY",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CURL_VERBOSE",
        ] {
            assert!(!vars.contains_key(key));
        }
        Ok(())
    }
}
