//! A merge is a new private draft. It never updates either source, records a
//! new common ancestor, executes an incoming file, or writes a Git object.
use super::*;
use crate::{access, catalog, manage, store};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

const CHANGED: &str = "本机或远端已变化，请重新预览";
const CHOICE: &str = "请逐文件选择本机或仓库版本";
const NO_BASE: &str = "无法核实共同版本，仅可查看两份差异";
const LIMITED: &str = "文件缺失或受限，请核对后再合并";

struct Consent {
    since: Instant,
    request: Value,
    seal: String,
}
static REVIEWS: LazyLock<Mutex<HashMap<String, Consent>>> = LazyLock::new(Default::default);

struct Prepared {
    info: Value,
    seal: String,
    local: Files,
    remote: Files,
    source_stamp: String,
}

fn entries(files: &Files) -> Entries {
    files
        .iter()
        .map(|(p, (mode, bytes))| (p.clone(), (mode.clone(), sha(bytes))))
        .collect()
}

// A connection may also be used without an application database. If there is
// an index, never use a stale caller-supplied skill to bypass a revoked scope.
fn permission(data: &Path, loc: &Value) -> Result<String> {
    let path = store::check_database(data, "index.sqlite3")?;
    if !path.try_exists()? {
        return Ok(String::new());
    }
    use rusqlite::{Connection, OpenFlags};
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let config = store::read_config(&db)?;
    let state = store::meta(&db, "setup", Value::Null)?;
    let revision = store::meta(&db, "scan_revision", json!(0))?;
    let source = match field(loc, "scope") {
        "登记" => list(&config["roots"])
            .iter()
            .filter_map(Value::as_str)
            .any(|root| {
                Path::new(field(loc, "path")).starts_with(root)
                    && access::enabled(&config, &format!("folder|{root}"))
            }),
        "项目" | "源码" => access::enabled(&config, "project"),
        _ => access::enabled(&config, &format!("skills|{}", field(loc, "agent"))),
    };
    ensure!(
        state != "restored" && source && access::enabled(&config, "skills|草稿"),
        "来源已停用，保留原位置"
    );
    Ok(sha(&serde_json::to_vec(&(config, state, revision))?))
}

fn source<'a>(
    r: &'a Value,
    skills: &'a [Value],
    id: &str,
) -> Result<(&'a Value, &'a Value, &'a Value)> {
    let pick = list(&r["scope"])
        .iter()
        .find(|s| s["id"] == id)
        .context("技能未在此连接的范围内")?;
    let skill = skills
        .iter()
        .find(|s| s["id"] == id)
        .context("技能已变化，请重新扫描")?;
    let loc = list(&skill["locations"])
        .iter()
        .find(|l| {
            l["agent"] == pick["agent"]
                && l["path"] == pick["path"]
                && l["link"] != true
                && l["broken"] != true
                && l["blocked"] != true
                && l.get("target").is_none_or(|t| *t == pick["target"])
        })
        .context(CHANGED)?;
    ensure!(
        pick["path"] == pick["target"] && portable::valid_slug(field(skill, "slug")),
        CHANGED
    );
    Ok((pick, skill, loc))
}

fn source_stamp(data: &Path, loc: &Value) -> Result<String> {
    let grant = permission(data, loc)?;
    let path = Path::new(field(loc, "path"));
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && !linked(path)?,
        CHANGED
    );
    if let Some(id) = loc.get("targetIdentity") {
        ensure!(*id == manage::package_identity(path)?, CHANGED);
    }
    let drafts = data.join("drafts");
    ensure!(!catalog::linked_if_present(&drafts)?, CHANGED);
    let existing = if drafts.try_exists()? {
        Some(manage::package_identity(&drafts)?)
    } else {
        None
    };
    let dir = manage::package_identity(data)?;
    let stamp = manage::package_stamp(path)?;
    Ok(sha(&serde_json::to_vec(&(
        grant, dir, existing, loc, stamp,
    ))?))
}

