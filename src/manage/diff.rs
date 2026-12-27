//! Compare exactly the portable files covered by catalog::fingerprint. Never
//! present unverified text, even if a package changes while the preview loads.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

#[derive(Debug)]
pub struct PackageDiff {
    pub files: Vec<FileChange>,
    pub unchanged: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub struct FileSignature {
    pub bytes: u64,
    pub executable: bool,
    pub hash: String,
    binary: bool,
}
#[derive(Debug)]
pub struct FileChange {
    pub path: String,
    pub before: Option<FileSignature>,
    pub after: Option<FileSignature>,
    pub binary: bool,
    pub lines: Vec<ChangedLine>,
    pub notice: String,
}
impl FileChange {
    pub fn permission_changed(&self) -> bool {
        matches!((&self.before, &self.after), (Some(a), Some(b)) if a.executable != b.executable)
    }
    pub fn content_changed(&self) -> bool {
        self.before.as_ref().map(|s| &s.hash) != self.after.as_ref().map(|s| &s.hash)
    }
}
#[derive(Debug)]
pub struct ChangedLine {
    pub added: bool,
    pub number: usize,
    pub text: String,
}

fn read_file(root: &Path, rel: &str, max: u64) -> Result<Vec<u8>> {
    let path = root.join(rel);
    ensure!(
        !linked(&path)? && path.is_file() && path.canonicalize()? == path,
        "比较时文件位置发生变化，请重新扫描"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= max, "文件超出读取限制");
    Ok(bytes)
}

// Recheck the portable file list and metadata after reading both packages.
// Content is hashed once. This also catches a replacement of the first file
// while the last one is being read, even if both have the same length.
fn stamp(root: &Path, entries: &[(String, bool)]) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    for (rel, executable) in entries {
        let path = root.join(rel);
        let meta = crate::store::regular(&path)?;
        h.update(rel.as_bytes());
        h.update([0, *executable as u8]);
        h.update(meta.len().to_le_bytes());
        h.update(format!("{:?}", meta.modified()?).as_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            h.update(meta.dev().to_le_bytes());
            h.update(meta.ino().to_le_bytes());
            h.update(meta.ctime().to_le_bytes());
            h.update(meta.ctime_nsec().to_le_bytes());
        }
        #[cfg(windows)]
        for part in owned_windows_entry(&path, &meta)? {
            h.update(part.to_le_bytes());
        }
    }
    Ok(h.finalize().into())
}

struct Manifest {
    files: BTreeMap<String, FileSignature>,
    stamp: Option<[u8; 32]>,
}

impl Manifest {
    fn verify(&self, root: &Path) -> Result<()> {
        if let Some(expected) = self.stamp {
            ensure!(
                expected == stamp(root, &bundle(root)?)?,
                "比较时文件已变化，请重新扫描"
            );
        }
        Ok(())
    }
}

fn manifest(root: &Path, version: &str, guarded: bool) -> Result<Manifest> {
    let entries = bundle(root)?;
    let stamp = guarded.then(|| stamp(root, &entries)).transpose()?;
    let mut files = BTreeMap::new();
    let mut package = Sha256::new();
    for (rel, executable) in entries {
        let data = read_file(root, &rel, 32 * 1024 * 1024)?;
        let hash = Sha256::digest(&data);
        package.update(rel.as_bytes());
        package.update([0, executable as u8]);
        package.update(hash);
        let binary = std::str::from_utf8(&data).is_err()
            || data
                .iter()
                .any(|b| *b < 32 && !matches!(b, b'\t' | b'\n' | b'\r'));
        files.insert(
            rel,
            FileSignature {
                bytes: data.len() as u64,
                executable,
                hash: format!("{hash:x}"),
                binary,
            },
        );
    }
    ensure!(
        format!("{:x}", package.finalize()) == version,
        "整包内容或执行位已变化，请重新扫描"
    );
    Ok(Manifest { files, stamp })
}

// Bound both the amount of text kept by the dialog and the quadratic part
// of the line alignment. File names, status, hashes and modes are never cut.
struct Budget {
    bytes: u64,
    lines: usize,
    cells: usize,
}

fn safe_text(root: &Path, rel: &str, file: Option<&FileSignature>) -> Result<String> {
    let Some(file) = file else {
        return Ok(String::new());
    };
    let data = read_file(root, rel, file.bytes)?;
    ensure!(
        format!("{:x}", Sha256::digest(&data)) == file.hash,
        "比较时文件已变化，请重新扫描"
    );
    let s = std::str::from_utf8(&data)?;
    if s.contains("-----BEGIN") && s.contains("PRIVATE KEY-----") {
        return Ok("[私钥内容已遮蔽]".to_owned());
    }
    Ok(redact(s))
}

