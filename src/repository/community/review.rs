use super::*;

// Support the ordinary one-line front matter plus folded descriptions and
// indented tool lists. Unrecognized declarations remain explicitly unknown.
fn front(body: &str, key: &str) -> String {
    let Some((meta, _)) = body
        .trim_start_matches('\u{feff}')
        .strip_prefix("---")
        .and_then(|s| s.split_once("\n---"))
    else {
        return String::new();
    };
    let mut lines = meta.lines();
    let Some(value) = lines.find_map(|line| line.strip_prefix(key)) else {
        return String::new();
    };
    let value = value.trim().trim_matches(['\'', '"']);
    if !matches!(value, "" | "|" | ">" | ">-" | "|-" | "|+" | ">+") {
        return value.to_owned();
    }
    lines
        .take_while(|s| s.starts_with([' ', '\t']))
        .take(32)
        .map(|line| line.trim().trim_start_matches("- "))
        .collect::<Vec<_>>()
        .join(" ")
}
pub(super) fn summary(folder: &str, fallback: &str, bytes: &[u8]) -> Option<Value> {
    if sensitive(bytes) || bytes.trim_ascii().is_empty() {
        return None;
    }
    let body = std::str::from_utf8(bytes).ok()?;
    if catalog::redact(body) != body {
        return None;
    }
    let name = front(body, "name:");
    let slug = if name.is_empty() { fallback } else { &name };
    if !portable::valid_slug(slug) || slug.chars().count() > 128 {
        return None;
    }
    let desc = front(body, "description:");
    let description = if desc.is_empty() {
        let content = body.split_once("\n---").map_or(body, |(_, text)| text);
        content
            .lines()
            .map(|line| line.trim_start_matches(['#', ' ', '-']))
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    } else {
        &desc
    };
    Some(
        json!({"slug":slug,"description":description.chars().take(400).collect::<String>(),"path":folder}),
    )
}

fn license(c: &Catalog, folder: &str, body: &str) -> Result<Value> {
    let declared = front(body, "license:");
    let mut current = folder;
    let mut out = json!({"declared":declared.chars().take(160).collect::<String>()});
    loop {
        let prefix = if current.is_empty() {
            String::new()
        } else {
            format!("{current}/")
        };
        let candidate = [
            "LICENSE",
            "LICENSE.md",
            "LICENSE.txt",
            "license",
            "license.md",
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "LICENCE",
            "COPYING",
            "COPYING.md",
        ]
        .iter()
        .find_map(|file| {
            let name = format!("{prefix}{file}");
            c.tree.get(&name).map(|item| (name, item))
        });
        if let Some((path, item)) = candidate {
            out["path"] = json!(path);
            if item.safe() {
                let bytes = blob(c.cache.path(), &item.oid)?;
                if !sensitive(&bytes) {
                    let text = std::str::from_utf8(&bytes)?;
                    let lower = text.chars().take(4000).collect::<String>().to_lowercase();
                    let marker = if lower.contains("mit license")
                        || lower.contains("permission is hereby granted, free of charge")
                    {
                        "MIT"
                    } else if lower.contains("apache license") && lower.contains("version 2.0") {
                        "Apache-2.0"
                    } else if lower.contains("gnu general public license") {
                        "GPL"
                    } else if lower.contains("bsd 3-clause") {
                        "BSD-3-Clause"
                    } else {
                        ""
                    };
                    out["marker"] = json!(marker);
                    out["excerpt"] = json!(catalog::redact(
                        &text.chars().take(1800).collect::<String>()
                    ));
                }
            }
            break;
        }
        if current.is_empty() {
            break;
        }
        current = current.rsplit_once('/').map_or("", |(a, _)| a);
    }
    Ok(out)
}
fn overlap(row: &Value, skills: &[Value], stop: &AtomicBool) -> Result<Vec<Value>> {
    use crate::advisor::query_terms;
    let terms =
        |v: &Value, key: &str| query_terms(&format!("{} {}", field(v, "slug"), field(v, key)));
    let remote = terms(row, "description");
    let mut matches = Vec::new();
    for skill in skills {
        active(stop)?;
        if skill["archived"] == true
            || !list(&skill["locations"])
                .iter()
                .any(|l| l["blocked"] != true && l["broken"] != true)
        {
            continue;
        }
        let same = field(row, "slug").to_lowercase() == field(skill, "slug").to_lowercase();
        let local = terms(skill, "desc");
        let shared = remote.intersection(&local).take(8).collect::<Vec<_>>();
        if same || shared.len() >= 2 {
            matches.push((
                same,
                shared.len(),
                json!({"id":skill["id"],"slug":skill["slug"],"sameName":same,"terms":shared}),
            ));
        }
    }
    matches.sort_by_key(|(same, n, _)| std::cmp::Reverse((*same, *n)));
    Ok(matches
        .into_iter()
        .take(5)
        .map(|(_, _, item)| item)
        .collect())
}

