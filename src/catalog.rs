//! Physical packages, logical installations, and portable content fingerprints.
use crate::access::{self, State, Tracker};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    thread,
};
use walkdir::WalkDir;

pub const ROOTS: &[(&str, &str)] = &[
    ("Codex", ".codex/skills"),
    ("Claude Code", ".claude/skills"),
    ("FreeHand", ".freehand/skills"),
    ("DeepSeek Harness", ".dsh/skills"),
    ("Pi", ".pi/agent/skills"),
    ("TRAE", ".trae/skills"),
    ("TRAE CN", ".trae-cn/skills"),
    ("CodeBuddy", ".codebuddy/skills"),
    ("WorkBuddy", ".workbuddy/skills"),
    ("WorkBuddy AI", ".workbuddy-ai/skills"),
    ("GitHub Copilot", ".copilot/skills"),
    ("Coco", ".coco/skills"),
    ("Hermes", ".hermes/skills"),
    ("Hanako", ".hanako/skills"),
    ("Cursor", ".cursor/skills"),
    ("Gemini", ".gemini/skills"),
    ("OpenClaw", ".openclaw/skills"),
    ("OpenCode", ".config/opencode/skills"),
    ("Windsurf", ".codeium/windsurf/skills"),
    ("Antigravity", ".gemini/antigravity/skills"),
    ("Kiro", ".kiro/skills"),
    ("Qoder", ".qoder/skills"),
    ("Qwen", ".qwen/skills"),
    ("Dia", "Library/Application Support/Dia/AgentServer/skills"),
];

pub fn key(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))[..20].to_owned()
}
pub fn redact(value: &str) -> String {
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:gh[pousr]_|github_pat_|sk-|glpat-|xox[baprs]-)[\w.-]{10,}").unwrap()
    });
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?i)((?:api[_-]?key|password|passwd|secret|token|authorization|set-cookie|cookie|session[_-]?id|密码|口令|密钥)["' \t]*[:=：][ \t]*)([^\r\n]+)"#,
        )
        .unwrap()
    });
    static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)https?://[^/\s]+@").unwrap());
    let a = PREFIX.replace_all(value, "[已遮蔽]");
    let b = SECRET.replace_all(&a, "${1}[已遮蔽]");
    URL.replace_all(&b, "https://[已遮蔽]@").into_owned()
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn entries(path: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}
pub fn name(path: &Path) -> &str {
    path.file_name().and_then(|s| s.to_str()).unwrap_or("")
}
#[cfg(unix)]
fn executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
fn executable(_meta: &fs::Metadata) -> bool {
    false
}