fn changed_lines(before: &str, after: &str, budget: &mut Budget, file: &mut FileChange) {
    let (a, b) = (
        before.lines().collect::<Vec<_>>(),
        after.lines().collect::<Vec<_>>(),
    );
    let prefix = a.iter().zip(&b).take_while(|(l, r)| l == r).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    let (a, b) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);
    if a.is_empty() && b.is_empty() {
        file.notice = "仅换行格式、空文件或遮蔽后的内容不同，请核对文件摘要。".into();
        return;
    }
    let width = b.len() + 1;
    let cells = (a.len() + 1).saturating_mul(width);
    let mut lcs = vec![];
    if !a.is_empty() && !b.is_empty() {
        if cells <= budget.cells {
            budget.cells -= cells;
            lcs.resize(cells, 0usize);
            for i in (0..a.len()).rev() {
                for j in (0..b.len()).rev() {
                    let k = i * width + j;
                    lcs[k] = if a[i] == b[j] {
                        1 + lcs[k + width + 1]
                    } else {
                        lcs[k + width].max(lcs[k + 1])
                    };
                }
            }
        } else {
            file.notice = "改动范围较大，按整段展示。".into();
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        if budget.lines == 0 {
            file.notice = "超过预览行数上限，余下改动请在原文件中核对。".into();
            break;
        }
        let k = i * width + j;
        let added = i == a.len() || (j < b.len() && !lcs.is_empty() && lcs[k + 1] > lcs[k + width]);
        let (offset, raw) = if added {
            j += 1;
            (j, b[j - 1])
        } else {
            i += 1;
            (i, a[i - 1])
        };
        let mut text: String = raw.chars().take(1000).collect();
        if text.len() != raw.len() {
            text.push('…');
            file.notice = "超长行仅展示前 1,000 字符。".into();
        }
        file.lines.push(ChangedLine {
            added,
            number: prefix + offset,
            text,
        });
        budget.lines -= 1;
    }
}

pub fn compare_packages(store: &Store, before: &Value, after: &Value) -> Result<PackageDiff> {
    compare(store, before, after, true)
}

pub(crate) fn compare_metadata(
    store: &Store,
    before: &Value,
    after: &Value,
) -> Result<PackageDiff> {
    compare(store, before, after, false)
}

fn compare(
    store: &Store,
    before: &Value,
    after: &Value,
    include_text: bool,
) -> Result<PackageDiff> {
    let index = indexed_packages(store)?;
    let config = store.config()?;
    let checked = |skill: &Value| -> Result<PathBuf> {
        let current = index
            .get(text(&skill["id"]))
            .context("未找到索引，请重新扫描")?;
        adoption::matches_index(skill, current)?;
        ensure!(
            scoped(store, &config, &current["locations"][0]),
            "来源已停用，请检查读取范围"
        );
        source(current)
    };
    let (left, right) = (checked(before)?, checked(after)?);
    let first = manifest(&left, text(&before["version"]), !include_text)?;
    if left == right {
        ensure!(
            before["version"] == after["version"],
            "比较时文件已变化，请重新扫描"
        );
        first.verify(&left)?;
        ensure!(store.config()? == config, "读取范围已变化，请重新核对");
        return Ok(PackageDiff {
            files: vec![],
            unchanged: first.files.len(),
        });
    }
    let second = manifest(&right, text(&after["version"]), !include_text)?;
    first.verify(&left)?;
    second.verify(&right)?;
    let (mut a, mut b) = (first.files, second.files);
    let paths = a.keys().chain(b.keys()).cloned().collect::<BTreeSet<_>>();
    // Always give the entrypoint first use of the text budget.
    let mut paths = paths.into_iter().collect::<Vec<_>>();
    paths.sort_by_key(|name| name != "SKILL.md");
    let mut diff = PackageDiff {
        files: vec![],
        unchanged: 0,
    };
    let mut budget = Budget {
        bytes: 4 * 1024 * 1024,
        lines: 16_000,
        cells: 2_000_000,
    };
    for path in paths {
        let (before, after) = (a.remove(&path), b.remove(&path));
        if before == after {
            diff.unchanged += 1;
            continue;
        }
        let binary = before.iter().chain(&after).any(|s| s.binary);
        let mut file = FileChange {
            path,
            before,
            after,
            binary,
            lines: vec![],
            notice: String::new(),
        };
        if include_text && !binary && file.content_changed() {
            let size: u64 = file.before.iter().chain(&file.after).map(|s| s.bytes).sum();
            if size > budget.bytes
                || budget.lines == 0
                || file
                    .before
                    .iter()
                    .chain(&file.after)
                    .any(|s| s.bytes > 1024 * 1024)
            {
                file.notice = "文本超过单文件 1 MiB 或整包预览限额，仅展示大小与摘要。".into();
            } else {
                budget.bytes -= size;
                let old = safe_text(&left, &file.path, file.before.as_ref())?;
                let new = safe_text(&right, &file.path, file.after.as_ref())?;
                changed_lines(&old, &new, &mut budget, &mut file);
            }
        }
        diff.files.push(file);
    }
    ensure!(store.config()? == config, "读取范围已变化，请重新核对");
    Ok(diff)
}
