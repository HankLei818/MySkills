//! A one-session, anonymous public repository. Filtering, intersections with
//! local skills and file previews never reach the Git transport.
use super::*;
use crate::{
    catalog,
    store::{Store, write_meta},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
mod review;
mod transport;

const TTL: Duration = Duration::from_secs(600);
fn active(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Relaxed), "社区查询已取消");
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    repo: Value,
}
impl Source {
    /// Intentionally no default, persisted activation or fallback to credentials.
    pub fn new(enabled: bool, url: &str, branch: &str) -> Result<Self> {
        ensure!(enabled, "请先启用本次公开仓库来源");
        let url = url.trim().trim_end_matches('/');
        let branch = branch.trim();
        ensure!(
            url.starts_with("https://") && url.len() <= 512 && !SECRET.is_match(url),
            "只接受不含凭据的 GitHub 或 GitLab 公开仓库 HTTPS 地址"
        );
        let mut repo = target(url)?;
        let host = field(&repo, "host");
        let name = field(&repo, "name");
        let count = name.split('/').count();
        ensure!(
            (host == "github.com" && count == 2
                || host == "gitlab.com" && (2..=16).contains(&count))
                && !name.ends_with(".git")
                && name.split('/').all(|s| !s.starts_with('.')),
            "只支持 github.com 或 gitlab.com 上的公开仓库根地址"
        );
        ensure!(
            branch.len() <= 180 && branch.split('/').all(valid_segment) && !SECRET.is_match(branch),
            "分支名称无效，请填 main 等已有分支"
        );
        repo["url"] = json!(format!("https://{host}/{name}.git"));
        repo["branch"] = json!(branch);
        Ok(Self { repo })
    }
    pub fn url(&self) -> &str {
        field(&self.repo, "url")
    }
    pub fn branch(&self) -> &str {
        field(&self.repo, "branch")
    }
}

struct Blob {
    oid: String,
    mode: String,
    len: usize,
}
impl Blob {
    fn safe(&self) -> bool {
        matches!(self.mode.as_str(), "100644" | "100755")
            && self.len <= LIMIT
            && self.oid.len() == 40
            && self.oid.bytes().all(|c| c.is_ascii_hexdigit())
    }
}
/// The only cache is a private temporary bare Git repository. Closing the
/// result (or disabling the source) removes it along with all unchosen files.
pub struct Catalog {
    cache: Arc<tempfile::TempDir>,
    source: Source,
    commit: String,
    started: Instant,
    tree: BTreeMap<String, Blob>,
    rows: Vec<Value>,
    omitted: usize,
    updated: Option<i64>,
}
pub struct Inspection {
    cache: Arc<tempfile::TempDir>,
    source: Source,
    started: Instant,
    details: Value,
    files: Files,
}

fn blobs(cwd: &Path, entries: &[(&str, &Blob)], stop: &AtomicBool) -> Result<Files> {
    active(stop)?;
    let mut batch = String::new();
    let mut size = 0usize;
    for (_, obj) in entries {
        ensure!(
            obj.safe() && size + obj.len <= 10 * LIMIT,
            "含链接、子模块或超限文件，不能取回"
        );
        size += obj.len;
        batch.push_str(&obj.oid);
        batch.push('\n');
    }
    let mut output = Files::new();
    if batch.is_empty() {
        return Ok(output);
    }
    let raw = git_raw(cwd, &["cat-file", "--batch"], batch.as_bytes())?;
    let mut rest = raw.as_slice();
    for (name, obj) in entries {
        active(stop)?;
        let header = format!("{} blob {}\n", obj.oid, obj.len);
        let data = rest
            .strip_prefix(header.as_bytes())
            .context("对象身份或类型异常")?;
        ensure!(data.get(obj.len) == Some(&b'\n'), "文件内容不完整");
        output.insert(
            (*name).to_owned(),
            (obj.mode.clone(), data[..obj.len].to_vec()),
        );
        rest = &data[obj.len + 1..];
    }
    ensure!(rest.is_empty(), "仓库额外返回了未知内容");
    Ok(output)
}