// Treat Windows directory junctions and other reparse points like symbolic links.
pub fn linked_meta(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}
pub fn linked(path: &Path) -> Result<bool> {
    Ok(linked_meta(&fs::symlink_metadata(path)?))
}
pub fn linked_if_present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(linked_meta(&meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn walk(dir: &Path, root: &Path, files: &mut Vec<(String, bool)>, total: &mut u64) -> Result<()> {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(^\.env($|\.)|^id_(ed25519|rsa)|^credentials?\.|^secrets?\.|\.(pem|p12|key)$)",
        )
        .unwrap()
    });
    let mut dirs = vec![];
    let mut paths = fs::read_dir(dir)?
        .map(|res| res.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    for path in paths {
        let n = name(&path);
        if matches!(
            n,
            ".git" | ".svn" | ".hg" | "__pycache__" | ".DS_Store" | ".pytest_cache" | ".mypy_cache"
        ) {
            continue;
        }
        let meta = fs::symlink_metadata(&path)?;
        ensure!(!linked_meta(&meta), "包内存在链接或目录联接");
        if meta.is_dir() {
            dirs.push(path);
            continue;
        }
        ensure!(
            meta.is_file() && (!PRIVATE.is_match(n) || matches!(n, ".env.example" | "secrets.py")),
            "含链接、特殊文件或敏感文件"
        );
        *total += meta.len();
        ensure!(
            files.len() < 6000 && meta.len() <= 32 * 1024 * 1024 && *total <= 128 * 1024 * 1024,
            "文件超出读取限制"
        );
        let rel = path
            .strip_prefix(root)?
            .to_str()
            .context("文件名不是 UTF-8")?
            .replace('\\', "/");
        ensure!(root.join(&rel) == path, "路径不可移植");
        files.push((rel, executable(&meta)));
    }
    for child in dirs {
        walk(&child, root, files, total)?
    }
    Ok(())
}
pub fn bundle(root: &Path) -> Result<Vec<(String, bool)>> {
    ensure!(root.join("SKILL.md").is_file(), "缺少 SKILL.md");
    let mut out = vec![];
    walk(root, root, &mut out, &mut 0)?;
    Ok(out)
}
pub fn fingerprint(root: &Path) -> String {
    fn calc(path: &Path) -> Result<String> {
        let mut h = Sha256::new();
        for (file, exe) in bundle(path)? {
            h.update(file.as_bytes());
            h.update([0, exe as u8]);
            let mut hash = Sha256::new();
            let mut f = File::open(path.join(file))?;
            std::io::copy(&mut f, &mut hash)?;
            h.update(hash.finalize());
        }
        Ok(format!("{:x}", h.finalize()))
    }
    calc(root).unwrap_or_default()
}
pub fn copy_verified(from: &Path, to: &Path, version: &str) -> Result<()> {
    ensure!(
        !version.is_empty() && fingerprint(from) == version,
        "来源已改变或指纹不完整，请重新扫描"
    );
    fs::create_dir(to)?;
    for (rel, _) in bundle(from)? {
        let p = to.join(&rel);
        fs::create_dir_all(p.parent().unwrap())?;
        let src = from.join(&rel);
        ensure!(
            src.canonicalize()?.starts_with(from.canonicalize()?) && !linked(&src)?,
            "来源发生变化"
        );
        let mut f = File::open(src)?;
        let mut dst = File::create_new(&p)?;
        std::io::copy(&mut f, &mut dst)?;
        dst.flush()?;
        dst.set_permissions(f.metadata()?.permissions())?;
    }
    ensure!(fingerprint(to) == version, "副本指纹核对失败");
    Ok(())
}
pub fn source(skill: &Value) -> Result<PathBuf> {
    let l = &skill["locations"][0];
    let p = Path::new(text(&l["path"]));
    ensure!(
        l["broken"] != true
            && l["blocked"] != true
            && p.canonicalize()? == Path::new(text(&l["target"])),
        "安装位置已改变或链接不可用"
    );
    Ok(p.canonicalize()?)
}
pub fn preview(s: &Value, file: &str) -> Result<String> {
    let dir = source(s)?;
    ensure!(
        file == "SKILL.md" || bundle(&dir)?.iter().any(|(n, _)| n == file),
        "文件未登记"
    );
    let p = dir.join(file);
    ensure!(
        !linked(&p)?
            && p.is_file()
            && p.canonicalize()?.starts_with(&dir)
            && p.metadata()?.len() <= 1024 * 1024,
        "仅可读 1 MiB 内的常规文本"
    );
    let value = fs::read_to_string(p)?;
    ensure!(!value.contains('\0'), "不预览二进制文件");
    Ok(redact(&value))
}
fn metadata(path: &Path) -> (String, String) {
    let mut bytes = vec![];
    if let Ok(f) = File::open(path) {
        let _ = f.take(12288).read_to_end(&mut bytes);
    }
    let raw = String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .replace('\r', "");
    let (header, body) = if raw.starts_with("---") {
        raw.split_once("\n---").unwrap_or(("", &raw))
    } else {
        ("", raw.as_str())
    };
    let field = |k: &str| -> String {
        let mut it = header.lines();
        if let Some(v) = it.find_map(|x| x.strip_prefix(k)) {
            let rest = it
                .take_while(|x| x.starts_with([' ', '\t']))
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" ");
            return format!(
                "{} {}",
                v.trim().trim_matches(['\'', '"', '|', '+', '>', '-']),
                rest
            )
            .trim()
            .to_string();
        }
        String::new()
    };
    let mut desc = field("description:");
    if desc.is_empty() {
        desc = body
            .lines()
            .map(|l| l.trim_start_matches(['#', ' ', '-']))
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_string()
    }
    (
        field("name:").chars().take(128).collect(),
        redact(&desc).chars().take(500).collect(),
    )
}