fn common(
    cwd: &Path,
    r: &Value,
    pick: &Value,
    head_oid: &str,
    package: &Value,
) -> Result<(String, Entries)> {
    let key = field(pick, "key");
    let id = field(pick, "id");
    let confirmed = &r["mergeBase"][key];
    let origin = if confirmed["id"] == id {
        ensure!(confirmed["digest"] == r["base"][key], NO_BASE);
        confirmed
    } else {
        &r["restoredPackages"][id]["origin"]
    };
    let oid = field(origin, "oid");
    ensure!(
        origin["id"] == id
            && origin["binding"] == binding(r)
            && package["legacy"] != true
            && portable::portable_id(field(package, "portableId"))
            && origin["portableId"] == pick["portableId"]
            && origin["portableId"] == package["portableId"]
            && oid.len() == 40
            && oid.bytes().all(|b| b.is_ascii_hexdigit()),
        NO_BASE
    );
    git(cwd, &["merge-base", "--is-ancestor", oid, head_oid])?;
    let (packs, tree, coverage, packages) = remote(cwd, r, oid)?;
    let base = packs.get(key).context(NO_BASE)?;
    ensure!(
        packages[key]["portableId"] == origin["portableId"]
            && packages[key]["digest"] == origin["digest"]
            && coverage[key]["status"] == "complete",
        NO_BASE
    );
    read_pack(cwd, &tree, key, base)?;
    Ok((oid.to_owned(), base.clone()))
}

fn files(local: &Entries, remote: &Entries, base: Option<&Entries>) -> Vec<Value> {
    let names = local
        .keys()
        .chain(remote.keys())
        .chain(base.into_iter().flat_map(|b| b.keys()))
        .collect::<BTreeSet<_>>();
    let desc = |v: Option<&(String, String)>| {
        v.map(|(mode, hash)| json!({"hash":hash,"executable":mode=="100755"}))
    };
    names.into_iter().map(|path| {
        let a=local.get(path);
        let b=remote.get(path);
        let c=base.and_then(|s|s.get(path));
        let (state,choice)=if base.is_none() {
            ("unknown",None)
        } else if a==b {
            (if a==c{"same"}else{"both"},Some("local"))
        } else if !cfg!(unix) && [b,c].iter().flatten().any(|s|s.0=="100755") {
            ("conflict",None)
        } else if a==c {
            ("remote",Some("remote"))
        } else if b==c {
            ("local",Some("local"))
        } else {
            ("conflict",None)
        };
        json!({"path":path,"state":state,"default":choice,"local":desc(a),"remote":desc(b),"base":desc(c)})
    }).collect()
}

fn prepare(
    cwd: &Path,
    r: &Value,
    data: &Path,
    skills: &[Value],
    request: &Value,
) -> Result<Prepared> {
    let id = field(request, "id");
    let (pick, skill, loc) = source(r, skills, id)?;
    let key = field(pick, "key");
    let stamp = source_stamp(data, loc)?;
    let (local, mut skipped) = snapshot(Path::new(field(pick, "path")))?;
    ensure!(source_stamp(data, loc)? == stamp, CHANGED);
    let current = entries(&local);
    ensure!(
        sha(&serde_json::to_vec(&current)?) == request["local"],
        CHANGED
    );
    let platform = metadata(cwd, r)?;
    let head_oid = fetch(cwd, r)?;
    ensure!(
        !head_oid.is_empty() && head_oid == request["expectedHead"],
        CHANGED
    );
    let (packs, tree, coverage, packages) = remote(cwd, r, &head_oid)?;
    let other = packs.get(key).context(CHANGED)?;
    let incoming = read_pack(cwd, &tree, key, other)?;
    ensure!(
        sha(&serde_json::to_vec(other)?) == request["remote"],
        CHANGED
    );
    skipped.references(&local)?;
    let complete = skipped.paths.is_empty()
        && current.contains_key("SKILL.md")
        && coverage[key]["status"] == "complete"
        && migration::missing_scripts(&incoming)? == 0;
    let base = common(cwd, r, pick, &head_oid, &packages[key]).ok();
    let rows = files(&current, other, base.as_ref().map(|(_, files)| files));
    let info = json!({"id":id,"key":key,"slug":skill["slug"],"head":head_oid,"baseOid":base.as_ref().map(|p| &p.0),
        "files":rows,"complete":complete,"permissionsKnown":cfg!(unix)});
    let seal = sha(&serde_json::to_vec(&(r, data, &info, platform, &stamp))?);
    Ok(Prepared {
        info,
        seal,
        local,
        remote: incoming,
        source_stamp: stamp,
    })
}