pub(super) fn details(
    c: &Catalog,
    row: &Value,
    files: &Files,
    skills: &[Value],
    stop: &AtomicBool,
) -> Result<Value> {
    active(stop)?;
    let body = std::str::from_utf8(&files["SKILL.md"].1)?;
    let mut out = row.clone();
    out["commit"] = json!(c.commit);
    out["url"] = json!(c.source.url());
    out["branch"] = json!(c.source.branch());
    out["updated"] = json!(c.updated);
    out["ageDays"] = json!(c.updated.map(|s| (Utc::now().timestamp() - s) / 86400));
    out["license"] = license(c, field(row, "path"), body)?;
    out["overlap"] = json!(overlap(row, skills, stop)?);
    let mut risks = Vec::new();
    let mut dependencies = Vec::new();
    let mut scripts = Vec::new();
    let mut executable = Vec::new();
    let mut entries = Vec::new();
    let mut capabilities = std::collections::BTreeSet::new();
    let declared = front(body, "allowed-tools:");
    out["declaredTools"] = json!(declared.chars().take(240).collect::<String>());
    let mut gaps = coverage::Exclusions::default();
    gaps.references(files)?;
    out["missing"] = json!(gaps.paths);
    for (path, (mode, bytes)) in files {
        active(stop)?;
        let name = path.rsplit('/').next().unwrap_or_default().to_lowercase();
        if matches!(
            name.as_str(),
            "requirements.txt"
                | "pyproject.toml"
                | "package.json"
                | "cargo.toml"
                | "pipfile"
                | "go.mod"
                | "environment.yml"
                | "gemfile"
                | "composer.json"
        ) {
            dependencies.push(path);
        }
        if path.starts_with("scripts/")
            || matches!(
                name.rsplit('.').next(),
                Some("py" | "sh" | "bash" | "js" | "mjs" | "ts" | "ps1" | "cmd" | "rb" | "bat")
            )
            || bytes.starts_with(b"#!")
        {
            scripts.push(path);
        }
        if mode == "100755" {
            executable.push(path);
        }
        let text = std::str::from_utf8(bytes)?.to_ascii_lowercase();
        for (label, strings) in [
            (
                "可能联网",
                &[
                    "https://",
                    "http://",
                    "curl ",
                    "wget ",
                    "requests.",
                    "fetch(",
                ][..],
            ),
            (
                "可能运行命令",
                &[
                    "subprocess",
                    "os.system(",
                    "shell=true",
                    "bash ",
                    "exec(",
                    "child_process",
                ],
            ),
            (
                "可能读写本机文件",
                &[
                    "write_text(",
                    "write_bytes(",
                    "open(",
                    "fs.write",
                    "rm -",
                    "unlink(",
                ],
            ),
            (
                "可能读取环境或凭据",
                &[
                    "getenv(",
                    "os.environ",
                    "process.env",
                    "keychain",
                    "credential",
                ],
            ),
        ] {
            if strings.iter().any(|s| text.contains(s)) {
                capabilities.insert(label);
            }
        }
        entries.push(
            json!({"path":path,"bytes":bytes.len(),"hash":sha(bytes),"executable":mode=="100755"}),
        );
    }
    if out["license"]["marker"]
        .as_str()
        .unwrap_or_default()
        .is_empty()
        && field(&out["license"], "declared").is_empty()
    {
        risks.push("授权范围未知，请向作者核对后再使用。")
    }
    if !scripts.is_empty() || !executable.is_empty() {
        risks.push("含脚本或可执行文件。请先阅读代码，确认所需权限。");
    }
    if !gaps.paths.is_empty() {
        risks.push("部分引用文件缺失，功能可能不完整。");
    }
    if c.updated
        .is_none_or(|s| Utc::now().timestamp() - s > 365 * 86400)
    {
        risks.push("分支更新较早或日期无法核实，请检查兼容性。");
    }
    out["permissions"] = json!(capabilities);
    out["dependencies"] = json!(dependencies);
    out["scripts"] = json!(scripts);
    out["executable"] = json!(executable);
    out["files"] = json!(entries);
    out["risks"] = json!(risks);
    Ok(out)
}
