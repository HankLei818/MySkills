//! Versioned, path-independent identities. Never carry a scanner id or source directory into Git.
use super::*;
use std::collections::BTreeSet;

pub(crate) fn valid_slug(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 255 && !name.contains('/') && !excluded(name)
}
pub(super) fn portable_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn dependencies(files: &Entries) -> Vec<&str> {
    files
        .keys()
        .map(String::as_str)
        .filter(|n| *n != "SKILL.md")
        .collect()
}

fn check_labels(package: &Value) -> Result<()> {
    let valid = |s: &str| {
        !s.is_empty()
            && s.trim() == s
            && s.chars().count() <= 32
            && !s.chars().any(char::is_control)
            && !s.starts_with(['/', '~', '\\'])
            && !s.contains(":\\")
            && !SECRET.is_match(s)
            && crate::catalog::redact(s) == s
    };
    ensure!(
        package
            .get("group")
            .is_none_or(|v| v.as_str().is_some_and(|s| valid(s)
                && !matches!(
                    s,
                    "未分类" | "全部分类" | "全部技能" | "我的收藏" | "草稿" | "已归档"
                ))),
        "分类名称受限，请取消上传分类或检查个人路径"
    );
    if let Some(tags) = package.get("tags") {
        let mut seen = HashSet::new();
        ensure!(
            tags.is_array()
                && list(tags).len() <= 24
                && list(tags).iter().all(|v| {
                    v.as_str()
                        .is_some_and(|s| valid(s) && seen.insert(s.to_lowercase()))
                }),
            "标签重复、格式受限或包含个人信息，请检查后重试"
        );
    }
    Ok(())
}

pub(super) fn package(
    skill: &Value,
    id: &str,
    digest: &str,
    files: &Entries,
    labels: bool,
) -> Result<Value> {
    let slug = field(skill, "slug");
    ensure!(
        valid_slug(slug) && portable_id(id),
        "原始名称或可迁移标识无法安全写入"
    );
    let mut out =
        json!({"slug":slug,"portableId":id,"digest":digest,"dependencies":dependencies(files)});
    if labels {
        if !field(skill, "group").is_empty() {
            out["group"] = skill["group"].clone();
        }
        if !list(&skill["tags"]).is_empty() {
            out["tags"] = skill["tags"].clone();
        }
        check_labels(&out)?;
    }
    Ok(out)
}

/// Validate a saved manifest offline, before any repository or draft is opened.
/// Old keys are *suggestions*, never verified original names.
pub fn inspect_manifest(bytes: &[u8]) -> Result<Value> {
    ensure!(bytes.len() <= LIMIT, "清单超过 2 MiB");
    let doc: Value = serde_json::from_slice(bytes)?;
    ensure!(doc["format"] == 1 || doc["format"] == 2, "不支持的备份格式");
    let packs: Packs = serde_json::from_value(doc["skills"].clone())?;
    let mut packages = json!({});
    let mut coverage = json!({});
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    if doc["format"] == 2 {
        ensure!(
            doc["packages"]
                .as_object()
                .is_some_and(|p| p.len() == packs.len()),
            "技能与身份清单不匹配"
        );
    }
    for (key, files) in &packs {
        ensure!(
            valid_segment(key)
                && !excluded(key)
                && keys.insert(key.to_lowercase())
                && files.contains_key("SKILL.md")
                && files.len() <= 2000,
            "不安全或重复的技能清单"
        );
        let mut names = HashSet::new();
        for (file, (mode, hash)) in files {
            ensure!(
                !excluded(file)
                    && file.split('/').all(|s| s.len() <= 255)
                    && names.insert(file.to_lowercase())
                    && matches!(mode.as_str(), "100644" | "100755")
                    && hash.len() == 64
                    && hash.bytes().all(|c| c.is_ascii_hexdigit()),
                "不安全、冲突的文件路径或摘要"
            );
        }
        let digest = sha(&serde_json::to_vec(files)?);
        coverage[key] = coverage::verified(&doc["coverage"][key], &digest);
        let pkg = if doc["format"] == 1 {
            let id = sha(format!("legacy/{key}/{digest}").as_bytes());
            json!({"slug":key,"legacy":true,"portableId":&id[..32],"digest":digest,"dependencies":dependencies(files)})
        } else {
            let p = &doc["packages"][key];
            ensure!(
                p.as_object().is_some_and(|v| v.keys().all(|k| matches!(
                    k.as_str(),
                    "slug" | "legacy" | "portableId" | "digest" | "dependencies" | "group" | "tags"
                ))) && valid_slug(field(p, "slug"))
                    && portable_id(field(p, "portableId"))
                    && p["digest"] == digest
                    && p["dependencies"] == json!(dependencies(files))
                    && p.get("legacy")
                        .is_none_or(|v| v == true && p["slug"] == *key),
                "原名、依赖、身份或文件摘要与清单不符"
            );
            check_labels(p)?;
            p.clone()
        };
        ensure!(
            ids.insert(field(&pkg, "portableId").to_owned()),
            "清单中可迁移标识重复"
        );
        packages[key] = pkg;
    }
    Ok(json!({"format":doc["format"],"skills":packs,"packages":packages,"coverage":coverage}))
}

pub(super) fn differences(
    current: &Entries,
    prior: &Entries,
    local: &Files,
    remote: &Files,
) -> Vec<Value> {
    let names: BTreeSet<_> = current.keys().chain(prior.keys()).collect();
    let mut remaining = 12_000usize;
    names.into_iter().filter_map(|name| {
        let a = current.get(name);
        let b = prior.get(name);
        if a==b { return None }
        let kind = match (a,b) {
            (Some(_),None)=> "added",
            (None,Some(_))=> "removed",
            (Some(a),Some(b)) if a.1==b.1=> "chmod",
            _=>"changed",
        };
        let mut diff = json!({"path":name,"kind":kind,"localHash":a.map(|f| &f.1),"remoteHash":b.map(|f|&f.1),
            "localExecutable":a.map(|f|f.0=="100755"),"remoteExecutable":b.map(|f|f.0=="100755"),
            "permissionChanged":a.zip(b).is_some_and(|(x,y)|x.0!=y.0)});
        if kind=="changed" && remaining>0 {
            let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
            let a = text(&local[name].1);
            let b = text(&remote[name].1);
            let start = a.lines().zip(b.lines()).take_while(|(x,y)|x==y).count();
            let limit = 600.min(remaining / 2);
            let slice = |t: &str| crate::catalog::redact(&t.lines().skip(start).take(8)
                .flat_map(|line|line.chars().chain(['\n'])).take(limit).collect::<String>());
            diff["line"] = json!(start+1);
            diff["localText"] = json!(slice(&a));
            diff["remoteText"] = json!(slice(&b));
            remaining -= limit * 2;
        }
        Some(diff)
    }).collect()
}
