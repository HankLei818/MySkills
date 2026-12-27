//! Filesystem boundary shared by capture and verification. No path from an
//! untrusted manifest is ever joined to a destination.
use super::*;
use crate::catalog::linked_meta;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Component, PathBuf},
};

pub(crate) const DIRS: &[&str] = &[
    "lab-evidence",
    "drafts",
    "recovery",
    "upgrades",
    ".adoptions",
    ".sandboxes",
];

fn resolve(path: &Path) -> Result<PathBuf> {
    ensure!(!path.as_os_str().is_empty(), "请选择目录");
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut checked = PathBuf::new();
    for part in absolute.components() {
        ensure!(
            !matches!(part, Component::ParentDir),
            "请使用不包含上级跳转的完整路径"
        );
        checked.push(part);
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        let meta = checked
            .symlink_metadata()
            .context("源目录或目标的上级目录不存在、不可读")?;
        // macOS presents these OS-owned aliases in file pickers and TMPDIR.
        #[cfg(target_os = "macos")]
        if matches!(checked.to_str(), Some("/tmp" | "/var")) && linked_meta(&meta) {
            let resolved = checked.canonicalize()?;
            ensure!(
                resolved == Path::new("/private").join(checked.file_name().unwrap()),
                "系统路径映射异常"
            );
            checked = resolved;
            continue;
        }
        ensure!(
            meta.is_dir() && !linked_meta(&meta),
            "迁移路径不可包含软链、目录联接或普通文件"
        );
    }
    let resolved = checked.canonicalize()?;
    ensure!(resolved.to_str().is_some(), "无法识别所选目录的名称");
    Ok(resolved)
}
pub(crate) fn root(path: &Path) -> Result<PathBuf> {
    let src = resolve(path)?;
    ensure!(src.parent().is_some(), "不能以磁盘根目录作为迁移来源");
    ensure!(
        !staged(&src),
        "这是中断留下的暂存目录，请从原数据或完整快照重试"
    );
    Ok(src)
}
fn absent(path: &Path) -> bool {
    matches!(path.symlink_metadata(),Err(e) if e.kind()==ErrorKind::NotFound)
}
pub(super) fn directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir(path)?;
    Ok(())
}
pub(super) fn create(path: &Path, executable: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if executable { 0o700 } else { 0o600 });
    }
    #[cfg(not(unix))]
    let _ = executable;
    Ok(options.open(path)?)
}
fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with([' ', '.'])
        && !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "AUX" | "NUL" | "CON" | "PRN" | "CONIN$" | "CONOUT$"
        )
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|s| {
                s.len() == 1 && s.as_bytes()[0].is_ascii_digit() || matches!(s, "¹" | "²" | "³")
            })
}

pub(super) fn staging(parent: &Path) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let tmp = builder.prefix(STAGE).tempdir_in(parent)?;
    #[cfg(windows)]
    crate::manage::owned_windows_entry(tmp.path(), &tmp.path().symlink_metadata()?)?;
    Ok(tmp)
}

pub(super) fn publish(
    source: &Path,
    destination: &Path,
    build: impl FnOnce(&Path) -> Result<Value>,
) -> Result<Value> {
    let absolute = if destination.is_absolute() {
        destination.to_owned()
    } else {
        std::env::current_dir()?.join(destination)
    };
    let name = absolute
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| safe_name(s))
        .context("请选择新的空位置")?;
    let parent = resolve(absolute.parent().context("未选择目标的上级目录")?)?;
    let dest = parent.join(name);
    ensure!(
        !staged(&dest) && !name.eq_ignore_ascii_case(MANIFEST),
        "目标名称为迁移保留名称，请更换目录名"
    );
    ensure!(
        !parent.starts_with(source) && !source.starts_with(&dest) && !is_snapshot(&parent),
        "源、快照和目标目录不能互相嵌套"
    );
    ensure!(
        absent(&dest),
        "目标已存在或不可访问。请填写尚未创建的新目录，已有内容不会被覆盖。"
    );
    let tmp = staging(&parent)?;
    let mut report = build(tmp.path())?;
    ensure!(
        resolve(&parent)? == parent && resolve(tmp.path())? == tmp.path() && absent(&dest),
        "目标目录已变化或被占用，请重新选择"
    );
    crate::recovery::move_new(tmp.path(), &dest).context("目标已被占用或不可写，未覆盖已有目录")?;
    // The old name is free after the rename. Do not let Drop clean up a
    // different directory that may subsequently claim it.
    let _ = tmp.keep();
    report["path"] = json!(dest);
    Ok(report)
}

