//! An upstream is a separately chosen origin. Never infer it from a backup.
use super::*;
use crate::{
    catalog,
    store::{Store, meta, write_meta},
};

pub struct Preview {
    pub commit: String,
    pub changes: Vec<String>,
    pub skipped: Vec<String>,
    pub local: String,
    pub incoming: String,
    pub scripts: usize,
    slug: String,
    version: String,
    pack: Files,
}
pub fn binding(db: &Store, id: &str) -> Result<Value> {
    meta(&db.db()?, &format!("upstream/{id}"), Value::Null)
}
pub fn unbind(db: &Store, id: &str) -> Result<()> {
    write_meta(&db.db()?, &format!("upstream/{id}"), &Value::Null)
}
pub fn check(db: &Store, skill: &Value, url: &str, branch: &str, path: &str) -> Result<Preview> {
    let root = catalog::source(skill)?;
    let version = field(skill, "version");
    let slug = field(skill, "slug");
    ensure!(
        valid_segment(slug) && !excluded(slug),
        "技能目录名不适用于跨平台草稿"
    );
    ensure!(
        !version.is_empty() && catalog::fingerprint(&root) == version,
        "本机包已更改，请先重新扫描"
    );
    let mut r = target(url)?;
    ensure!(branch.split('/').all(valid_segment), "请检查发布分支");
    ensure!(
        path.is_empty() || (!excluded(path) && path.split('/').all(valid_segment)),
        "请选择仓库中的相对技能目录"
    );
    r["branch"] = json!(branch);
    r["path"] = json!(path);
    let tmp = tempfile::tempdir_in(&db.data)?;
    let cwd = tmp.path();
    git(cwd, &["init", "--bare", "-q"])?;
    let commit = head(cwd, &r)?;
    ensure!(!commit.is_empty(), "上游没有这个分支");
    git(
        cwd,
        &[
            "fetch",
            "--no-tags",
            "--depth=1",
            "--no-recurse-submodules",
            url,
            &format!("refs/heads/{branch}"),
        ],
    )?;
    ensure!(
        git(cwd, &["rev-parse", "FETCH_HEAD"])? == commit,
        "分支已变动，请重新检查"
    );
    let tree = if path.is_empty() {
        commit.clone()
    } else {
        format!("{commit}:{path}")
    };
    let listing = git(cwd, &["ls-tree", "-r", "-l", "-z", &tree])?;
    let mut batch = String::new();
    let mut files = Vec::new();
    let mut size = 0;
    for record in listing.split_terminator('\0') {
        let (meta, name) = record.split_once('\t').context("文件列表不完整")?;
        let mut parts = meta.split_whitespace();
        let mode = parts.next().context("文件模式无效")?;
        ensure!(
            parts.next() == Some("blob") && matches!(mode, "100644" | "100755") && !excluded(name),
            "含有链接、保留路径或子模块，不能直接导入"
        );
        let oid = parts.next().context("缺少对象编号")?;
        let len = parts.next().context("缺少文件长度")?.parse::<usize>()?;
        ensure!(
            len <= LIMIT && size + len <= 10 * LIMIT && files.len() < 2000,
            "上游包超出大小或文件数量限制"
        );
        size += len;
        batch.push_str(oid);
        batch.push('\n');
        files.push((name, mode, len, oid));
    }
    ensure!(
        files.iter().any(|(n, _, _, _)| *n == "SKILL.md"),
        "指定的目录没有 SKILL.md"
    );
    let raw = git_raw(cwd, &["cat-file", "--batch"], batch.as_bytes())?;
    let mut rest = raw.as_slice();
    let mut pack = Files::new();
    let mut scripts = 0;
    for (name, mode, len, oid) in files {
        let prefix = format!("{oid} blob {len}\n");
        let bytes = rest
            .strip_prefix(prefix.as_bytes())
            .context("对象身份不符")?;
        ensure!(bytes.len() > len && bytes[len] == b'\n', "对象内容不完整");
        let blob = &bytes[..len];
        ensure!(
            !sensitive(blob),
            "上游包含疑似敏感字段、二进制或外部资源，无法安全导入"
        );
        if mode == "100755" || name.starts_with("scripts/") {
            scripts += 1
        }
        pack.insert(name.into(), (mode.into(), blob.to_vec()));
        rest = &bytes[len + 1..];
    }
    let (local, skipped) = snapshot(&root)?;
    let mut changes = Vec::new();
    for (name, entry) in &pack {
        if local.get(name) != Some(entry) {
            changes.push(format!(
                "{}  {name}",
                if local.contains_key(name) {
                    "修改"
                } else {
                    "新增"
                }
            ));
        }
    }
    for name in local.keys().filter(|n| !pack.contains_key(*n)) {
        changes.push(format!("仅本机  {name}"))
    }
    let incoming = String::from_utf8(pack["SKILL.md"].1.clone())?;
    ensure!(!incoming.trim().is_empty(), "上游入口为空");
    let local = catalog::preview(skill, "SKILL.md")?;
    write_meta(&db.db()?, &format!("upstream/{}", field(skill, "id")), &r)?;
    Ok(Preview {
        commit,
        changes,
        skipped: skipped.paths,
        local,
        incoming: catalog::redact(&incoming),
        scripts,
        slug: slug.into(),
        version: version.into(),
        pack,
    })
}
impl Preview {
    pub fn save(self, db: &Store, skill: &Value) -> Result<String> {
        ensure!(
            self.slug == field(skill, "slug")
                && catalog::fingerprint(&catalog::source(skill)?) == self.version,
            "来源已变动，需重新检查"
        );
        let tmp = tempfile::tempdir_in(&db.data)?;
        let root = tmp.path().join(&self.slug);
        for (name, (_mode, content)) in self.pack {
            let path = root.join(name);
            fs::create_dir_all(path.parent().context("无效的草稿路径")?)?;
            let mut f = fs::File::create_new(path)?;
            f.write_all(&content)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                f.set_permissions(fs::Permissions::from_mode(if _mode == "100755" {
                    0o700
                } else {
                    0o600
                }))?;
            }
        }
        let fingerprint = catalog::fingerprint(&root);
        ensure!(!fingerprint.is_empty(), "该包未通过技能安全检查");
        let drafts = db.data.join("drafts");
        owned_directory(&drafts)?;
        let target = drafts.join(nonce()?);
        fs::rename(tmp.path(), &target)?;
        let path = target.join(&self.slug).canonicalize()?;
        ensure!(catalog::fingerprint(&path) == fingerprint, "草稿回读失败");
        Ok(catalog::key(&path.to_string_lossy()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_explicit_remote_and_save_reviewed_commit_only() -> Result<()> {
        let t = tempfile::tempdir()?;
        let db = Store::new(t.path().into(), t.path().join("data"))?;
        let local = t.path().join(".codex/skills/example");
        fs::create_dir_all(&local)?;
        fs::write(local.join("SKILL.md"), "old")?;
        let skill = db.inventory()?.remove(0);
        let origin = t.path().join("origin");
        fs::create_dir_all(origin.join("packages/example"))?;
        git(&origin, &["init", "-b", "main"])?;
        fs::write(origin.join("packages/example/SKILL.md"), "new")?;
        git(&origin, &["add", "."])?;
        git(&origin, &["commit", "-m", "test"])?;
        let address = origin.to_str().unwrap();
        assert!(check(&db, &skill, address, "main", "../packages").is_err());
        let plan = check(&db, &skill, address, "main", "packages/example")?;
        assert_eq!(plan.changes.len(), 1);
        let draft = plan.save(&db, &skill)?;
        let rows = db.inventory()?;
        let saved = rows.iter().find(|s| s["id"] == draft).unwrap();
        assert_eq!(catalog::preview(saved, "SKILL.md")?, "new");
        assert_eq!(fs::read_to_string(local.join("SKILL.md"))?, "old");
        Ok(())
    }
}