pub(super) fn preview(
    cwd: &Path,
    r: &Value,
    data: &Path,
    skills: &[Value],
    body: &Value,
) -> Result<Value> {
    let request = json!({"id":body["id"],"expectedHead":body["expectedHead"],"local":body["local"],"remote":body["remote"]});
    let mut plan = prepare(cwd, r, data, skills, &request)?;
    if plan.info["baseOid"].is_string() && plan.info["complete"] == true {
        let token = nonce()?;
        let mut pending = REVIEWS.lock().map_err(|_| anyhow!(CHANGED))?;
        pending.retain(|_, p| p.since.elapsed() < Duration::from_secs(600));
        ensure!(pending.len() < 128, CHANGED);
        pending.insert(
            token.clone(),
            Consent {
                since: Instant::now(),
                request,
                seal: plan.seal,
            },
        );
        plan.info["token"] = json!(token);
    }
    Ok(plan.info)
}

impl Prepared {
    fn compose(&self, choices: &Value) -> Result<Files> {
        let mut selected: BTreeMap<String, String> =
            serde_json::from_value(choices.clone()).map_err(|_| anyhow!(CHOICE))?;
        let mut result = Files::new();
        let mut names = HashSet::new();
        for row in list(&self.info["files"]) {
            let path = field(row, "path");
            let side = selected.remove(path);
            let origin = match side.as_deref().unwrap_or(field(row, "default")) {
                "local" => &self.local,
                "remote" => &self.remote,
                _ => bail!(CHOICE),
            };
            if let Some(file) = origin.get(path) {
                ensure!(names.insert(path.to_lowercase()), "不安全或重复的技能清单");
                result.insert(path.to_owned(), file.clone());
            }
        }
        ensure!(selected.is_empty(), CHOICE);
        let mut missing = coverage::Exclusions::default();
        missing.references(&result)?;
        ensure!(
            result.contains_key("SKILL.md") && result.len() <= 2000 && missing.paths.is_empty(),
            LIMITED
        );
        Ok(result)
    }
}

pub(super) fn draft(
    cwd: &Path,
    r: &Value,
    data: &Path,
    skills: &[Value],
    body: &Value,
) -> Result<Value> {
    ensure!(body["confirm"] == true, "请先核对恢复预览和原名映射");
    let grant = REVIEWS
        .lock()
        .map_err(|_| anyhow!(CHANGED))?
        .remove(field(body, "token"))
        .context(CHANGED)?;
    ensure!(grant.since.elapsed() < Duration::from_secs(600), CHANGED);
    let plan = prepare(cwd, r, data, skills, &grant.request)?;
    ensure!(
        grant.seal == plan.seal
            && plan.info["baseOid"].is_string()
            && plan.info["complete"] == true,
        CHANGED
    );
    let selected = plan.compose(&body["choices"])?;
    let slug = field(&plan.info, "slug");
    let batch = nonce()?;
    let tmp = tempfile::tempdir_in(data.join("git"))?;
    let root = tmp.path().join(&batch);
    restore::write_package(&root.join(slug), &selected)?;
    let (_, _, loc) = source(r, skills, field(&grant.request, "id"))?;
    let config = data.join("git/connections.json");
    ensure!(
        !linked(&config)? && serde_json::from_slice::<Vec<Value>>(&fs::read(config)?)?.contains(r),
        CHANGED
    );
    ensure!(
        head(cwd, r)? == plan.info["head"] && source_stamp(data, loc)? == plan.source_stamp,
        CHANGED
    );
    let drafts = data.join("drafts");
    owned_directory(&drafts)?;
    let live = drafts.join(&batch);
    crate::recovery::move_new(&root, &live)?;
    let path = live.join(slug).canonicalize()?;
    let id = catalog::key(&path.to_string_lossy());
    Ok(
        json!({"id":id,"slug":slug,"batch":batch,"path":path,"count":selected.len(),"state":"draft","digest":sha(&serde_json::to_vec(&entries(&selected))?)}),
    )
}