fn check_regular(meta: &fs::Metadata) -> Result<()> {
    ensure!(
        meta.is_file() && !linked_meta(meta),
        "存在链接或特殊文件，未复制"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            meta.nlink() == 1,
            "存在硬链接，无法确认文件是否属于专用数据目录"
        );
    }
    Ok(())
}
pub(super) fn open(path: &Path) -> Result<File> {
    let seen = path.symlink_metadata()?;
    check_regular(&seen)?;
    #[cfg(windows)]
    let identity = crate::manage::owned_windows_entry(path, &seen)?;
    ensure!(path.canonicalize()? == path, "文件路径已变化或经过链接");
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let actual = file.metadata()?;
    check_regular(&actual)?;
    #[cfg(windows)]
    ensure!(
        identity == crate::manage::owned_windows_entry(path, &actual)?,
        "文件在读取期间已被替换"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            seen.dev() == actual.dev() && seen.ino() == actual.ino(),
            "文件在读取期间已被替换"
        );
    }
    ensure!(
        path.canonicalize()? == path && !linked_meta(&path.symlink_metadata()?),
        "文件路径已变化或经过链接"
    );
    Ok(file)
}
pub(super) fn manifest(path: &Path) -> Result<Value> {
    let file = open(path)?;
    ensure!(file.metadata()?.len() <= MAX_MANIFEST, "快照清单过大");
    let mut bytes = Vec::new();
    file.take(MAX_MANIFEST + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_MANIFEST, "快照清单过大");
    let doc: Value = serde_json::from_slice(&bytes).context("快照清单无法读取")?;
    ensure!(
        serde_json::to_vec(&doc)? == bytes,
        "快照清单被更改或存在重复字段"
    );
    Ok(doc)
}
fn skip(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".git"
            | ".gitconfig"
            | ".git-credentials"
            | ".git-credential-cache"
            | "_gitconfig"
            | "credentials"
            | "credentials.json"
            | ".gitmodules"
            | ".netrc"
            | "_netrc"
            | ".ssh"
            | ".cache"
            | ".ds_store"
            | ".pytest_cache"
            | ".mypy_cache"
            | "__pycache__"
            | "node_modules"
    )
}
#[derive(Default)]
pub(super) struct Inventory {
    pub entries: serde_json::Map<String, Value>,
    pub files: u64,
    pub bytes: u64,
    pub omitted: u64,
}
impl Inventory {
    fn read_file(&mut self, path: &Path, to: Option<&Path>, name: &str) -> Result<()> {
        let mut file = open(path)?;
        let initial = file.metadata()?;
        let executable = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                initial.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                false
            }
        };
        let mut output = to.map(|p| create(p, executable)).transpose()?;
        let mut hash = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut size = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            ensure!(
                size <= initial.len(),
                "读取期间文件仍在写入，请退出工作台后重试"
            );
            hash.update(&buf[..n]);
            if let Some(out) = output.as_mut() {
                out.write_all(&buf[..n])?;
            }
        }
        ensure!(
            size == initial.len() && file.metadata()?.modified()? == initial.modified()?,
            "读取期间文件发生变化，请重新创建快照"
        );
        if let Some(out) = output {
            out.sync_all()?;
        }
        self.entries.insert(
            name.into(),
            json!({"sha256":format!("{:x}",hash.finalize()),"bytes":size,"executable":executable}),
        );
        self.files += 1;
        self.bytes += size;
        Ok(())
    }
}
pub(super) fn collect(root: &Path, copy: Option<&Path>, source: bool) -> Result<Inventory> {
    ensure!(resolve(root)? == root, "数据位置已变化");
    let mut inv = Inventory::default();
    let mut paths = HashSet::new();
    for top in fs::read_dir(root)? {
        let top = top?;
        let name = top.file_name();
        let Some(first) = name.to_str() else {
            ensure!(source, "快照包含不能识别的文件名");
            continue;
        };
        // Case-insensitive volumes can open e.g. "Drafts" as "drafts".
        // Ignoring that spelling would silently lose data on restore.
        let lower = first.to_ascii_lowercase();
        let runtime = DIRS.contains(&lower.as_str());
        let suffix = DATABASES.iter().find_map(|db| lower.strip_prefix(*db));
        let database = if source {
            matches!(suffix, Some("" | "-wal"))
        } else {
            suffix == Some(".image")
        };
        let journal = suffix == Some("-journal");
        ensure!(
            !(runtime || database || journal) || first == lower,
            "专用目录或数据库名称的大小写不一致，请先在原工作台确认规范名称"
        );
        if !runtime && !database {
            ensure!(source, "快照出现未登记文件或目录");
            if journal {
                let meta = top.path().symlink_metadata()?;
                ensure!(
                    meta.is_file() && meta.len() == 0,
                    "检测到未完成的 SQLite 回滚日志，请先在原版安全关闭后重试"
                );
            }
            continue;
        }
        let mut walk = walkdir::WalkDir::new(top.path())
            .follow_links(false)
            .follow_root_links(false)
            .into_iter();
        while let Some(item) = walk.next() {
            let entry = item.context("无法读取数据文件，请检查权限")?;
            let path = entry.path();
            let component = entry.file_name().to_str().context("存在无法迁移的文件名")?;
            if skip(component) {
                ensure!(source, "快照内含禁止复制的 Git、凭据或缓存文件");
                inv.omitted += 1;
                if entry.file_type().is_dir() {
                    walk.skip_current_dir();
                }
                continue;
            }
            ensure!(
                entry.depth() < 128 && safe_name(component),
                "目录层级过深或含不兼容文件名"
            );
            let meta = path.symlink_metadata()?;
            ensure!(
                !linked_meta(&meta),
                if first == "recovery" {
                    "恢复区含链接或目录联接，无法自动迁移。请保留原目录，先在原工作台核对这个恢复条目。"
                } else {
                    "数据目录含链接或目录联接，无法保证只复制授权文件"
                }
            );
            ensure!(
                entry.depth() != 0 || meta.is_dir() == runtime,
                "专用目录或数据库类型不正确"
            );
            ensure!(
                meta.is_dir() == entry.file_type().is_dir() && path.canonicalize()? == path,
                "文件在读取期间变化或路径越界"
            );
            let relative = path.strip_prefix(root)?;
            let key = relative.to_str().context("无效路径")?.replace('\\', "/");
            ensure!(
                paths.insert(key.to_lowercase()) && paths.len() <= 200_000,
                "存在大小写同名项，或文件数量超过 20 万"
            );
            let to = copy.map(|dest| dest.join(relative));
            if meta.is_dir() {
                if let Some(to) = to {
                    directory(&to)?;
                }
                inv.entries.insert(key, json!({"directory":true}));
            } else {
                inv.read_file(path, to.as_deref(), &key)?;
            }
        }
    }
    let index = if source {
        "index.sqlite3"
    } else {
        "index.sqlite3.image"
    };
    ensure!(inv.entries.contains_key(index), "缺少 MySkills 索引数据库");
    if source {
        ensure!(
            !inv.entries.contains_key("lab.sqlite3-wal") || inv.entries.contains_key("lab.sqlite3"),
            "实验数据库缺失，无法仅从日志迁移"
        );
    }
    Ok(inv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_refuses_case_aliases_alone_and_beside_the_canonical_entry() -> Result<()> {
        let names = DIRS.iter().map(|s| s.to_string()).chain(
            DATABASES
                .iter()
                .flat_map(|db| ["", "-wal", "-journal"].map(|suffix| format!("{db}{suffix}"))),
        );
        for name in names {
            let tmp = tempfile::tempdir()?;
            let src = tmp.path().canonicalize()?;
            if name != "index.sqlite3" {
                fs::write(src.join("index.sqlite3"), "index")?;
            }
            let add = |path: &Path| {
                if DIRS.contains(&name.as_str()) {
                    fs::create_dir(path)
                } else {
                    fs::write(path, [])
                }
            };
            add(&src.join(name.to_ascii_uppercase()))?;
            let refused = || {
                assert!(
                    matches!(collect(&src, None, true), Err(err) if err.to_string().contains("大小写")),
                    "{name}"
                );
            };
            refused();
            // On case-sensitive volumes the alias can coexist with the actual entry.
            let canonical = src.join(&name);
            if !canonical.try_exists()? {
                add(&canonical)?;
                refused();
            }
        }
        Ok(())
    }

    #[test]
    fn migration_excludes_mixed_case_secrets_and_rejects_them_in_an_archive() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let src = root.join("source");
        let dest = root.join("copy");
        fs::create_dir_all(src.join("drafts/.GiT"))?;
        fs::create_dir(&dest)?;
        fs::write(src.join("index.sqlite3"), "index")?;
        fs::write(src.join("drafts/.GiT/config"), "private")?;
        fs::write(src.join("drafts/Credentials.JSON"), "private")?;
        fs::write(src.join("drafts/.NETRC"), "private")?;
        fs::write(src.join("drafts/credentials.example.json"), "sample")?;
        let inv = collect(&src, Some(&dest), true)?;
        assert_eq!((inv.files, inv.omitted), (2, 3));
        assert_eq!(fs::read_dir(dest.join("drafts"))?.count(), 1);
        assert_eq!(
            fs::read_to_string(dest.join("drafts/credentials.example.json"))?,
            "sample"
        );
        fs::rename(dest.join("index.sqlite3"), dest.join("index.sqlite3.image"))?;
        collect(&dest, None, false)?;
        fs::write(dest.join("drafts/.NETRC"), "private")?;
        assert!(collect(&dest, None, false).is_err());
        Ok(())
    }
}