pub fn query(source: &Source, stop: &AtomicBool) -> Result<Catalog> {
    active(stop)?;
    let tmp = tempfile::tempdir()?;
    let cwd = tmp.path();
    let commit = transport::read(cwd, source, stop)?;
    let mut tree = BTreeMap::new();
    let mut candidates = Vec::new();
    let mut total = 0usize;
    let mut omitted = 0usize;
    let listing = git_raw(cwd, &["ls-tree", "-r", "-l", "-z", &commit], &[])?;
    for line in std::str::from_utf8(&listing)
        .context("包含无法识别的文件名")?
        .split_terminator('\0')
    {
        active(stop)?;
        let (meta, path) = line.split_once('\t').context("仓库清单格式错误")?;
        let mut fields = meta.split_whitespace();
        let mode = fields.next().context("缺少文件模式")?;
        let oid = fields.nth(1).context("缺少对象编号")?;
        let len = fields
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(usize::MAX);
        let item = Blob {
            mode: mode.into(),
            oid: oid.into(),
            len,
        };
        if path == "SKILL.md" || path.ends_with("/SKILL.md") {
            let permitted = path.len() <= 512
                && path.split('/').all(|s| {
                    portable::valid_slug(s) || matches!(s, ".curated" | ".experimental" | ".system")
                });
            if permitted
                && item.safe()
                && len <= 1024 * 1024
                && candidates.len() < 500
                && total + len <= 8 * LIMIT
            {
                candidates.push(path);
                total += len;
            } else {
                omitted += 1;
            }
        }
        ensure!(
            tree.len() < 20_000 && tree.insert(path.to_owned(), item).is_none(),
            "仓库文件过多或路径重复"
        );
    }
    let entries = candidates
        .iter()
        .map(|name| (*name, &tree[*name]))
        .collect::<Vec<_>>();
    let mut rows = Vec::new();
    for (path, (_, bytes)) in blobs(cwd, &entries, stop)? {
        active(stop)?;
        let folder = path.strip_suffix("/SKILL.md").unwrap_or_default();
        let fallback = if folder.is_empty() {
            field(&source.repo, "name")
        } else {
            folder
        };
        let fallback = fallback.rsplit('/').next().unwrap_or_default();
        if let Some(row) = review::summary(folder, fallback, &bytes) {
            rows.push(row)
        } else {
            omitted += 1;
        }
    }
    let updated = git(
        cwd,
        &["log", "-1", "--no-show-signature", "--format=%ct", &commit],
    )?
    .parse::<i64>()
    .ok()
    .filter(|s| *s > 0 && *s <= Utc::now().timestamp());
    active(stop)?;
    Ok(Catalog {
        cache: Arc::new(tmp),
        source: source.clone(),
        commit,
        started: Instant::now(),
        tree,
        rows,
        omitted,
        updated,
    })
}

impl Catalog {
    pub fn rows(&self) -> &[Value] {
        &self.rows
    }
    pub fn omitted(&self) -> usize {
        self.omitted
    }
    pub fn commit(&self) -> &str {
        &self.commit
    }
    pub fn source(&self) -> &Source {
        &self.source
    }
    /// Only catalogue text is inspected here. This method never invokes Git.
    pub fn search(&self, term: &str) -> Vec<usize> {
        let term = term.trim().to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                (term.is_empty()
                    || ["slug", "description", "path"]
                        .iter()
                        .any(|k| field(r, k).to_lowercase().contains(&term)))
                .then_some(i)
            })
            .collect()
    }
    pub fn inspect(&self, index: usize, skills: &[Value], stop: &AtomicBool) -> Result<Inspection> {
        active(stop)?;
        ensure!(self.started.elapsed() < TTL, "来源已过期，请重新查询");
        let row = self.rows.get(index).context("请从当前查询结果选择技能")?;
        let path = field(row, "path");
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let mut selected = Vec::new();
        let mut names = HashSet::new();
        let mut skipped = 0usize;
        for (full, item) in self
            .tree
            .range(prefix.clone()..)
            .take_while(|(p, _)| p.starts_with(&prefix))
        {
            let name = &full[prefix.len()..];
            ensure!(
                item.safe(),
                "包含链接、子模块或单个超过 2 MiB 的文件，已停止"
            );
            if matches!(name, ".gitignore" | ".gitattributes" | ".gitlab-ci.yml")
                || name.starts_with(".github/")
            {
                skipped += 1;
                continue;
            }
            ensure!(
                !excluded(name)
                    && !name.ends_with("/SKILL.md")
                    && names.insert(name.to_lowercase())
                    && name.len() <= 1024
                    && name.split('/').all(|s| s.len() <= 255)
                    && selected.len() < 2000,
                "包含不安全路径、嵌套技能、重名或过多文件，已停止"
            );
            selected.push((name, item));
        }
        let files = blobs(self.cache.path(), &selected, stop)?;
        ensure!(
            files.contains_key("SKILL.md")
                && files.values().all(|(_, b)| !sensitive(b)
                    && std::str::from_utf8(b).is_ok_and(|s| catalog::redact(s) == s)),
            "发现敏感内容、二进制或外部存储指针，无法导入"
        );
        let mut details = review::details(self, row, &files, skills, stop)?;
        details["skipped"] = json!(skipped);
        details["digest"] = json!(digest(&files)?);
        active(stop)?;
        Ok(Inspection {
            cache: self.cache.clone(),
            source: self.source.clone(),
            started: self.started,
            details,
            files,
        })
    }
}

