//! Explicit manual Git snapshots. No checkout, user index, shell or deployment.
use crate::catalog::linked;
use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::Utc;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{Read, Seek, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use walkdir::WalkDir;
pub mod community;
pub(crate) mod coverage;
#[cfg(test)]
pub(crate) mod fixtures;
mod merge;
pub mod migration;
mod portable;
mod restore;
pub mod upstream;
pub use portable::inspect_manifest;
pub(crate) use portable::valid_slug as valid_draft_name;

const LIMIT: usize = 2 * 1024 * 1024;
const MANIFEST: &str = ".myskills/manifest.json";
type Files = BTreeMap<String, (String, Vec<u8>)>;
type Tree = BTreeMap<String, (String, String)>;
type Entries = BTreeMap<String, (String, String)>;
type Packs = BTreeMap<String, Entries>;
// Explicit conflict choices are scoped to this exact pair of verified package fingerprints.
type PreferLocal = BTreeMap<String, (String, String)>;
struct Pending {
    since: Instant,
    repo: String,
    ids: Vec<String>,
    prefer_local: PreferLocal,
    keep_both: PreferLocal,
    connection: String,
    hash: String,
}
static PLANS: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);
static SEG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}$").unwrap());
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?i)(?:-----BEGIN [A-Z ]*PRIVATE KEY|(?:gh[pousr]_|github_pat_|glpat-|sk-|xox[baprs]-)[\w-]{12,}",
    r"|AKIA[A-Z0-9]{16}|(?:/Users/|/home/|/root/|/Volumes/|/private/var/folders/|[A-Z]:\\Users\\)\S+|https?://[^\s/]+@",
    r#"|(?:password|passwd|secret|api[_-]?key|(?:access[_-]?)?token|authorization)["']?\s*[:=]\s*[^\s]{5,}"#,
    r"|bearer\s+\S{8,}|^version https://git-lfs.github.com/spec/v1)"
)).unwrap()
});
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
/// The local connection and its verified platform identity must travel together.
pub fn binding(r: &Value) -> String {
    let identity = [
        "id",
        "provider",
        "host",
        "name",
        "url",
        "platformId",
        "private",
        "branch",
        "path",
    ]
    .map(|k| &r[k]);
    sha(&serde_json::to_vec(&identity).expect("JSON connection"))
}
pub fn rehearsed(r: &Value) -> bool {
    let restored = field(r, "restoredHead");
    r["lastRestore"].as_u64().is_some_and(|t| t > 0)
        && restored.len() == 40
        && restored.bytes().all(|b| b.is_ascii_hexdigit())
        && r["restoreBinding"] == binding(r)
}
fn check_automatic(r: &Value, body: &Value) -> Result<()> {
    if let Some(expected) = body.get("expectedBinding") {
        ensure!(
            expected == &binding(r)
                && r["private"] == true
                && r["platformId"].is_u64()
                && rehearsed(r)
                && !r["metadata"].as_bool().unwrap_or(false)
                && r["mode"] != "pull"
                && body["preferLocal"].is_null()
                && body["keepBoth"].is_null(),
            "备份连接、隐私或演练状态已改变，请重新确认计划"
        );
    }
    Ok(())
}
fn nonce() -> Result<String> {
    let file = tempfile::Builder::new().rand_bytes(32).tempfile()?;
    Ok(sha(file
        .path()
        .file_name()
        .context("缺少随机标识")?
        .as_encoded_bytes())[..32]
        .to_owned())
}
fn run(dir: &Path, program: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    #[cfg(test)]
    if program != "git" {
        return fixtures::api(program, args);
    }
    #[cfg(test)]
    let route = fixtures::route(args)?;
    #[cfg(test)]
    let routed = route.as_ref().map(|(url, local)| {
        args.iter()
            .map(|v| if *v == url { local.as_str() } else { *v })
            .collect::<Vec<_>>()
    });
    #[cfg(test)]
    let args = routed.as_deref().unwrap_or(args);
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
            cmd.env_remove(k);
        }
    }
    #[cfg(test)]
    let protocols = {
        ensure!(program == "git", "离线测试禁止访问平台 CLI");
        cmd.env("GIT_CONFIG_NOSYSTEM", "1").env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        );
        "file"
    };
    #[cfg(not(test))]
    let protocols = "https:ssh";
    let mut output = tempfile::tempfile()?;
    let mut source = tempfile::tempfile()?;
    source.write_all(input)?;
    source.rewind()?;
    let mut child = cmd
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=yes",
        )
        .env("GH_PROMPT_DISABLED", "1")
        .env("GITLAB_PROMPT_DISABLED", "1")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env("GIT_ALLOW_PROTOCOL", protocols)
        .args(args)
        .stdin(source)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("无法启动 {program}，请检查安装与 PATH"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "操作未确认，请检查仓库地址、网络、授权或分支保护，再重新预览"
            );
            break;
        }
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("操作超时，请核对远端后再继续")
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    ensure!(
        output.metadata()?.len() <= 32 * 1024 * 1024,
        "命令输出超过限制"
    );
    output.rewind()?;
    let mut buf = Vec::new();
    output.read_to_end(&mut buf)?;
    Ok(buf)
}
fn git_raw(cwd: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut all = vec![
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "fetch.recurseSubmodules=false",
        "-c",
        "push.followTags=false",
        "-c",
        "http.followRedirects=false",
        "-c",
        "user.name=MySkills",
        "-c",
        "user.email=myskills@localhost",
    ];
    all.extend_from_slice(args);
    run(cwd, "git", &all, input)
}
fn git(cwd: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git_raw(cwd, args, &[])?)?
        .trim_end_matches(['\n', '\r'])
        .to_owned())
}
fn valid_segment(s: &str) -> bool {
    SEG.is_match(s) && !s.contains("..") && !s.ends_with(['.', ' ']) && !s.ends_with(".lock")
}
fn target(url: &str) -> Result<Value> {
    #[cfg(test)]
    if Path::new(url).is_absolute() {
        return Ok(json!({"host":"test.invalid","name":"test/repo","url":url,"provider":"GitHub"}));
    }
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|p| p.split_once('/'))
        .or_else(|| url.strip_prefix("git@").and_then(|p| p.split_once(':')))
        .context("请输入不含令牌的 HTTPS 或 git@主机:所有者/仓库 地址")?;
    let path = path.strip_suffix(".git").unwrap_or(path);
    ensure!(
        host.contains('.')
            && host.split('.').all(|s| !s.is_empty()
                && !s.starts_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            && path.contains('/')
            && path.split('/').all(valid_segment),
        "仓库地址或所有者不合法"
    );
    let host = host.to_ascii_lowercase();
    Ok(
        json!({"provider":if host=="github.com"{"GitHub"}else{"GitLab"},"name":path,"host":host,"url":url}),
    )
}
fn cli(root: &Path, provider: &str, endpoint: &str, extra: &[&str]) -> Result<Value> {
    let (program, host) = match provider {
        "GitHub" => ("gh", "github.com"),
        "GitLab" => ("glab", "gitlab.com"),
        _ => bail!("请选择 GitHub 或 GitLab"),
    };
    let mut args = vec!["api", "--hostname", host, endpoint];
    args.extend_from_slice(extra);
    let response = run(root, program, &args, &[])
        .with_context(|| format!("请核对 {program} 登录和权限，如已申请建仓请先到平台检查结果"))?;
    Ok(serde_json::from_slice(&response)?)
}
fn identity(root: &Path, provider: &str) -> Result<String> {
    let info = cli(root, provider, "user", &[])?;
    let name = field(
        &info,
        if provider == "GitHub" {
            "login"
        } else {
            "username"
        },
    );
    ensure!(valid_segment(name), "账号无法核验");
    Ok(name.to_owned())
}
fn metadata(root: &Path, r: &Value) -> Result<Value> {
    if !matches!(field(r, "host"), "github.com" | "gitlab.com") {
        return Ok(json!({}));
    }
    let gh = r["provider"] == "GitHub";
    let name = field(r, "name");
    let endpoint = if gh {
        format!("repos/{name}")
    } else {
        format!("projects/{}", name.replace('/', "%2F"))
    };
    let info = match cli(root, field(r, "provider"), &endpoint, &[]) {
        Ok(v) => v,
        Err(_) if r["platformId"].is_null() => return Ok(json!({})),
        Err(_) => bail!("暂时无法核验仓库身份或可见性，请检查平台 CLI 登录"),
    };
    ensure!(
        field(
            &info,
            if gh {
                "full_name"
            } else {
                "path_with_namespace"
            }
        )
        .eq_ignore_ascii_case(name)
            && info["id"].is_u64(),
        "仓库归属不符"
    );
    let private = if gh {
        info["private"].as_bool().context("未确认可见性")?
    } else {
        info["visibility"] == "private"
    };
    ensure!(
        r["platformId"].is_null() || (r["platformId"] == info["id"] && r["private"] == private),
        "仓库身份或可见性改变，已停止"
    );
    Ok(json!({"platformId":info["id"],"private":private}))
}
fn create(root: &Path, b: &Value) -> Result<Value> {
    let name = field(b, "name");
    let provider = field(b, "provider");
    ensure!(
        b["confirm"] == true && valid_segment(name) && !name.ends_with(".git"),
        "请核对仓库名并确认新建私库"
    );
    let login = identity(root, provider)?;
    ensure!(login == field(b, "login"), "登录身份已变，请重新核对");
    let gh = provider == "GitHub";
    let host = if gh { "github.com" } else { "gitlab.com" };
    let mut r = target(&format!("https://{host}/{login}/{name}.git"))?;
    let n = format!("name={name}");
    let path = format!("path={name}");
    let result = if gh {
        cli(
            root,
            provider,
            "user/repos",
            &["-X", "POST", "-f", &n, "-F", "private=true"],
        )?
    } else {
        cli(
            root,
            provider,
            "projects",
            &[
                "-X",
                "POST",
                "-f",
                &n,
                "-f",
                &path,
                "-f",
                "visibility=private",
            ],
        )?
    };
    ensure!(result["id"].is_u64(), "请到平台核对建仓回执");
    r["platformId"] = result["id"].clone();
    r["private"] = json!(true);
    metadata(root, &r)?;
    Ok(r)
}
fn excluded(path: &str) -> bool {
    path.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        || SECRET.is_match(path)
        || path.chars().any(char::is_control)
        || path.split('/').any(|s| {
            let s = s.to_ascii_lowercase();
            let stem = s.split('.').next().unwrap_or_default().trim_end();
            s.is_empty()
                || s.starts_with('.')
                || s.ends_with([' ', '.'])
                || matches!(
                    stem,
                    "con"
                        | "conin$"
                        | "conout$"
                        | "prn"
                        | "aux"
                        | "nul"
                        | "credentials"
                        | "credential"
                        | "password"
                        | "passwords"
                        | "passwd"
                        | "api_key"
                        | "api-key"
                        | "client_secret"
                        | "secret"
                        | "secrets"
                        | "tokens"
                        | "token"
                        | "node_modules"
                        | "__pycache__"
                        | "venv"
                        | "cache"
                        | "logs"
                        | "sessions"
                        | "history"
                        | "id_rsa"
                        | "id_ed25519"
                )
                || stem
                    .strip_prefix("com")
                    .or_else(|| stem.strip_prefix("lpt"))
                    .is_some_and(|n| {
                        (n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
                            || matches!(n, "¹" | "²" | "³")
                    })
                || s.starts_with("config.local")
                || matches!(
                    s.rsplit('.').next(),
                    Some(
                        "pem"
                            | "p12"
                            | "env"
                            | "key"
                            | "log"
                            | "jsonl"
                            | "db"
                            | "sqlite"
                            | "sqlite3"
                            | "pyc"
                            | "pfx"
                            | "kdbx"
                    )
                )
        })
}
fn owned_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    ensure!(
        !linked(path)? && path.is_dir(),
        "数据目录不可为链接或目录联接"
    );
    Ok(())
}
fn exclusion(blob: &[u8]) -> Option<&'static str> {
    if blob.len() > LIMIT {
        Some("large")
    } else if blob.starts_with(b"version https://git-lfs.github.com/spec/v1") {
        Some("lfs")
    } else {
        match std::str::from_utf8(blob) {
            Ok(text) if !blob.contains(&0) => SECRET.is_match(text).then_some("private"),
            _ => Some("binary"),
        }
    }
}
fn sensitive(blob: &[u8]) -> bool {
    exclusion(blob).is_some()
}
fn snapshot(root: &Path) -> Result<(Files, coverage::Exclusions)> {
    let mut files = Files::new();
    let mut skipped = coverage::Exclusions::default();
    let mut total = 0;
    let mut walk = WalkDir::new(root)
        .min_depth(1)
        .sort_by_file_name()
        .follow_links(false)
        .into_iter();
    while let Some(entry) = walk.next() {
        let e = entry.context("技能文件不可读")?;
        let path = e.path();
        let rel = path
            .strip_prefix(root)?
            .components()
            .map(|c| c.as_os_str().to_str().context("文件名非 UTF-8"))
            .collect::<Result<Vec<_>>>()?
            .join("/");
        ensure!(files.len() + skipped.paths.len() < 2000, "单包文件过多");
        if excluded(&rel)
            || e.path_is_symlink()
            || linked(path)?
            || path.canonicalize()? != path
            || (e.file_type().is_dir() && path.join(".git").exists())
        {
            if e.file_type().is_dir() {
                walk.skip_current_dir()
            }
            skipped.skip(&rel, if excluded(&rel) { "path" } else { "link" });
            continue;
        }
        if e.file_type().is_dir() {
            continue;
        }
        if !e.file_type().is_file() || e.metadata()?.len() > LIMIT as u64 {
            skipped.skip(
                &rel,
                if e.file_type().is_file() {
                    "large"
                } else {
                    "special"
                },
            );
            continue;
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)?;
        if let Some(reason) = exclusion(&bytes) {
            skipped.skip(&rel, reason);
            continue;
        }
        if rel == "SKILL.md" && bytes.trim_ascii().is_empty() {
            skipped.skip(&rel, "empty");
            continue;
        }
        total += bytes.len();
        ensure!(total <= 10 * LIMIT, "单包超过 20 MiB");
        #[cfg(unix)]
        let exec = {
            use std::os::unix::fs::PermissionsExt;
            e.metadata()?.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let exec = false;
        files.insert(
            rel,
            (if exec { "100755" } else { "100644" }.to_owned(), bytes),
        );
    }
    Ok((files, skipped))
}
// Both insteadOf and pushInsteadOf can silently retarget an explicit URL. Query
// Git's resolved addresses in the app's private bare repository before transfer.
fn verify_destination(cwd: &Path, r: &Value, push: bool) -> Result<()> {
    let url = field(r, "url");
    let parsed = target(url)?;
    ensure!(
        ["host", "name", "provider"]
            .iter()
            .all(|k| r[k] == parsed[k]),
        "仓库地址与绑定身份不一致"
    );
    ensure!(
        git(cwd, &["rev-parse", "--is-bare-repository"])? == "true",
        "仓库缓存无效"
    );
    if !git(cwd, &["remote"])?.lines().any(|n| n == "myskills") {
        git(cwd, &["remote", "add", "myskills", url])?;
    }
    let args = if push {
        &["remote", "get-url", "--push", "--all", "myskills"][..]
    } else {
        &["remote", "get-url", "--all", "myskills"][..]
    };
    ensure!(
        git(cwd, args)? == url,
        "Git 配置改写了仓库地址，请核对远端后重新绑定"
    );
    Ok(())
}
// An API login alone does not configure Git. Keep the provider helper
// local to this one transfer and never pass a token through argv or config.
fn use_github_login(r: &Value) -> bool {
    r["provider"] == "GitHub"
        && r["host"] == "github.com"
        && r["platformId"].is_u64()
        && r["private"] == true
        && field(r, "url").starts_with("https://github.com/")
}
fn transfer_git(cwd: &Path, r: &Value, args: &[&str]) -> Result<String> {
    if !use_github_login(r) {
        return git(cwd, args);
    }
    let mut scoped = vec![
        "-c",
        "credential.https://github.com.helper=",
        "-c",
        "credential.https://github.com.helper=!gh auth git-credential",
    ];
    scoped.extend_from_slice(args);
    git(cwd, &scoped)
}
#[test]
fn gh_helper_is_limited_to_verified_private_https_transfers() {
    let v = json!({"provider":"GitHub","host":"github.com","platformId":42,"private":true,"url":"https://github.com/tester/skills.git"});
    assert!(use_github_login(&v));
    for (k, bad) in [
        ("url", json!("https://github.com.example.com/tester/skills")),
        ("private", json!(false)),
        ("url", json!("git@github.com:tester/skills")),
        ("platformId", Value::Null),
        ("host", json!("gitlab.com")),
    ] {
        let mut copy = v.clone();
        copy[k] = bad;
        assert!(!use_github_login(&copy));
    }
}

fn head(cwd: &Path, r: &Value) -> Result<String> {
    verify_destination(cwd, r, false)?;
    let branch = format!("refs/heads/{}", field(r, "branch"));
    let out = transfer_git(cwd, r, &["ls-remote", "--refs", field(r, "url"), &branch])?;
    if out.is_empty() {
        return Ok(String::new());
    }
    let (hash, name) = out.split_once('\t').context("远端分支格式异常")?;
    ensure!(
        name == branch && hash.len() == 40 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
        "无法识别目标分支"
    );
    Ok(hash.to_owned())
}
fn fetch(cwd: &Path, r: &Value) -> Result<String> {
    let oid = head(cwd, r)?;
    if !oid.is_empty() {
        let branch = format!("refs/heads/{}", field(r, "branch"));
        transfer_git(
            cwd,
            r,
            &[
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                field(r, "url"),
                &branch,
            ],
        )?;
        ensure!(
            git(cwd, &["rev-parse", "FETCH_HEAD"])? == oid,
            "远端变化，请重新检查"
        );
        git(cwd, &["update-ref", "refs/myskills/latest", &oid])?;
    }
    Ok(oid)
}
fn blob(cwd: &Path, oid: &str) -> Result<Vec<u8>> {
    ensure!(
        git(cwd, &["cat-file", "-s", oid])?.parse::<usize>()? <= LIMIT,
        "远端文件超过 2 MiB"
    );
    git_raw(cwd, &["cat-file", "blob", oid], &[])
}
fn remote(cwd: &Path, r: &Value, oid: &str) -> Result<(Packs, Tree, Value, Value)> {
    let mut tree = Tree::new();
    if oid.is_empty() {
        return Ok((Packs::new(), tree, json!({}), json!({})));
    }
    let prefix = format!("{}/", field(r, "path"));
    let raw = git_raw(cwd, &["ls-tree", "-rz", oid, "--", field(r, "path")], &[])?;
    for line in std::str::from_utf8(&raw)?.split_terminator('\0') {
        let (meta, path) = line.split_once('\t').context("远端树格式异常")?;
        let path = path.strip_prefix(&prefix).context("目标被同名文件占用")?;
        let mut it = meta.split_whitespace();
        let mode = it.next().context("缺少文件类型")?;
        let obj = it.nth(1).context("缺少对象编号")?;
        tree.insert(path.to_owned(), (mode.to_owned(), obj.to_owned()));
    }
    let Some((mode, obj)) = tree.get(MANIFEST) else {
        return Ok((Packs::new(), tree, json!({}), json!({})));
    };
    ensure!(mode == "100644", "清单文件类型异常");
    let mut doc = inspect_manifest(&blob(cwd, obj)?)?;
    let packs: Packs = serde_json::from_value(doc["skills"].take())?;
    Ok((packs, tree, doc["coverage"].take(), doc["packages"].take()))
}
fn read_pack(cwd: &Path, tree: &Tree, key: &str, entry: &Entries) -> Result<Files> {
    let prefix = format!("skills/{key}/");
    ensure!(
        !tree.contains_key("skills")
            && !tree.contains_key(&format!("skills/{key}"))
            && tree
                .range(prefix.clone()..)
                .take_while(|(p, _)| p.starts_with(&prefix))
                .count()
                == entry.len(),
        "目录被占用或清单不一致"
    );
    let mut files = Files::new();
    if entry.is_empty() {
        return Ok(files);
    }
    let mut batch = String::new();
    let mut objects = Vec::new();
    for (name, (mode, digest)) in entry {
        let (actual, obj) = tree
            .get(&format!("{prefix}{name}"))
            .context("远端文件缺失")?;
        ensure!(mode == actual, "远端权限或类型已修改");
        batch.push_str(obj);
        batch.push('\n');
        objects.push((name, mode, digest, obj));
    }
    // Check sizes before asking Git for the bytes. Two processes per package
    // regardless of file count, with complete object and length verification.
    let sizes = git_raw(cwd, &["cat-file", "--batch-check"], batch.as_bytes())?;
    let mut lengths = Vec::new();
    let mut total = 0usize;
    for ((_, _, _, oid), line) in objects.iter().zip(std::str::from_utf8(&sizes)?.lines()) {
        let size = line
            .strip_prefix(&format!("{oid} blob "))
            .context("远端对象身份不符")?
            .parse::<usize>()?;
        ensure!(
            size <= LIMIT && total + size <= 10 * LIMIT,
            "远端文件或包超过大小限制"
        );
        total += size;
        lengths.push(size);
    }
    ensure!(objects.len() == lengths.len(), "远端对象缺失");
    let raw = git_raw(cwd, &["cat-file", "--batch"], batch.as_bytes())?;
    let mut rest = raw.as_slice();
    for ((name, mode, digest, oid), size) in objects.into_iter().zip(lengths) {
        rest = rest
            .strip_prefix(format!("{oid} blob {size}\n").as_bytes())
            .context("对象身份不符")?;
        ensure!(rest.get(size) == Some(&b'\n'), "远端文件不完整");
        let bytes = &rest[..size];
        ensure!(
            !sensitive(bytes)
                && &sha(bytes) == digest
                && (name != "SKILL.md" || !bytes.trim_ascii().is_empty()),
            "远端内容敏感、入口为空或清单校验失败"
        );
        files.insert(name.clone(), (mode.clone(), bytes.to_vec()));
        rest = &rest[size + 1..];
    }
    ensure!(rest.is_empty(), "远端包含未列出的对象");
    Ok(files)
}

fn configure(r: &mut Value, b: &Value, skills: &[Value]) -> Result<()> {
    let mode = b["mode"].as_str().unwrap_or("backup");
    ensure!(matches!(mode, "backup" | "sync" | "pull"), "请选择同步方向");
    let mut scope = Vec::new();
    let mut keys = HashSet::new();
    for pick in list(&b["scope"]) {
        let skill = skills
            .iter()
            .find(|s| s["id"] == pick["id"])
            .context("技能已变化，请重新扫描")?;
        let index = pick["location"].as_u64().unwrap_or(0) as usize;
        let loc = list(&skill["locations"])
            .get(index)
            .context("来源位置已变化")?;
        ensure!(
            loc["blocked"] != true && loc["broken"] != true,
            "来源断开或受限"
        );
        let path = field(loc, "path");
        ensure!(
            Path::new(path).is_absolute() && (pick["path"].is_null() || pick["path"] == path),
            "技能来源已变化"
        );
        let dir = fs::canonicalize(path)?;
        if let Some(target) = loc["target"].as_str().filter(|t| !t.is_empty()) {
            ensure!(fs::canonicalize(target)? == dir, "链接目标变化，请重新扫描");
        }
        let slug = field(skill, "slug").to_ascii_lowercase();
        ensure!(
            portable::valid_slug(&slug),
            "原始技能名无法安全迁移，请检查特殊字符或路径"
        );
        let old = list(&r["scope"])
            .iter()
            .find(|s| s["id"] == pick["id"])
            .or_else(|| r["restoredPackages"].get(crate::catalog::key(&dir.to_string_lossy())));
        let portable = match old
            .map(|s| field(s, "portableId"))
            .filter(|s| portable::portable_id(s))
        {
            Some(id) => id.to_owned(),
            None => nonce()?,
        };
        let key = if let Some(old) = old {
            field(old, "key").to_owned()
        } else if valid_segment(&slug)
            && skills
                .iter()
                .filter(|s| field(s, "slug").eq_ignore_ascii_case(&slug))
                .count()
                == 1
        {
            slug
        } else {
            format!("pack-{portable}")
        };
        ensure!(
            valid_segment(&key) && !excluded(&key) && keys.insert(key.to_ascii_lowercase()),
            "请为同一备份标识选取一个来源"
        );
        scope.push(json!({"id":pick["id"],"key":key,"portableId":portable,"path":path,"target":dir,"agent":loc["agent"],"scope":loc["scope"]}));
    }
    r["metadata"] = json!(b["metadata"] == true);
    r["mode"] = json!(mode);
    r["scope"] = json!(scope);
    Ok(())
}
fn connect(root: &Path, b: &Value, skills: &[Value], repos: &[Value], new: bool) -> Result<Value> {
    let path = b["path"].as_str().unwrap_or("myskills");
    let branch = b["branch"].as_str().unwrap_or("main");
    ensure!(
        path.split('/').all(valid_segment) && branch.split('/').all(valid_segment),
        "分支或独立子目录名无效"
    );
    let mut r = json!({"id":nonce()?,"path":path,"branch":branch,"base":{},"head":"","last":""});
    configure(&mut r, b, skills)?;
    let dest = if new {
        create(root, b)?
    } else {
        let dest = target(field(b, "url"))?;
        ensure!(
            b["provider"].is_null() || b["provider"] == dest["provider"],
            "仓库地址与所选平台不符，请核对 GitHub 或 GitLab"
        );
        dest
    };
    r.as_object_mut()
        .unwrap()
        .extend(dest.as_object().unwrap().clone());
    for other in repos {
        if ["host", "name", "branch"]
            .iter()
            .all(|k| field(other, k).eq_ignore_ascii_case(field(&r, k)))
        {
            let p = format!("{}/", field(other, "path").to_ascii_lowercase());
            let q = format!("{}/", path.to_ascii_lowercase());
            ensure!(
                !p.starts_with(&q) && !q.starts_with(&p),
                "仓库目录与已有连接重叠"
            );
        }
    }
    let dir = tempfile::tempdir_in(root)?;
    git(dir.path(), &["init", "--bare", "--template="])?;
    if !new {
        let meta = metadata(root, &r)?;
        r.as_object_mut()
            .unwrap()
            .extend(meta.as_object().unwrap().clone());
        let oid = fetch(dir.path(), &r)?;
        remote(dir.path(), &r, &oid)?;
        r["head"] = json!(oid);
    }
    fs::rename(dir.path(), root.join(field(&r, "id")))?;
    Ok(r)
}
struct Plan {
    info: Value,
    writes: Files,
    base: Value,
}
#[inline(never)]
fn preview(
    cwd: &Path,
    data: &Path,
    r: &Value,
    skills: &[Value],
    ids: &[String],
    prefer_local: &PreferLocal,
    keep_both: &PreferLocal,
) -> Result<Plan> {
    ensure!(!ids.is_empty(), "请先选择技能");
    migration::check_selection(data, r, skills, ids)?;
    let mut info = metadata(cwd, r)?;
    let oid = fetch(cwd, r)?;
    let (mut packs, tree, mut coverage, mut packages) = remote(cwd, r, &oid)?;
    migration::check_selection(data, r, skills, ids)?;
    let mut rows = Vec::new();
    let mut writes = Files::new();
    let mut base = json!({});
    let mut total = 0;
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let source = list(&r["scope"])
            .iter()
            .find(|s| field(s, "id") == id)
            .context("技能未在此连接的范围内")?;
        let key = field(source, "key");
        rows.push(json!({"id":id,"key":key,"agent":source["agent"],"state":"来源不可用","skipped":[],"files":[],"coverage":{"status":"unavailable"}}));
        let row = rows.last_mut().unwrap();
        let Some(skill) = skills.iter().find(|s| field(s, "id") == id) else {
            continue;
        };
        let valid = list(&skill["locations"]).iter().any(|loc| {
            loc["path"] == source["path"]
                && loc["agent"] == source["agent"]
                && loc["broken"] != true
                && loc["blocked"] != true
        });
        if !valid {
            continue;
        }
        let Ok(path) = fs::canonicalize(field(source, "path")) else {
            continue;
        };
        if path != Path::new(field(source, "target")) {
            continue;
        }
        let prev = packs.get(key).cloned().unwrap_or_default();
        let remote_files = match read_pack(cwd, &tree, key, &prev) {
            Ok(files) => files,
            Err(e) => {
                row["state"] = json!(e.to_string());
                continue;
            }
        };
        let (files, mut skipped) = match snapshot(&path) {
            Ok(v) => v,
            Err(_) => {
                row["state"] = json!("来源无法读取或超限");
                continue;
            }
        };
        let entry: Entries = files
            .iter()
            .map(|(k, (mode, bytes))| (k.clone(), (mode.clone(), sha(bytes))))
            .collect();
        let local = sha(&serde_json::to_vec(&entry)?);
        let upstream = if prev.is_empty() {
            String::new()
        } else {
            sha(&serde_json::to_vec(&prev)?)
        };
        let last = field(&r["base"], key);
        let pair_matches = |choices: &PreferLocal| {
            !upstream.is_empty()
                && choices
                    .get(id)
                    .is_some_and(|(a, b)| a == &local && b == &upstream)
        };
        let resolved = pair_matches(prefer_local);
        let both = pair_matches(keep_both);
        ensure!(!resolved || !both, "请只选择一种冲突处理方式");
        let removed = prev
            .keys()
            .filter(|k| !entry.contains_key(*k))
            .collect::<Vec<_>>();
        skipped.references(&files)?;
        let draft = crate::catalog::key(&path.to_string_lossy());
        let report = coverage::carry(
            skipped.report(&local, entry.contains_key("SKILL.md")),
            &r["restoredPackages"][&draft]["coverage"],
        );
        let prior = &packages[key];
        let identity = if both {
            sha(&serde_json::to_vec(&(
                "fork",
                field(r, "id"),
                key,
                &upstream,
                &local,
            ))?)[..32]
                .to_owned()
        } else if !prior.is_null() {
            field(prior, "portableId").to_owned()
        } else if portable::portable_id(field(source, "portableId")) {
            field(source, "portableId").to_owned()
        } else {
            // A pre-v2 connection did not have per-package random ids.
            let index = list(&r["scope"]).iter().position(|s| s == source);
            sha(&serde_json::to_vec(&("upgrade", field(r, "id"), index))?)[..32].to_owned()
        };
        let publish = if both {
            format!("pack-{identity}")
        } else {
            key.to_owned()
        };
        if both {
            ensure!(
                !packs.contains_key(&publish),
                "两份版本已经存在，请先核对备份记录"
            );
            read_pack(cwd, &tree, &publish, &Entries::new())?;
        }
        let mut pkg = portable::package(skill, &identity, &local, &entry, r["metadata"] == true)?;
        // An unselected label is not an instruction to erase an existing remote label.
        if !both && r["metadata"] != true {
            for label in ["group", "tags"] {
                if let Some(value) = prior.get(label) {
                    pkg[label] = value.clone();
                }
            }
        }
        let previous_digest = sha(&serde_json::to_vec(prior)?);
        let differs = !prior.is_null()
            && ["group", "tags", "slug"]
                .iter()
                .any(|f| pkg[*f] != prior[*f]);
        let metadata_conflict = prior["legacy"] == true
            || (differs && field(&r["packageBase"], key) != previous_digest);
        *row = json!({"id":id,"key":key,"publishKey":publish,"agent":source["agent"],"local":local,"remote":upstream,"base":last,"skipped":skipped.paths,
            "coverage":report,"remoteCoverage":coverage[key],"package":pkg,"remotePackage":prior,
            "differences":portable::differences(&entry,&prev,&files,&remote_files),
            "files":entry.keys().collect::<Vec<_>>(),"removed":removed,
            "changed":entry.keys().filter(|k|entry.get(*k)!=prev.get(*k)).collect::<Vec<_>>(),
            "executable":entry.keys().filter(|k|entry[*k].0=="100755").collect::<Vec<_>>()});
        let state = if !entry.contains_key("SKILL.md") {
            "入口缺失、为空或受限"
        } else if !resolved
            && !both
            && ((upstream != last && local != upstream) || metadata_conflict)
        {
            if prior["legacy"] == true {
                "旧版名称待核对"
            } else if last == local && local != upstream {
                "远端更新"
            } else {
                "双方差异"
            }
        } else if local == upstream && !both {
            base[key] = json!(local);
            if (coverage[key] != report || prior != &pkg) && r["mode"] != "pull" {
                packages[key] = pkg;
                coverage[key] = report;
                row["ready"] = json!(true);
                if resolved {
                    "已选本机版本"
                } else {
                    "文件一致，待更新清单"
                }
            } else {
                "已一致"
            }
        } else if !removed.is_empty() && !both {
            "文件缺失，保留远端"
        } else if r["mode"] == "pull" {
            "只拉取"
        } else {
            for (name, file) in files {
                total += file.1.len();
                ensure!(total <= 50 * LIMIT, "上传超过 100 MiB，请减少范围");
                writes.insert(format!("skills/{publish}/{name}"), file);
            }
            packs.insert(publish.clone(), entry);
            packages[&publish] = pkg;
            coverage[&publish] = report;
            base[&publish] = json!(local);
            row["ready"] = json!(true);
            if both {
                "已选保留两份"
            } else if resolved {
                "已选本机版本"
            } else if upstream.is_empty() {
                "首次备份"
            } else {
                "待更新"
            }
        };
        row["state"] = json!(state);
    }
    if rows.iter().any(|row| row["ready"] == true) {
        let manifest = serde_json::to_vec(
            &json!({"format":2,"skills":packs,"coverage":coverage,"packages":packages}),
        )?;
        inspect_manifest(&manifest)?;
        info["manifestDigest"] = json!(sha(&manifest));
        ensure!(
            manifest.len() <= LIMIT && !tree.contains_key(".myskills"),
            "清单过大或路径已占用"
        );
        writes.insert(MANIFEST.into(), ("100644".into(), manifest));
    }
    info["head"] = json!(oid);
    info["scopeDigest"] = json!(sha(&serde_json::to_vec(&r["scope"])?));
    info["rows"] = json!(rows);
    Ok(Plan { info, writes, base })
}
fn push(
    cwd: &Path,
    data: &Path,
    r: &Value,
    old: &str,
    writes: &Files,
    skills: &[Value],
    ids: &[String],
) -> Result<String> {
    git(
        cwd,
        &["read-tree", if old.is_empty() { "--empty" } else { old }],
    )?;
    let mut buf = Vec::new();
    let mut allowed = HashSet::new();
    for (relative, (mode, bytes)) in writes {
        let oid = String::from_utf8(git_raw(cwd, &["hash-object", "-w", "--stdin"], bytes)?)?;
        let path = format!("{}/{relative}", field(r, "path"));
        write!(buf, "{mode} {}\t{path}\0", oid.trim())?;
        allowed.insert(path);
    }
    git_raw(cwd, &["update-index", "-z", "--index-info"], &buf)?;
    let tree = git(cwd, &["write-tree"])?;
    let mut args = vec![
        "commit-tree",
        &tree,
        "-m",
        "Back up selected skills with MySkills",
    ];
    if !old.is_empty() {
        args.extend(["-p", old])
    }
    let oid = git(cwd, &args)?;
    let diff = git(
        cwd,
        &[
            "diff-tree",
            "--root",
            "--no-commit-id",
            "--name-only",
            "--no-renames",
            "-r",
            "-z",
            &oid,
        ],
    )?;
    ensure!(
        diff.split_terminator('\0').all(|p| allowed.contains(p)),
        "检测到范围之外的变更，已停止"
    );
    ensure!(head(cwd, r)? == old, "远端变化，请重新预览");
    verify_destination(cwd, r, true)?;
    let dest = format!("{oid}:refs/heads/{}", field(r, "branch"));
    migration::check_selection(data, r, skills, ids)?;
    let _ = transfer_git(cwd, r, &["push", "--no-verify", field(r, "url"), &dest]);
    ensure!(
        fetch(cwd, r)? == oid,
        "推送未确认，请核对权限和远端分支后重新预览"
    );
    let (_, tree, _, _) = remote(cwd, r, &oid)?;
    let manifest = tree.get(MANIFEST).context("回读清单缺失")?;
    ensure!(
        blob(cwd, &manifest.1)? == writes[MANIFEST].1,
        "清单未通过回读核验"
    );
    Ok(oid)
}
fn history(cwd: &Path, r: &Value) -> Result<Vec<Value>> {
    let oid = fetch(cwd, r)?;
    if oid.is_empty() {
        return Ok(Vec::new());
    }
    let path = format!("{}/{MANIFEST}", field(r, "path"));
    let log = git(
        cwd,
        &["log", "-n", "40", "--format=%H %cI", &oid, "--", &path],
    )?;
    let mut out = Vec::new();
    for line in log.lines() {
        let (oid, date) = line.split_once(' ').context("历史记录格式异常")?;
        let (packs, _, coverage, packages) = remote(cwd, r, oid)?;
        out.push(json!({"oid":oid,"date":date,"keys":packs.keys().collect::<Vec<_>>(),"coverage":coverage,"packages":packages}));
    }
    Ok(out)
}
fn installed(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|p| {
            p.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
                .is_file()
        })
    })
}
fn save(root: &Path, repos: &[Value]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(&mut file, repos)?;
    file.as_file().sync_all()?;
    file.persist(root.join("connections.json"))?;
    Ok(())
}
pub fn handle(action: &str, body: &Value, data: &Path, skills: &[Value]) -> Result<Value> {
    if migration::restricted(data)? {
        if action == "status" {
            return Ok(json!({"restricted":true,"repos":[],"gh":false,"glab":false}));
        }
        bail!("恢复后请先确认本机读取范围");
    }
    let mut plans = PLANS
        .lock()
        .map_err(|_| anyhow!("仓库状态不可用，请重启"))?;
    let root = data.join("git");
    owned_directory(&root)?;
    let path = root.join("connections.json");
    let mut repos: Vec<Value> = if path.exists() {
        ensure!(!linked(&path)?, "连接记录不可为链接");
        serde_json::from_slice(&fs::read(path)?)?
    } else {
        Vec::new()
    };
    match action {
        "status" => {
            return Ok(json!({"repos":repos,"gh":installed("gh"),"glab":installed("glab")}));
        }
        "identity" => return Ok(json!({"login":identity(&root,field(body,"provider"))?})),
        "connect" | "create" => {
            let r = connect(&root, body, skills, &repos, action == "create")?;
            repos.push(r.clone());
            save(&root, &repos)?;
            return Ok(json!({"repo":r}));
        }
        _ => {}
    }
    let i = repos
        .iter()
        .position(|r| r["id"] == body["repo"])
        .context("请选择有效仓库")?;
    if action == "disconnect" {
        repos.remove(i);
        save(&root, &repos)?;
        return Ok(json!({"ok":true}));
    }
    let r = &mut repos[i];
    let id = field(r, "id").to_owned();
    ensure!(valid_segment(&id), "连接标识无效");
    let cwd = root.join(&id);
    ensure!(!linked(&cwd)? && cwd.is_dir(), "连接缓存不可用");
    ensure!(
        field(r, "path").split('/').all(valid_segment)
            && field(r, "branch").split('/').all(valid_segment)
            && list(&r["scope"])
                .iter()
                .all(|s| valid_segment(field(s, "key")) && !excluded(field(s, "key"))),
        "连接范围异常，请重新绑定"
    );
    let result = match action {
        "configure" => {
            configure(r, body, skills)?;
            json!({"repo":r})
        }
        "history" => return Ok(json!({"history":history(&cwd,r)?})),
        "restorePreview" => return restore::preview(&cwd, r, data, body),
        "mergePreview" => return merge::preview(&cwd, r, data, skills, body),
        "mergeDraft" => return merge::draft(&cwd, r, data, skills, body),
        "restore" => restore::apply(&cwd, r, data, body)?,

        "preview" => {
            check_automatic(r, body)?;
            plans.retain(|_, p| p.since.elapsed() < Duration::from_secs(600));
            let ids: Vec<String> = if body["ids"].is_null() {
                list(&r["scope"])
                    .iter()
                    .map(|s| field(s, "id").to_owned())
                    .collect()
            } else {
                serde_json::from_value(body["ids"].clone())?
            };
            let prefer_local = if body["preferLocal"].is_null() {
                PreferLocal::new()
            } else {
                serde_json::from_value(body["preferLocal"].clone())?
            };
            let keep_both = if body["keepBoth"].is_null() {
                PreferLocal::new()
            } else {
                serde_json::from_value(body["keepBoth"].clone())?
            };
            let mut info = preview(&cwd, data, r, skills, &ids, &prefer_local, &keep_both)?.info;
            ensure!(
                body["expectedHead"].is_null() || body["expectedHead"] == info["head"],
                "远端已更新，请重新检查差异"
            );
            let hash = sha(&serde_json::to_vec(&(&*r, &info))?);
            let token = nonce()?;
            plans.insert(
                token.clone(),
                Pending {
                    since: Instant::now(),
                    repo: id,
                    ids,
                    prefer_local,
                    keep_both,
                    connection: sha(&serde_json::to_vec(&(&*r, data))?),
                    hash,
                },
            );
            info["token"] = json!(token);
            return Ok(info);
        }
        "apply" => {
            let plan = plans.remove(field(body, "token")).context("请重新预览")?;
            ensure!(
                plan.repo == id
                    && plan.since.elapsed() < Duration::from_secs(600)
                    && plan.connection == sha(&serde_json::to_vec(&(&*r, data))?),
                "计划已过期"
            );
            let current = preview(
                &cwd,
                data,
                r,
                skills,
                &plan.ids,
                &plan.prefer_local,
                &plan.keep_both,
            )?;
            ensure!(
                sha(&serde_json::to_vec(&(&*r, &current.info))?) == plan.hash,
                "本机或远端已变化，请重新预览"
            );
            let confirmed = current.base.as_object().context("无效的清单")?;
            ensure!(!confirmed.is_empty(), "没有可确认的技能");
            let old = field(&current.info, "head");
            let pushed = !current.writes.is_empty();
            let oid = if pushed {
                push(&cwd, data, r, old, &current.writes, skills, &plan.ids)?
            } else {
                old.to_owned()
            };
            r["base"]
                .as_object_mut()
                .context("无效的基线")?
                .extend(confirmed.clone());
            r["last"] = json!(Utc::now().to_rfc3339());
            r["head"] = json!(oid);
            let mut coverage = json!({});
            for row in list(&current.info["rows"]) {
                let key = field(row, "publishKey");
                if confirmed.contains_key(key) {
                    let package = if row["ready"] == true {
                        &row["package"]
                    } else {
                        &row["remotePackage"]
                    };
                    r["packageBase"][key] = json!(sha(&serde_json::to_vec(package)?));
                    r["mergeBase"][key] = json!({"binding":binding(r),"oid":oid,"digest":confirmed[key],
                        "portableId":package["portableId"],"id":row["id"]});
                    if let Some(item) = r["scope"]
                        .as_array_mut()
                        .and_then(|scope| scope.iter_mut().find(|s| s["id"] == row["id"]))
                    {
                        item["key"] = json!(key);
                        item["portableId"] = package["portableId"].clone();
                    }
                    coverage[key] = if row["ready"] == true {
                        &row["coverage"]
                    } else {
                        &row["remoteCoverage"]
                    }
                    .clone();
                }
            }
            r["lastCoverage"] = coverage.clone();
            json!({"head":oid,"count":confirmed.len(),"pushed":pushed,"coverage":coverage})
        }
        _ => bail!("未知的仓库操作"),
    };
    if action == "restore" {
        save(&root, &repos).context("已取回草稿，但本机演练回执未保存，请检查可用空间后重试")?;
    } else {
        save(&root, &repos)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_window_can_revoke_a_selected_source_before_upload() -> Result<()> {
        use crate::store::Store;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let home = root.join("home");
        let selected = home.join(".codex/skills/cart");
        let other = home.join(".freehand/skills/stock");
        for path in [&selected, &other] {
            fs::create_dir_all(path)?;
            fs::write(path.join("SKILL.md"), "# Example")?;
        }
        let db = Store::new(home, root.join("workspace"))?;
        let settings = Store::new(db.home.clone(), db.data.clone())?;
        let stale = db.inventory()?;
        assert_eq!(stale.len(), 2);
        let id = field(stale.iter().find(|s| s["slug"] == "cart").unwrap(), "id").to_owned();
        let picks = stale
            .iter()
            .map(|s| json!({"id":s["id"]}))
            .collect::<Vec<_>>();
        fixtures::setup(tmp.path(), true)?;
        let call = |action, body: Value| handle(action, &body, &db.data, &stale);
        let repo = call(
            "create",
            json!({"provider":"GitHub","name":"skills","login":"tester",
            "confirm":true,"scope":picks}),
        )?["repo"]
            .clone();
        let ids = [id];
        let preview = || call("preview", json!({"repo":repo["id"],"ids":ids}));
        let save = |p: &Value| call("apply", json!({"repo":repo["id"],"token":p["token"]}));
        let p = preview()?;
        let mut config = settings.config()?;
        config["noDirs"] = json!(["FreeHand", "草稿"]);
        settings.configure(&config)?;
        migration::scope(&db.data, &repo, &ids, false, false)?;
        let uploaded = save(&p)?;
        assert_eq!(uploaded["count"], 1);
        let current = call("status", json!({}))?["repos"][0].clone();
        fs::write(selected.join("SKILL.md"), "# Do not publish")?;
        let pending = preview()?;
        config["noDirs"] = json!(["Codex"]);
        settings.configure(&config)?;
        assert!(migration::scope(&db.data, &current, &ids, false, false).is_err());
        assert!(preview().is_err());
        assert!(save(&pending).is_err());
        assert_eq!(
            git(&root.join("remote.git"), &["rev-parse", "main"])?,
            uploaded["head"]
        );
        Ok(())
    }

    #[test]
    fn repository_rejects_invalid_paths_and_secrets() {
        for bad in [
            "../SKILL.md",
            "C:/escape",
            "hello/../../x",
            "x/.env",
            "/absolute",
            "nested/.git/log",
            "a\\b",
            "con.txt",
            "aux .txt",
            "com¹.md",
            "x/LPT2.csv",
            "a?b",
            "data/password.txt",
            "keys/ghp_123456789012345.txt",
            "history.jsonl",
        ] {
            assert!(excluded(bad), "{bad}");
        }
        for bad in [
            "https://token@github.com/a/b",
            "ext::test",
            "file:///etc",
            "git@-danger:a/b",
        ] {
            assert!(target(bad).is_err());
        }
        assert!(sensitive(b"api_key=do-not-copy"));
        assert!(!sensitive(b"# Normal skill"));
        assert!(target("git@gitlab.example.org:team/tools/skills.git").is_ok());
        assert!(target("https://github.com/org/tools.git").is_ok());
    }
    #[test]
    fn repository_restore_coverage_survives_matching_files_and_history() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let data = root.join("data");
        let package = root.join("demo");
        fs::create_dir_all(package.join("scripts"))?;
        fs::write(package.join("SKILL.md"), "# demo")?;
        git(
            &root,
            &["init", "--template=", "--bare", "-b", "main", "repo.git"],
        )?;
        let remote = root.join("repo.git");
        let skills =
            [json!({"id":"demo","slug":"demo","locations":[{"path":package,"agent":"Codex"}]})];
        let url = tmp
            .path()
            .join("repo.git")
            .to_string_lossy()
            .replace('\\', "/");
        let repo = handle(
            "connect",
            &json!({"url":url,"scope":[{"id":"demo"}]}),
            &data,
            &skills,
        )?["repo"]["id"]
            .clone();
        let call = |action: &str, b: &Value| handle(action, b, &data, &skills);
        let query = json!({"repo":repo});
        let apply = |v: &Value| call("apply", &json!({"repo":repo,"token":v["token"]}));
        let full = call("preview", &query)?;
        assert_eq!(full["rows"][0]["coverage"]["status"], "complete");
        let first = apply(&full)?;
        fs::write(
            package.join("scripts/private.py"),
            "api_key=never-upload-this",
        )?;
        fs::write(package.join("data.bin"), [0, 1, 2])?;
        let changed = call("preview", &query)?;
        let row = &changed["rows"][0];
        assert_eq!(row["local"], row["remote"]);
        assert_eq!(row["coverage"]["status"], "partial");
        assert_eq!(row["coverage"]["excluded"], 2);
        assert_eq!(row["coverage"]["effects"]["script"], 1);
        assert_eq!(row["coverage"]["reasons"]["binary"], 1);
        assert_eq!(row["coverage"]["reasons"]["private"], 1);
        assert_eq!(row["ready"], true);
        let second = apply(&changed)?;
        assert_ne!(first["head"], second["head"]);
        let manifest = git(&remote, &["show", "main:myskills/.myskills/manifest.json"])?;
        for secret in ["private.py", "data.bin", "never-upload-this"] {
            assert!(!manifest.contains(secret));
        }
        let synced = call("preview", &query)?;
        assert_eq!(synced["rows"][0]["state"], "已一致");
        assert_eq!(synced["rows"][0]["coverage"]["status"], "partial");
        assert_eq!(synced["rows"][0]["remoteCoverage"], row["coverage"]);
        assert_eq!(
            call("status", &json!({}))?["repos"][0]["lastCoverage"]["demo"],
            row["coverage"]
        );
        let history = call("history", &query)?;
        assert_eq!(history["history"][0]["coverage"]["demo"], row["coverage"]);
        assert_eq!(
            history["history"][1]["coverage"]["demo"]["status"],
            "complete"
        );
        let restored = call(
            "restore",
            &json!({"repo":repo,"oid":second["head"],"keys":["demo"]}),
        )?;
        assert_eq!(restored["coverage"]["demo"], row["coverage"]);
        assert!(
            !Path::new(field(&restored, "path"))
                .join("demo/scripts/private.py")
                .exists()
        );
        fs::write(package.join("SKILL.md"), "password=blocked")?;
        let bad = call("preview", &query)?;
        assert_eq!(bad["rows"][0]["coverage"]["status"], "unavailable");
        assert!(apply(&bad).is_err());
        assert_eq!(git(&remote, &["rev-parse", "main"])?, second["head"]);
        Ok(())
    }
    #[test]
    fn repository_isolated_round_trip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let remote = root.join("remote.git");
        let data = root.join("用户数据 MySkills");
        let source = root.join("原始 demo");
        fs::create_dir(&source)?;
        fs::write(source.join("SKILL.md"), "# Original")?;
        fs::create_dir(source.join("references"))?;
        fs::write(
            source.join("references").join("说明 笔记.md"),
            "description",
        )?;
        fs::write(source.join(".env"), "private")?;
        fs::write(source.join("keys.txt"), "api_key=should-be-skipped")?;
        git(
            &root,
            &["init", "--template=", "--bare", "-b", "main", "remote.git"],
        )?;
        git(&root, &["clone", "remote.git", "work"])?;
        let work = root.join("work");
        fs::write(work.join("README.md"), "unrelated")?;
        git(&work, &["add", "README.md"])?;
        git(&work, &["commit", "--no-gpg-sign", "-m", "first"])?;
        git(&work, &["push", "origin", "main", "main:archive"])?;
        let initial = git(&remote, &["rev-parse", "main"])?;
        fs::write(work.join("README.md"), "uncommitted")?;
        git(&work, &["add", "README.md"])?;
        let staged = git(&work, &["diff", "--cached"])?;
        let skills = [
            json!({"id":"demo","slug":"demo","locations":[{"path":source,"target":source,"agent":"Codex"}]}),
        ];
        // Native Windows paths may have a verbatim prefix unsupported by Git for Windows.
        let url = tmp
            .path()
            .join("remote.git")
            .to_string_lossy()
            .replace('\\', "/");
        let config = json!({"url":url,"scope":[{"id":"demo"}]});
        let repo = handle("connect", &config, &data, &skills)?["repo"]["id"].clone();
        assert_eq!(git(&remote, &["rev-parse", "main"])?, initial);
        let call = |action: &str, b: &Value| handle(action, b, &data, &skills);
        let request = json!({"repo":repo});
        let p = call("preview", &request)?;
        assert_eq!(
            p["rows"][0]["files"],
            json!(["SKILL.md", "references/说明 笔记.md"])
        );
        assert_eq!(git(&remote, &["rev-parse", "main"])?, initial);
        assert_eq!(list(&p["rows"][0]["skipped"]).len(), 2);
        assert!(call("preview", &json!({"repo":repo,"ids":["not-in-scope"]})).is_err());
        let receipt = call("apply", &json!({"repo":repo,"token":p["token"]}))?;
        assert_eq!(receipt["head"], git(&remote, &["rev-parse", "main"])?);
        assert_eq!(git(&remote, &["rev-parse", "archive"])?, initial);
        assert_eq!(git(&remote, &["show", "main:README.md"])?, "unrelated");
        assert_eq!(git(&work, &["diff", "--cached"])?, staged);
        let obsolete = call("preview", &request)?;
        fs::write(source.join("SKILL.md"), "local revision")?;
        assert!(call("apply", &json!({"repo":repo,"token":obsolete["token"]})).is_err());
        let history = call("history", &request)?;
        let entry = &history["history"][0];
        let copy = call(
            "restore",
            &json!({"repo":repo,"oid":entry["oid"],"keys":entry["keys"]}),
        )?;
        let draft = Path::new(field(&copy, "path"));
        assert!(draft.starts_with(data.join("drafts")));
        assert_eq!(
            fs::read_to_string(draft.join("demo").join("references").join("说明 笔记.md"))?,
            "description"
        );
        assert_eq!(
            fs::read_to_string(Path::new(field(&copy, "path")).join("demo/SKILL.md"))?,
            "# Original"
        );
        assert_eq!(
            fs::read_to_string(source.join("SKILL.md"))?,
            "local revision"
        );
        let other = root.join("second");
        let second = handle("connect", &config, &other, &skills)?["repo"]["id"].clone();
        let conflict = handle("preview", &json!({"repo":second}), &other, &skills)?;
        assert_eq!(conflict["rows"][0]["state"], "双方差异");
        call(
            "configure",
            &json!({"repo":repo,"mode":"pull","scope":[{"id":"demo"}]}),
        )?;
        let no_push = call("preview", &request)?;
        assert!(call("apply", &json!({"repo":repo,"token":no_push["token"]})).is_err());
        assert_eq!(git(&remote, &["rev-parse", "main"])?, receipt["head"]);
        let other_call = |a, b: &Value| handle(a, b, &other, &skills);
        assert!(other_call("apply", &json!({"repo":second,"token":conflict["token"]})).is_err());
        let draft_request =
            json!({"repo":second,"oid":conflict["head"],"keys":["demo"],"current":true});
        let picked = other_call("restore", &draft_request)?;
        assert_eq!(
            fs::read_to_string(Path::new(field(&picked, "path")).join("demo/SKILL.md"))?,
            "# Original"
        );
        let row = &conflict["rows"][0];
        let resolve = json!({"repo":second,"preferLocal":{"demo":[row["local"],row["remote"]]}});
        let choice = other_call("preview", &resolve)?;
        assert_eq!(choice["rows"][0]["state"], "已选本机版本");
        fs::write(source.join("SKILL.md"), "another edit")?;
        assert!(other_call("apply", &json!({"repo":second,"token":choice["token"]})).is_err());
        assert_eq!(
            other_call("preview", &resolve)?["rows"][0]["state"],
            "双方差异"
        );
        fs::write(source.join("SKILL.md"), "local revision")?;
        other_call(
            "configure",
            &json!({"repo":second,"mode":"pull","scope":[{"id":"demo"}]}),
        )?;
        assert_eq!(
            other_call("preview", &resolve)?["rows"][0]["state"],
            "只拉取"
        );
        other_call(
            "configure",
            &json!({"repo":second,"mode":"sync","scope":[{"id":"demo"}]}),
        )?;
        let choice = other_call("preview", &resolve)?;
        assert_eq!(git(&remote, &["rev-parse", "main"])?, receipt["head"]);
        let pushed = other_call("apply", &json!({"repo":second,"token":choice["token"]}))?;
        assert_eq!(pushed["pushed"], true);
        assert_eq!(
            git(&remote, &["show", "main:myskills/skills/demo/SKILL.md"])?,
            "local revision"
        );
        assert!(other_call("restore", &draft_request).is_err());
        let old = other_call(
            "restore",
            &json!({"repo":second,"oid":conflict["head"],"keys":["demo"]}),
        )?;
        assert_eq!(
            fs::read_to_string(Path::new(field(&old, "path")).join("demo/SKILL.md"))?,
            "# Original"
        );
        call("disconnect", &request)?;
        assert_eq!(
            handle("status", &json!({}), &data, &skills)?["repos"],
            json!([])
        );
        Ok(())
    }
    #[test]
    fn repository_blocks_unexpected_git_destinations() -> Result<()> {
        let cache = tempfile::tempdir()?;
        git(cache.path(), &["init", "--bare", "--template="])?;
        let binding = target("https://github.com/tester/skills.git")?;
        verify_destination(cache.path(), &binding, false)?;
        git(
            cache.path(),
            &[
                "config",
                "--local",
                "url.https://elsewhere.invalid/.pushInsteadOf",
                "https://github.com/",
            ],
        )?;
        verify_destination(cache.path(), &binding, false)?;
        assert!(verify_destination(cache.path(), &binding, true).is_err());
        git(
            cache.path(),
            &[
                "config",
                "--local",
                "url.https://elsewhere.invalid/.insteadOf",
                "https://github.com/",
            ],
        )?;
        assert!(verify_destination(cache.path(), &binding, false).is_err());
        Ok(())
    }
    #[test]
    #[cfg(unix)]
    fn repository_refuses_redirected_drafts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let drafts = dir.path().join("drafts");
        std::os::unix::fs::symlink(outside.path(), &drafts)?;
        assert!(owned_directory(&drafts).is_err());
        assert_eq!(fs::read_dir(outside.path())?.count(), 0);
        Ok(())
    }
}
