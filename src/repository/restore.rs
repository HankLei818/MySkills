//! One-shot restore reviews. Repeat every verification on confirmation, then
//! publish fresh draft batches without ever checking out a remote working tree.
use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
struct Review {
    connection: String,
    oid: String,
    keys: BTreeSet<String>,
    current: bool,
    batches: BTreeMap<String, String>,
    digest: String,
}
static REVIEWS: LazyLock<Mutex<HashMap<String, (Instant, Review)>>> =
    LazyLock::new(Default::default);

fn review(body: &Value) -> Result<Review> {
    let keys: BTreeSet<String> = serde_json::from_value(body["keys"].clone())?;
    ensure!(
        !keys.is_empty() && keys.len() <= 2000,
        "请先选择要恢复的技能，每次最多 2000 项"
    );
    let mut batches = BTreeMap::new();
    for k in &keys {
        batches.insert(k.clone(), nonce()?);
    }
    Ok(Review {
        oid: field(body, "oid").to_owned(),
        current: body["current"] == true,
        keys,
        batches,
        ..Default::default()
    })
}
fn verify(cwd: &Path, r: &Value, request: &Review) -> Result<(Value, BTreeMap<String, Files>)> {
    let oid = &request.oid;
    ensure!(
        oid.len() == 40 && oid.bytes().all(|c| c.is_ascii_hexdigit()),
        "提交标识不正确"
    );
    let platform = metadata(cwd, r)?;
    let head = fetch(cwd, r)?;
    if request.current {
        ensure!(head == *oid, "远端已变化，请重新预览");
    } else {
        let path = format!("{}/{MANIFEST}", field(r, "path"));
        ensure!(
            !head.is_empty()
                && git(cwd, &["log", "-n", "40", "--format=%H", &head, "--", &path])?
                    .lines()
                    .any(|id| id == oid),
            "提交已不可用，请重新读取历史"
        );
    }
    let (packs, tree, coverage, packages) = remote(cwd, r, oid)?;
    let mut items = BTreeMap::new();
    let mut rows = Vec::new();
    let mut total = 0usize;
    let mut reports = json!({});
    for key in &request.keys {
        let entry = packs.get(key).context("技能不在清单中")?;
        let files = read_pack(cwd, &tree, key, entry)?;
        total += files.values().map(|(_, bytes)| bytes.len()).sum::<usize>();
        ensure!(total <= 50 * LIMIT, "本批次超出 100 MiB，请分批恢复");
        let mut row = packages[key].clone();
        row["batch"] = json!(request.batches[key]);
        row["key"] = json!(key);
        row["coverage"] = coverage[key].clone();
        row["files"] = json!(entry);
        row["missingScripts"] = json!(migration::missing_scripts(&files)?);
        row["executable"] = json!(
            entry
                .iter()
                .filter_map(|(name, (mode, _))| (mode == "100755").then_some(name))
                .collect::<Vec<_>>()
        );
        reports[key] = coverage[key].clone();
        items.insert(key.clone(), files);
        rows.push(row);
    }
    Ok((
        json!({"head":head,"oid":oid,"platform":platform,"rows":rows,"coverage":reports,"size":total}),
        items,
    ))
}

fn digest(r: &Value, data: &Path, info: &Value) -> Result<String> {
    Ok(sha(&serde_json::to_vec(&(binding(r), data, info))?))
}

pub(super) fn preview(cwd: &Path, r: &Value, data: &Path, body: &Value) -> Result<Value> {
    let mut request = review(body)?;
    request.connection = digest(r, data, &Value::Null)?;
    let (mut info, _) = verify(cwd, r, &request)?;
    request.digest = digest(r, data, &info)?;
    let token = nonce()?;
    let mut pending = REVIEWS
        .lock()
        .map_err(|_| anyhow!("恢复状态不可用，请重启"))?;
    pending.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(600));
    pending.insert(token.clone(), (Instant::now(), request));
    info["token"] = json!(token);
    Ok(info)
}