// A case-insensitive volume may resolve "SKILL.md" to a differently spelled file.
// On case-sensitive volumes two names may coexist. Prefer the exact spelling.
fn entry_in(files: &[PathBuf]) -> Option<&PathBuf> {
    files
        .iter()
        .filter(|p| name(p).eq_ignore_ascii_case("SKILL.md"))
        .min_by_key(|p| name(p) != "SKILL.md")
}

fn has_entry(dir: &Path) -> bool {
    dir.join("SKILL.md").is_file()
        || fs::read_dir(dir).is_ok_and(|files| {
            files.flatten().any(|f| {
                f.file_name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case("SKILL.md"))
                    && f.file_type().is_ok_and(|kind| kind.is_file())
            })
        })
}

type Root = (String, PathBuf, String);

fn roots(home: &Path, data: &Path, tracker: &mut Tracker<'_>) -> Vec<Root> {
    let conf = tracker.config;
    let mut roots = vec![];
    let mut add = |agent: &str, path: PathBuf, scope: &str| {
        roots.push((agent.to_owned(), path, scope.to_owned()));
    };
    let app = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        home.join("AppData/Roaming")
    } else {
        home.join(".config")
    };
    let shared = home.join(".agents/skills");
    if tracker.root("skills|共享目录", &shared) {
        add("共享目录", shared, "共享")
    }
    for &(agent, folder) in ROOTS {
        let id = format!("skills|{agent}");
        let p = home.join(folder);
        if tracker.root(&id, &p) {
            add(agent, p.clone(), "个人")
        }
        // Gate special discovery (plugins, packages) before touching the
        // directory, even when the primary personal root does not exist.
        if !access::enabled(conf, &id) {
            continue;
        }
        let base = p.parent().unwrap();
        if agent == "Codex" {
            let path = app.join("Codex/executor-plugins");
            if tracker.root(&id, &path) {
                add(agent, path, "内置")
            }
        }
        if agent.starts_with("TRAE") {
            let path = base.join("builtin_skills");
            if tracker.root(&id, &path) {
                add(agent, path, "内置")
            }
            let builtin = base.join("builtin");
            if tracker.root(&id, &builtin) {
                for entry in WalkDir::new(&builtin).max_depth(10) {
                    if let Some(e) = tracker.walk(&id, &builtin, entry)
                        && e.file_name() == "skills"
                        && e.file_type().is_dir()
                    {
                        add(agent, e.into_path(), "内置")
                    }
                }
            }
        }
        if agent == "Hanako" {
            let path = base.join("recipes");
            if tracker.root(&id, &path) {
                add(agent, path, "内置")
            }
        }
        if matches!(agent, "Codex" | "Claude Code" | "WorkBuddy AI") {
            let cache = base.join("plugins/cache");
            if tracker.root(&id, &cache) {
                for entry in WalkDir::new(&cache).min_depth(3).max_depth(3) {
                    let Some(pkg) = tracker.walk(&id, &cache, entry) else {
                        continue;
                    };
                    let p = pkg.path();
                    if has_entry(p) {
                        add(agent, p.to_owned(), "插件缓存")
                    }
                    for sub in ["skills", "experts", "func-rule"] {
                        let path = p.join(sub);
                        if path.is_dir() {
                            add(agent, path, "插件缓存")
                        }
                    }
                }
            }
        }
        if agent == "DeepSeek Harness" {
            let profiles = home.join(".dsh/profiles");
            if tracker.root(&id, &profiles) {
                for d in entries(&profiles) {
                    for group in entries(&d.join("node_modules")) {
                        let dirs = if name(&group).starts_with('@') {
                            entries(&group)
                        } else {
                            vec![group]
                        };
                        for pkg in dirs {
                            if has_entry(&pkg) {
                                add(agent, pkg.clone(), "插件缓存")
                            }
                            for sub in ["skills", "skill", "lib/tools/skills"] {
                                let path = pkg.join(sub);
                                if path.is_dir() {
                                    add(agent, path, "插件缓存")
                                }
                            }
                            for sub in entries(&pkg.join("src")) {
                                let path = sub.join("skills");
                                if path.is_dir() {
                                    add(agent, path, "插件缓存")
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let projects = home.join("Projects");
    let project_enabled = tracker.root("project", &projects);
    tracker.record(
        "skills|源码库",
        &projects,
        if access::enabled(conf, "skills|源码库") {
            State::Missing
        } else {
            State::Off
        },
    );
    if project_enabled {
        let agents: Vec<_> = ROOTS
            .iter()
            .copied()
            .chain([("共享目录", ".agents/skills"), ("源码库", "skills")])
            .map(|(a, p)| (a, p, format!("skills|{a}")))
            .filter(|(_, _, id)| access::enabled(conf, id))
            .collect();
        for entry in WalkDir::new(&projects)
            .min_depth(1)
            .max_depth(2)
            .into_iter()
            .filter_entry(|e| {
                !name(e.path()).starts_with('.')
                    && !matches!(name(e.path()), "node_modules" | "target" | "dist" | "build")
            })
        {
            let Some(e) = tracker.walk("project", &projects, entry) else {
                continue;
            };
            if !e.file_type().is_dir() {
                continue;
            }
            for &(agent, folder, ref id) in &agents {
                let path = e.path().join(folder);
                match fs::metadata(&path) {
                    Ok(meta) if meta.is_dir() => {
                        tracker.record(id, &path, State::Ready);
                        add(
                            agent,
                            path,
                            if agent == "源码库" {
                                "源码"
                            } else {
                                "项目"
                            },
                        )
                    }
                    Err(err) if err.kind() != std::io::ErrorKind::NotADirectory => {
                        tracker.error("project", &path, &err)
                    }
                    _ => {}
                }
            }
        }
    }
    for path in conf["roots"].as_array().into_iter().flatten() {
        let root = PathBuf::from(text(path));
        if root.is_absolute() && tracker.root(&format!("folder|{}", text(path)), &root) {
            add("自定义", root, "登记")
        }
    }
    let drafts = data.join("drafts");
    if tracker.root("skills|草稿", &drafts) {
        for p in entries(&drafts) {
            if p.is_dir() {
                add("草稿", p, "草稿")
            }
        }
    }
    roots
}

enum Purpose<'a> {
    Preview,
    Verify(&'a mut BTreeMap<PathBuf, Value>),
    Inventory,
}

struct Scan<'a, 'b> {
    allowed: Vec<PathBuf>,
    seen: HashSet<PathBuf>,
    rows: BTreeMap<String, Value>,
    tracker: &'a mut Tracker<'b>,
    purpose: Purpose<'a>,
}
impl Scan<'_, '_> {
    fn visit(
        &mut self,
        id: &str,
        agent: &str,
        folder: PathBuf,
        scope: &str,
        depth: u8,
        via_link: bool,
    ) {
        if depth > 5 || !self.seen.insert(folder.clone()) {
            return;
        }
        let link = linked(&folder).unwrap_or(true);
        let target = folder.canonicalize();
        let broken = link && target.is_err();
        let dst = target.unwrap_or_else(|_| folder.read_link().unwrap_or_else(|_| folder.clone()));
        let blocked = link && !broken && !self.allowed.iter().any(|b| dst.starts_with(b));
        let mut paths = if broken || blocked {
            Vec::new()
        } else {
            match fs::read_dir(&folder).and_then(|it| {
                it.map(|e| e.map(|item| item.path()))
                    .collect::<std::io::Result<Vec<_>>>()
            }) {
                Ok(paths) => paths,
                Err(err) => {
                    self.tracker.error(id, &folder, &err);
                    return;
                }
            }
        };
        paths.sort();
        let mut readable = None;
        let skill = if let Some(entry) = entry_in(&paths) {
            match fs::symlink_metadata(entry) {
                Ok(meta) if meta.is_file() && !linked_meta(&meta) => {
                    if let Err(err) = access::readable_file(entry) {
                        self.tracker.error(id, &folder, &err);
                        return;
                    }
                    readable = Some(entry);
                    true
                }
                Ok(meta) => linked_meta(&meta),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                Err(err) => {
                    self.tracker.error(id, &folder, &err);
                    return;
                }
            }
        } else {
            false
        };
        if broken || blocked || skill {
            if let Purpose::Verify(expected) = &mut self.purpose {
                if let Some(old) = expected.get(&folder)
                    && !broken
                    && !blocked
                    && let Some(entry) = readable
                    && old["entryName"] == name(entry)
                    && old["agent"] == agent
                    && old["scope"] == scope
                    && old["link"] == (link || via_link)
                    && old["target"] == json!(dst)
                    && let Ok(identity) = crate::manage::package_identity(&dst)
                    && old["targetIdentity"] == identity
                {
                    expected.remove(&folder);
                }
                return;
            }
            let sid = key(if broken || blocked { &folder } else { &dst }
                .to_string_lossy()
                .as_ref());
            if matches!(self.purpose, Purpose::Preview) {
                self.rows
                    .entry(sid.clone())
                    .or_insert_with(|| json!({"id":sid,"slug":name(&folder)}));
                return;
            }
            let row = self.rows.entry(sid.clone()).or_insert_with(|| {
                let (mut title, desc) = readable
                    .filter(|p| !linked(p).unwrap_or(true))
                    .map(|p| metadata(p))
                    .unwrap_or_default();
                if title.is_empty() {
                    title = name(&folder).to_string()
                }
                let slug = if title.eq_ignore_ascii_case(name(&dst)) {
                    name(&dst)
                } else {
                    &title
                };
                json!({"id":sid,"name":title,"slug":slug,"desc":desc,"version":"","locations":[]})
            });
            let loc = json!({
                "path":folder,"target":dst,"scope":scope,"agent":agent,
                "broken":broken,"blocked":blocked,"link":link||via_link,"version":row["version"],
                "entryName":readable.map(|p|name(p)),
                "targetIdentity":readable.and_then(|_|crate::manage::package_identity(&dst).ok()),
            });
            row["locations"].as_array_mut().unwrap().push(loc);
        } else {
            for sub in paths {
                let n = name(&sub);
                if (n == ".system"
                    || (!n.starts_with('.') && !matches!(n, "node_modules" | "vendor")))
                    && (sub.is_dir() || linked(&sub).unwrap_or(false))
                {
                    let scope = if n == ".system" { "系统" } else { scope };
                    self.visit(id, agent, sub, scope, depth + 1, link || via_link)
                }
            }
        }
    }
}
pub fn scan(home: &Path, data: &Path, conf: &Value) -> (Vec<Value>, Vec<String>) {
    collect(home, data, &mut Tracker::new(conf, &Value::Null), false)
}
pub(crate) fn collect(
    home: &Path,
    data: &Path,
    tracker: &mut Tracker<'_>,
    preview: bool,
) -> (Vec<Value>, Vec<String>) {
    let purpose = if preview {
        Purpose::Preview
    } else {
        Purpose::Inventory
    };
    collect_for(home, data, tracker, purpose)
}

/// Verify against the current scanner's own traversal. Never open a path supplied by
/// an old workspace index to decide whether that path is still in scope.
pub(crate) fn scanned_locations<'a>(
    home: &Path,
    data: &Path,
    conf: &Value,
    locations: impl IntoIterator<Item = &'a Value>,
) -> bool {
    let mut expected = BTreeMap::new();
    for loc in locations {
        let path = PathBuf::from(text(&loc["path"]));
        if !path.is_absolute()
            || loc["broken"] != false
            || loc["blocked"] != false
            || text(&loc["targetIdentity"]).is_empty()
            || expected
                .insert(path, loc.clone())
                .is_some_and(|old| old != *loc)
        {
            return false;
        }
    }
    if expected.is_empty() {
        return false;
    }
    collect_for(
        home,
        data,
        &mut Tracker::new(conf, &Value::Null),
        Purpose::Verify(&mut expected),
    );
    expected.is_empty()
}

/// Inspect one entry only. Do not descend into adjacent skills when a link
/// now leads to a collection instead of a package.
pub(crate) fn inspect_location(
    config: &Value,
    path: &Path,
    agent: &str,
    scope: &str,
    allowed: &Path,
) -> Option<Value> {
    let mut tracker = Tracker::new(config, &Value::Null);
    let mut scan = Scan {
        allowed: vec![allowed.to_path_buf()],
        seen: HashSet::new(),
        rows: BTreeMap::new(),
        tracker: &mut tracker,
        purpose: Purpose::Inventory,
    };
    scan.visit(
        &format!("skills|{agent}"),
        agent,
        path.to_path_buf(),
        scope,
        5,
        false,
    );
    let mut row = scan.rows.into_values().next()?;
    let loc = &row["locations"][0];
    if loc["target"] != json!(allowed) || text(&loc["targetIdentity"]).is_empty() {
        return None;
    }
    fill_versions(std::slice::from_mut(&mut row), fingerprint);
    (!text(&row["version"]).is_empty()).then_some(row)
}

fn collect_for(
    home: &Path,
    data: &Path,
    tracker: &mut Tracker<'_>,
    purpose: Purpose<'_>,
) -> (Vec<Value>, Vec<String>) {
    let roots = roots(home, data, tracker);
    let mut scan = Scan {
        allowed: roots
            .iter()
            .filter_map(|(_, p, _)| p.canonicalize().ok())
            .collect(),
        seen: HashSet::new(),
        rows: BTreeMap::new(),
        tracker,
        purpose,
    };
    if access::enabled(scan.tracker.config, "skills|Codex") {
        scan.allowed.push(home.join(".codex/product-factory"));
    }
    scan.allowed.extend([
        home.join(".local/share/ego"),
        PathBuf::from("/Applications/ego lite.app"),
    ]);
    for (a, p, t) in roots {
        let id = match t.as_str() {
            "登记" => format!("folder|{}", p.display()),
            "项目" | "源码" => "project".to_string(),
            _ => format!("skills|{a}"),
        };
        scan.visit(&id, &a, p, &t, 0, false)
    }
    let problems = scan.tracker.problems();
    // One row per physical target. Finish discovery before opening any package assets.
    let mut rows: Vec<_> = scan.rows.into_values().collect();
    if matches!(scan.purpose, Purpose::Inventory) {
        fill_versions(&mut rows, fingerprint);
    }
    (rows, problems)
}

/// Keep file reads independent from publishing the catalog. No version survives a new scan.
fn fill_versions(rows: &mut [Value], calculate: impl Fn(&Path) -> String + Sync) {
    struct Job {
        index: usize,
        root: PathBuf,
        version: String,
    }
    let mut jobs: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let loc = &row["locations"][0];
            if loc["broken"] == true || loc["blocked"] == true {
                return None;
            }
            Some(Job {
                index,
                root: PathBuf::from(loc["target"].as_str()?),
                version: String::new(),
            })
        })
        .collect();
    let read = |job: &mut Job| {
        // A directory may have been replaced with a link while waiting in the queue.
        if job.root.canonicalize().is_ok_and(|path| path == job.root) {
            job.version = calculate(&job.root);
        }
    };
    if jobs.len() < 8 {
        jobs.iter_mut().for_each(read);
    } else {
        let queue = Mutex::new(jobs.iter_mut());
        let worker = || loop {
            let Some(job) = queue.lock().unwrap().next() else {
                break;
            };
            read(job);
        };
        thread::scope(|scope| {
            // Include this thread in the bound. It drains any work left if spawning fails.
            for _ in 1..4 {
                if thread::Builder::new().spawn_scoped(scope, worker).is_err() {
                    break;
                }
            }
            worker();
        });
    }
    for Job { index, version, .. } in jobs {
        let row = &mut rows[index];
        for loc in row["locations"].as_array_mut().unwrap() {
            loc["version"] = Value::String(version.clone());
        }
        row["version"] = Value::String(version);
    }
}

#[cfg(test)]
mod parallel_tests;

#[cfg(test)]
mod location_tests;