fn digest(files: &Files) -> Result<String> {
    let entry: Entries = files
        .iter()
        .map(|(name, (mode, bytes))| (name.clone(), (mode.clone(), sha(bytes))))
        .collect();
    Ok(sha(&serde_json::to_vec(&entry)?))
}
impl Inspection {
    pub fn details(&self) -> &Value {
        &self.details
    }
    pub fn excerpt(&self, path: &str) -> Result<String> {
        let (_, bytes) = self.files.get(path).context("请选择当前包内的文件")?;
        Ok(catalog::redact(
            &std::str::from_utf8(bytes)?
                .chars()
                .take(8000)
                .collect::<String>(),
        ))
    }
    /// Consumes the exact inspected snapshot. No working tree, install,
    /// source binding for upgrades, model or package script is ever invoked.
    pub fn save(
        self,
        db: &Store,
        source: &Source,
        expected_digest: &str,
        confirmed: bool,
        stop: &AtomicBool,
    ) -> Result<String> {
        active(stop)?;
        ensure!(
            confirmed && self.source == *source && self.started.elapsed() < TTL,
            "来源已关闭、变化或预览过期，请重新检视"
        );
        ensure!(
            expected_digest == field(&self.details, "digest")
                && digest(&self.files)? == expected_digest,
            "文件摘要已变化，请重新检视"
        );
        ensure!(
            crate::access::enabled(&db.config()?, "skills|草稿"),
            "请在读取范围中开启草稿后重试"
        );
        let folder = field(&self.details, "slug");
        ensure!(portable::valid_slug(folder), "目录名不安全");
        let temp = tempfile::tempdir_in(&db.data)?;
        let staged = temp.path().join(folder);
        restore::write_package(&staged, &self.files)?;
        let version = catalog::fingerprint(&staged);
        ensure!(!version.is_empty(), "草稿文件未通过本机校验");
        ensure!(
            transport::head(self.cache.path(), source, stop)? == self.details["commit"],
            "远端分支已变化，请重新查询并检视"
        );
        active(stop)?;
        ensure!(
            crate::access::enabled(&db.config()?, "skills|草稿"),
            "草稿范围已关闭，未写入"
        );
        let drafts = db.data.join("drafts");
        owned_directory(&drafts)?;
        let new = drafts.join(nonce()?);
        crate::recovery::move_new(temp.path(), &new)
            .context("目标已占用或不可写，未覆盖原有内容")?;
        let path = new.join(folder).canonicalize()?;
        ensure!(
            catalog::fingerprint(&path) == version,
            "草稿回读失败，请检查本机草稿"
        );
        let id = catalog::key(&path.to_string_lossy());
        let receipt = json!({"url":source.url(),"branch":source.branch(),"commit":self.details["commit"],
            "path":self.details["path"],"digest":expected_digest,"version":version,"saved":Utc::now().timestamp()});
        write_meta(&db.db()?, &format!("community/{id}"), &receipt)
            .context("草稿已取回，来源记录写入失败，请检查后再试")?;
        Ok(id)
    }
}
#[cfg(test)]
mod tests;
