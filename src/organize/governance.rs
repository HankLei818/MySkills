//! Local metadata only. A preview binds both the inventory and labels it used.
use super::*;
use crate::catalog::redact;
use rusqlite::OptionalExtension;
use std::path::Path;

pub fn normalize_tags(value: &V) -> Result<Vec<String>> {
    let tags = value.as_array().context("标签应为文本列表")?;
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for item in tags {
        let raw = item.as_str().context("标签应为文本")?;
        let tag = raw.trim();
        ensure!(
            !tag.is_empty() && tag.chars().count() <= 32 && !raw.chars().any(char::is_control),
            "每个标签需为 1 至 32 个字符"
        );
        ensure!(redact(tag) == tag, "标签中可能包含凭据，请移除");
        if seen.insert(tag.to_lowercase()) {
            out.push(tag.to_owned());
            ensure!(out.len() <= 24, "每份技能最多添加 24 个标签");
        }
    }
    Ok(out)
}

impl Labels {
    pub(super) fn restore(&mut self, items: &[(String, V)]) -> Result<()> {
        let mut seen = BTreeSet::new();
        for (id, p) in items {
            ensure!(
                !id.trim().is_empty() && seen.insert(id),
                "待恢复的来源标识无效或重复"
            );
            let old = &self.labels[id];
            ensure!(
                old.is_null()
                    || (text(&old["group"]).is_empty()
                        && old["tags"].as_array().is_none_or(Vec::is_empty)),
                "草稿已有分类或标签，请换一个恢复位置"
            );
            ensure!(
                p.is_object()
                    && p.as_object()
                        .unwrap()
                        .keys()
                        .all(|k| matches!(k.as_str(), "group" | "tags")),
                "分类元数据格式无效"
            );
            if let Some(group) = p.get("group") {
                let name = group.as_str().context("分类名应为文本")?;
                ensure!(
                    redact(name) == name && !name.chars().any(char::is_control),
                    "分类名称无效或可能包含凭据"
                );
            }
            self.update(Change::Label(id, p))?;
        }
        Ok(())
    }
}

/// Restored drafts do not yet appear in the inventory. Key them by the same
/// legacy id that the first inventory will use. Do not read any skill files.
pub(crate) fn restore_labels(data: &Path, items: &[(String, V)]) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let path = data.join("index.sqlite3");
    ensure!(
        !crate::catalog::linked_if_present(&path)?,
        "索引路径为链接，无法恢复分类"
    );
    let mut db = Connection::open(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY,data TEXT)")?;
    let mut labels = Labels::read(&tx)?;
    labels.update(Change::Restore(items))?;
    labels.save(&tx)?;
    tx.commit()?;
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    /// An explicit selection narrows every other condition.
    pub ids: Vec<String>,
    pub contains: String,
    pub agent: String,
    pub scope: String,
    pub ungrouped: bool,
    /// None preserves the category, Some("") selects uncategorized.
    pub category: Option<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

pub struct RulePreview {
    before: Labels,
    after: Labels,
    inventory: String,
    rows: Vec<V>,
}
impl RulePreview {
    pub fn rows(&self) -> &[V] {
        &self.rows
    }
}

fn catalog_snapshot(db: &Connection) -> Result<String> {
    Ok(db
        .query_row("SELECT data FROM meta WHERE key='catalog'", [], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or_else(|| "[]".into()))
}

impl Store {
    pub fn preview_rule(&self, rule: &Rule) -> Result<RulePreview> {
        let ids = rule.ids.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let contains = rule.contains.trim().to_lowercase();
        ensure!(
            !ids.is_empty()
                || !contains.is_empty()
                || !rule.agent.is_empty()
                || !rule.scope.is_empty()
                || rule.ungrouped,
            "请先选择来源或填写至少一个匹配条件"
        );
        let add = normalize_tags(&json!(rule.add))?;
        let remove = normalize_tags(&json!(rule.remove))?
            .into_iter()
            .map(|s| s.to_lowercase())
            .collect::<BTreeSet<_>>();
        ensure!(
            rule.category.is_some() || !add.is_empty() || !remove.is_empty(),
            "请选择分类动作或填写标签"
        );
        ensure!(
            add.iter().all(|s| !remove.contains(&s.to_lowercase())),
            "同一标签不能同时添加和移除"
        );
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let snapshot = catalog_snapshot(&tx)?;
        let before = Labels::read(&tx)?;
        tx.commit()?;
        let inventory = key(&snapshot);
        let skills: Vec<V> = serde_json::from_str(&snapshot)?;
        let mut after = before.clone();
        let mut rows = Vec::new();
        let mut found = 0;
        for s in &skills {
            let id = text(&s["id"]);
            let old = &before.labels[id];
            if !ids.is_empty() && !ids.contains(id) {
                continue;
            }
            found += 1;
            if (ids.is_empty() && old["archived"] == true)
                || (rule.ungrouped && !text(&old["category"]).is_empty())
                || (!contains.is_empty()
                    && ![&s["slug"], &s["name"], &s["desc"], &old["alias"]]
                        .iter()
                        .any(|v| text(v).to_lowercase().contains(&contains)))
                || (!rule.agent.is_empty() || !rule.scope.is_empty())
                    && !s["locations"].as_array().into_iter().flatten().any(|l| {
                        (rule.agent.is_empty() || l["agent"] == rule.agent)
                            && (rule.scope.is_empty() || l["scope"] == rule.scope)
                    })
            {
                continue;
            }
            let orig = old["tags"].as_array().cloned().unwrap_or_default();
            let mut tags = orig
                .iter()
                .filter(|v| !remove.contains(&text(v).to_lowercase()))
                .cloned()
                .collect::<Vec<_>>();
            tags.extend(add.iter().cloned().map(V::String));
            let tags = json!(normalize_tags(&V::Array(tags))?);
            let category = if let Some(name) = &rule.category {
                after.find_or_create(name)?
            } else {
                text(&old["category"]).to_owned()
            };
            if tags == V::Array(orig.clone()) && category == text(&old["category"]) {
                continue;
            }
            after.place(id, &category)?;
            after.labels[id]["tags"] = tags;
            let new = &after.labels[id];
            let sources = s["locations"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|l| format!("{} · {}", text(&l["agent"]), text(&l["scope"])))
                .collect::<Vec<_>>();
            rows.push(json!({
                "id":id,"slug":s["slug"],"version":s["version"],"sources":sources,
                "before":{"group":text(&old["group"]),"tags":orig},
                "after":{"group":new["group"],"tags":new["tags"]}
            }));
        }
        ensure!(
            ids.is_empty() || found == ids.len(),
            "选择的来源已变化，请刷新后预览"
        );
        Ok(RulePreview {
            before,
            after,
            inventory,
            rows,
        })
    }

    pub fn apply_rule(&self, p: &RulePreview) -> Result<Undo> {
        ensure!(!p.rows.is_empty(), "没有需要修改的来源");
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            Labels::read(&tx)? == p.before && key(&catalog_snapshot(&tx)?) == p.inventory,
            "盘点或分类已变化，请重新预览"
        );
        p.after.save(&tx)?;
        tx.commit()?;
        Ok(Undo {
            before: p.before.clone(),
            after: p.after.clone(),
        })
    }
}
