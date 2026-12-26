//! Only aggregate codes enter the manifest. Paths and excluded content stay on this device.
use super::*;

pub(crate) const REASONS: &[(&str, &str)] = &[
    ("path", "受限路径或缓存"),
    ("link", "外部链接或嵌套仓库"),
    ("large", "超过 2 MiB"),
    ("special", "非常规文件"),
    ("binary", "二进制或非 UTF-8"),
    ("private", "敏感内容或本机路径"),
    ("lfs", "外部存储指针"),
    ("empty", "空入口"),
    ("missing", "入口引用的随包文件缺失"),
];
pub(crate) const EFFECTS: &[(&str, &str)] = &[
    ("entry", "缺少入口，无法恢复为技能"),
    ("script", "脚本或依赖可能无法运行"),
    ("reference", "引用文档可能缺失"),
    ("asset", "资源或模板可能缺失"),
    ("other", "其他文件需在新设备复核"),
];
fn effect(path: &str) -> &'static str {
    let path = path.to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    match path.split('/').next().unwrap_or_default() {
        "skill.md" => "entry",
        "scripts" | "bin" | "lib" | "node_modules" | ".venv" | "venv" => "script",
        "references" | "docs" => "reference",
        "assets" | "templates" | "resources" => "asset",
        _ if matches!(
            name,
            "requirements.txt" | "package.json" | "pyproject.toml" | "cargo.toml"
        ) || matches!(
            name.rsplit('.').next(),
            Some("py" | "sh" | "js" | "ts" | "mjs" | "ps1" | "cmd" | "bat" | "exe")
        ) =>
        {
            "script"
        }
        _ => "other",
    }
}

#[derive(Default)]
pub(super) struct Exclusions {
    pub paths: Vec<String>,
    omitted: HashSet<String>,
    reasons: BTreeMap<&'static str, usize>,
    effects: BTreeMap<&'static str, usize>,
}
impl Exclusions {
    pub fn skip(&mut self, path: &str, reason: &'static str) {
        self.omitted.insert(path.to_owned());
        *self.reasons.entry(reason).or_default() += 1;
        *self.effects.entry(effect(path)).or_default() += 1;
        let label = REASONS
            .iter()
            .find(|(id, _)| *id == reason)
            .map_or("受限", |(_, s)| *s);
        let visible = if SECRET.is_match(path) || path.chars().any(char::is_control) {
            "已隐藏文件名"
        } else {
            path
        };
        self.paths.push(format!("{visible} · {label}"));
    }
    /// Check concrete local Markdown links without following paths or fetching
    /// URLs. Files under an already omitted directory count only once.
    pub fn references(&mut self, files: &Files) -> Result<()> {
        static REL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\]\(<?(?:\./)?((?:scripts|assets|references|templates|resources|docs|lib|bin)/[^\s#?<>\)]+)(?:[?#][^\s<>\)]*)?>?\)").unwrap()
        });
        if let Some((_, entry)) = files.get("SKILL.md") {
            for m in REL.captures_iter(std::str::from_utf8(entry)?) {
                let path = m[1].replace("%20", " ");
                if path.ends_with('/')
                    || files.contains_key(&path)
                    || Path::new(&path)
                        .ancestors()
                        .any(|p| p.to_str().is_some_and(|s| self.omitted.contains(s)))
                {
                    continue;
                }
                ensure!(files.len() + self.paths.len() < 2000, "随包文件和依赖过多");
                self.skip(&path, "missing");
            }
        }
        Ok(())
    }
    pub fn report(&self, digest: &str, has_entry: bool) -> Value {
        let status = if !has_entry {
            "unavailable"
        } else if self.paths.is_empty() {
            "complete"
        } else {
            "partial"
        };
        json!({"status":status,"digest":digest,"excluded":self.paths.len(),"reasons":self.reasons,"effects":self.effects})
    }
}

/// Missing original files cannot reappear merely because we scanned the
/// recovered subset. Keep that provenance when backing up such a draft.
pub(super) fn carry(report: Value, original: &Value) -> Value {
    if report["status"] != "complete" {
        return report;
    }
    match field(original, "status") {
        "partial" => {
            let mut saved = verified(original, field(original, "digest"));
            if saved["status"] == "partial" {
                saved["digest"] = report["digest"].clone();
            }
            saved
        }
        "unknown" => json!({"status":"unknown"}),
        _ => report,
    }
}

// Older manifests cannot vouch for excluded files. Ignore foreign text and
// invalid counts, and bind the summary to the exact entry it describes.
pub(super) fn verified(raw: &Value, digest: &str) -> Value {
    let unknown = json!({"status":"unknown"});
    let Some(count) = raw["excluded"].as_u64().filter(|n| *n <= 2000) else {
        return unknown;
    };
    let valid = |key: &str, allowed: &[(&str, &str)]| {
        raw[key].as_object().is_some_and(|items| {
            items.iter().all(|(k, v)| {
                allowed.iter().any(|(id, _)| id == k)
                    && v.as_u64().is_some_and(|n| n > 0 && n <= 2000)
            }) && items.values().filter_map(Value::as_u64).sum::<u64>() == count
        })
    };
    let status = if count == 0 { "complete" } else { "partial" };
    if raw["digest"] != digest
        || raw["status"] != status
        || !valid("reasons", REASONS)
        || !valid("effects", EFFECTS)
        || !raw["effects"]["entry"].is_null()
    {
        return unknown;
    }
    json!({"status":status,"digest":digest,"excluded":count,
           "reasons":raw["reasons"],"effects":raw["effects"]})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_gaps_and_recovered_partial_drafts_stay_visible() -> Result<()> {
        let mut skipped = Exclusions::default();
        skipped.skip("assets/private", "link");
        let files=Files::from([("SKILL.md".into(), ("100644".into(), b"[missing](scripts/missing.py) [repeat](./scripts/missing.py) [skip](assets/private/pic.png) [web](https://example.invalid/info)".to_vec()))]);
        skipped.references(&files)?;
        let report = skipped.report("old", true);
        assert_eq!(report["excluded"], 2);
        assert_eq!(report["reasons"]["missing"], 1);
        let clean = Exclusions::default().report("new", true);
        let restored = carry(clean, &report);
        assert_eq!(restored["digest"], "new");
        assert_eq!(verified(&restored, "new")["status"], "partial");
        Ok(())
    }
    #[test]
    fn only_aggregate_codes_from_matching_entries_are_trusted() {
        let mut excluded = Exclusions::default();
        excluded.skip("scripts/local.sh", "private");
        let mut report = excluded.report("before", true);
        assert_eq!(verified(&report, "before"), report);
        assert_eq!(verified(&Value::Null, "before")["status"], "unknown");
        assert_eq!(verified(&report, "after")["status"], "unknown");
        report["reasons"] = json!({"bad field":1});
        assert_eq!(verified(&report, "before")["status"], "unknown");
        report["reasons"] = json!({"link":2});
        assert_eq!(verified(&report, "before")["status"], "unknown");
    }
}