pub(super) fn write_package(dir: &Path, files: &Files) -> Result<()> {
    for (name, (_mode, bytes)) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().context("无效相对路径")?)?;
        let mut file = fs::File::create_new(&path)?;
        file.write_all(bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(if _mode == "100755" {
                0o700
            } else {
                0o600
            }))?;
        }
    }
    let (actual, skipped) = snapshot(&dir.canonicalize()?)?;
    ensure!(
        skipped.paths.is_empty()
            && actual.len() == files.len()
            && files.iter().all(|(k, (mode, bytes))| actual
                .get(k)
                .is_some_and(|(m, b)| b == bytes && (!cfg!(unix) || m == mode))),
        "草稿文件、权限或目录名与清单不符，已停止"
    );
    Ok(())
}
pub(super) fn apply(cwd: &Path, r: &mut Value, data: &Path, body: &Value) -> Result<Value> {
    let reviewed = body.get("token").is_some();
    let request = if reviewed {
        ensure!(body["confirm"] == true, "请先核对恢复预览和原名映射");
        let (when, request) = REVIEWS
            .lock()
            .map_err(|_| anyhow!("恢复状态不可用，请重启"))?
            .remove(field(body, "token"))
            .context("请重新预览恢复内容")?;
        ensure!(
            when.elapsed() < Duration::from_secs(600)
                && request.connection == digest(r, data, &Value::Null)?,
            "恢复计划已过期，请重新预览"
        );
        request
    } else {
        // Compatibility with callers that already selected a concrete v2 commit.
        ensure!(
            body["metadata"] != true && body["mapping"].is_null(),
            "请先预览后再确认分类与名称"
        );
        review(body)?
    };
    let (info, mut files) = verify(cwd, r, &request)?;
    ensure!(
        !reviewed || digest(r, data, &info)? == request.digest,
        "连接、提交或清单已变化，请重新预览"
    );
    let drafts = data.join("drafts");
    let tmp = tempfile::tempdir_in(data.join("git"))?;
    let mut items = Vec::new();
    let mut labels = Vec::new();
    for row in list(&info["rows"]) {
        let key = field(row, "key");
        let slug = if row["legacy"] == true {
            ensure!(reviewed, "旧清单缺少原名，请预览并确认每个独立草稿的目录名");
            field(&body["mapping"], key)
        } else {
            ensure!(body["mapping"][key].is_null(), "新版目录名由清单确定");
            field(row, "slug")
        };
        ensure!(portable::valid_slug(slug), "请确认每个旧版技能的安全目录名");
        let batch = field(row, "batch");
        let path = drafts.join(batch).join(slug);
        let contents = files.remove(key).context("恢复内容缺失")?;
        write_package(&tmp.path().join(batch).join(slug), &contents)?;
        items.push(
            json!({"key":key,"slug":slug,"batch":batch,"portableId":row["portableId"],
            "digest":row["digest"],"path":path,"executable":row["executable"],
                "files":row["files"],"coverage":row["coverage"],"missingScripts":row["missingScripts"]}),
        );
    }
    // Preflight *all* destinations first, then rely on OS no-replace even if
    // some other process creates a path between this check and publication.
    owned_directory(&drafts)?;
    for batch in request.batches.values() {
        ensure!(
            matches!(fs::symlink_metadata(drafts.join(batch)),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
            "草稿目录已被占用，请重新预览后另建"
        );
    }
    ensure!(
        head(cwd, r)? == info["head"],
        "恢复期间远端已变化，请重新预览"
    );
    for (i, item) in items.iter_mut().enumerate() {
        ensure!(!linked(&drafts)?, "草稿目录已变化，请重试");
        let batch = field(item, "batch");
        crate::recovery::move_new(&tmp.path().join(batch), &drafts.join(batch)).with_context(
            || format!("草稿目录受限或已占用。已取回 {i} 项，请检查本机草稿后重试"),
        )?;
        let path = Path::new(field(item, "path")).canonicalize()?;
        let id = crate::catalog::key(&path.to_string_lossy());
        item["id"] = json!(id);
        item["targetIdentity"] = json!(crate::manage::package_identity(&path).ok());
        let row = &info["rows"][i];
        r["restoredPackages"][&id] =
            json!({"key":item["key"],"portableId":item["portableId"],"coverage":row["coverage"]});
        if body["metadata"] == true && (row.get("group").is_some() || row.get("tags").is_some()) {
            labels.push((
                id,
                json!({"group":field(row,"group"),"tags":list(&row["tags"])}),
            ));
        }
    }
    if !labels.is_empty() {
        crate::organize::restore_labels(data, &labels)
            .context("已取回独立草稿，分类或标签未写入，请核对后再演练")?;
    }
    if info["platform"]["platformId"].is_u64() {
        r["private"] = info["platform"]["private"].clone();
        r["platformId"] = info["platform"]["platformId"].clone();
    }
    r["lastRestore"] = json!(Utc::now().timestamp());
    r["restoredHead"] = info["oid"].clone();
    r["restoreBinding"] = json!(binding(r));
    for item in &items {
        let id = field(item, "id");
        r["restoredPackages"][id]["origin"] = json!({"binding":r["restoreBinding"],"oid":info["oid"],
            "digest":item["digest"],"portableId":item["portableId"],"id":id});
    }
    let path = if items.len() == 1 {
        drafts.join(field(&items[0], "batch"))
    } else {
        drafts
    };
    Ok(
        json!({"batch":items[0]["batch"],"path":path,"count":items.len(),"items":items,
        "coverage":info["coverage"],"oid":info["oid"],"labels":labels.len()}),
    )
}
