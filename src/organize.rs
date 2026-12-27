//! Local classification is keyed by physical package id. No skill files are edited.
use crate::{
    catalog::{key, text},
    store::{Dataset, Store, meta, write_meta},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet};
pub mod diff;
mod filters;
mod governance;
pub mod idle;
mod related;
pub mod workbench;
pub use filters::STATUSES;
pub(crate) use governance::restore_labels;
pub use governance::{Rule, RulePreview, normalize_tags};
pub use related::{related, review_dependencies};
pub const UNCATEGORIZED: &str = "未分类";
pub fn same_tag(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || (!a.is_ascii() || !b.is_ascii())
            && a.chars()
                .flat_map(char::to_lowercase)
                .eq(b.chars().flat_map(char::to_lowercase))
}
pub enum Change<'a> {
    Label(&'a str, &'a V),
    Restore(&'a [(String, V)]),
    Create(&'a str),
    Rename(&'a str, &'a str),
    Merge(&'a str, &'a str),
    Assign(&'a [String], &'a str),
    Suggest(&'a [(String, String)]),
    Group(&'a [(String, String)]),
    Archive(&'a [String], bool),
    Star(&'a [String], bool),
    Pin(&'a [String], bool),
}
#[derive(Clone, PartialEq)]
pub struct Labels {
    names: BTreeMap<String, String>,
    labels: V,
}
pub struct Undo {
    pub before: Labels,
    pub after: Labels,
}
fn validate(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && name.chars().count() <= 32 && !name.chars().any(char::is_control),
        "分类名需填写 1 至 32 个字符"
    );
    ensure!(
        !matches!(
            name,
            UNCATEGORIZED | "全部分类" | "全部技能" | "我的收藏" | "草稿" | "已归档"
        ),
        "请换用其他分类名称"
    );
    Ok(())
}
impl Labels {
    pub(crate) fn read(db: &Connection) -> Result<Self> {
        let mut me = Self {
            names: serde_json::from_value(meta(db, "categories", json!({}))?)?,
            labels: meta(db, "labels", json!({}))?,
        };
        // Older workspaces store the visible group name only. Keep their names exactly
        // and normalize the ids on the next user-initiated edit, never on a read.
        let labels = me.labels.as_object().context("分类记录损坏")?;
        ensure!(
            labels.values().all(|v| v.is_null() || v.is_object()),
            "技能分类信息损坏"
        );
        let old: Vec<_> = labels
            .iter()
            .filter(|(_, l)| {
                !me.names.contains_key(text(&l["category"])) && !text(&l["group"]).trim().is_empty()
            })
            .map(|(id, l)| (id.clone(), text(&l["group"]).trim().to_owned()))
            .collect();
        for (id, name) in old {
            let cat = me.by_name(&name).unwrap_or_else(|| me.insert(&name));
            me.place(&id, &cat)?;
        }
        Ok(me)
    }
    pub fn apply(&self, ds: &mut Dataset) -> Result<()> {
        ds.categories.clone_from(&self.names);
        for s in &mut ds.skills {
            let l = &self.labels[text(&s["id"])];
            let obj = s.as_object_mut().context("技能数据无效")?;
            obj.insert(
                "tags".into(),
                l["tags"].as_array().cloned().unwrap_or_default().into(),
            );
            for field in [
                "group", "category", "alias", "archived", "rule", "starred", "pinned",
            ] {
                if l[field].is_null() {
                    obj.remove(field);
                } else {
                    obj.insert(field.into(), l[field].clone());
                }
            }
        }
        Ok(())
    }
    fn save(&self, db: &Connection) -> Result<()> {
        write_meta(db, "categories", &json!(self.names))?;
        write_meta(db, "labels", &self.labels)
    }
    fn by_name(&self, name: &str) -> Option<String> {
        let name = name.to_lowercase();
        self.names
            .iter()
            .find(|(_, n)| n.to_lowercase() == name)
            .map(|(id, _)| id.clone())
    }
    fn insert(&mut self, name: &str) -> String {
        let mut id = key(&format!("category/{name}"));
        while self.names.contains_key(&id) {
            id = key(&id);
        }
        self.names.insert(id.clone(), name.to_owned());
        id
    }
    fn find_or_create(&mut self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(String::new());
        }
        if let Some(id) = self.by_name(name) {
            return Ok(id);
        }
        validate(name)?;
        Ok(self.insert(name))
    }
    fn place(&mut self, id: &str, cat: &str) -> Result<()> {
        let name = if cat.is_empty() {
            ""
        } else {
            self.names.get(cat).context("分类已变更，请重新选择")?
        };
        self.labels[id]["group"] = json!(name);
        self.labels[id]["category"] = json!(cat);
        Ok(())
    }
    fn update(&mut self, what: Change<'_>) -> Result<()> {
        match what {
            Change::Label(id, p) => {
                if let Some(tags) = p.get("tags") {
                    self.labels[id]["tags"] = json!(normalize_tags(tags)?);
                }
                if let Some(name) = p["group"].as_str() {
                    let cat = self.find_or_create(name)?;
                    self.place(id, &cat)?;
                }
                for k in ["alias", "rule", "archived"] {
                    if !p[k].is_null() {
                        self.labels[id][k] = p[k].clone()
                    }
                }
            }
            Change::Restore(rows) => self.restore(rows)?,
            Change::Create(name) | Change::Rename(_, name) => {
                let name = name.trim();
                validate(name)?;
                let id = if let Change::Rename(id, _) = what {
                    Some(id)
                } else {
                    None
                };
                ensure!(
                    self.by_name(name).is_none_or(|k| Some(k.as_str()) == id),
                    "已有同名分类"
                );
                if let Some(id) = id {
                    *self.names.get_mut(id).context("分类已移除")? = name.into();
                    for l in self.labels.as_object_mut().unwrap().values_mut() {
                        if l["category"] == id {
                            l["group"] = json!(name)
                        }
                    }
                } else {
                    self.insert(name);
                }
            }
            Change::Merge(src, dst) => {
                ensure!(
                    src != dst && self.names.remove(src).is_some(),
                    "请选择不同分类"
                );
                let name = if dst.is_empty() {
                    ""
                } else {
                    self.names.get(dst).context("目标分类已移除")?
                };
                for l in self.labels.as_object_mut().unwrap().values_mut() {
                    if l["category"] == src {
                        l["category"] = json!(dst);
                        l["group"] = json!(name);
                    }
                }
            }
            Change::Assign(ids, dst) => {
                for id in ids {
                    self.place(id, dst)?
                }
            }
            Change::Archive(ids, value) | Change::Star(ids, value) | Change::Pin(ids, value) => {
                let field = match what {
                    Change::Star(..) => "starred",
                    Change::Pin(..) => "pinned",
                    _ => "archived",
                };
                for id in ids {
                    self.labels[id][field] = json!(value)
                }
            }
            Change::Suggest(items) | Change::Group(items) => {
                for (id, name) in items {
                    if matches!(what, Change::Suggest(_)) {
                        ensure!(
                            text(&self.labels[id]["category"]).is_empty()
                                && self.labels[id]["archived"] != true,
                            "技能归属已更改，请重新预览"
                        );
                    }
                    let cat = self.find_or_create(name)?;
                    self.place(id, &cat)?;
                }
            }
        }
        Ok(())
    }
}
impl Store {
    pub fn organize(&self, what: Change<'_>) -> Result<Undo> {
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = Labels::read(&tx)?;
        let mut after = before.clone();
        after.update(what)?;
        after.save(&tx)?;
        tx.commit()?;
        Ok(Undo { before, after })
    }
    pub fn undo_organize(&self, u: &Undo) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            Labels::read(&tx)? == u.after,
            "分类或备注已被修改。已保留较新的记录。"
        );
        u.before.save(&tx)?;
        tx.commit()?;
        Ok(())
    }
}
pub fn personal(s: &V) -> bool {
    s["locations"].as_array().into_iter().flatten().any(|l| {
        matches!(text(&l["scope"]), "个人" | "共享" | "草稿")
            && l["broken"] != true
            && l["blocked"] != true
    })
}
#[derive(Default)]
pub struct Summary {
    pub total: usize,
    pub locations: usize,
    pub personal: usize,
    pub broken: usize,
    pub alternatives: usize,
    pub identical: usize,
    pub divergent: usize,
    pub with_events: usize,
    pub reviewed: usize,
    pub suggestions: Vec<(String, String)>,
    pub suggested_names: BTreeMap<String, String>,
    pub counts: BTreeMap<String, usize>,
    pub search: Vec<String>,
    pub tags: BTreeSet<String>,
    pub scopes: BTreeSet<String>,
    pub identical_ids: BTreeSet<String>,
    pub divergent_names: BTreeSet<String>,
}
pub fn suggestion(slug: &str) -> Option<&'static str> {
    let slug = slug.to_lowercase();
    let words: Vec<_> = slug.split(['-', '_', ':', '.']).collect();
    let groups: &[(&str, &[&str])] = &[
        (
            "办公协作",
            &[
                "lark",
                "feishu",
                "slack",
                "notion",
                "docx",
                "xlsx",
                "pptx",
                "sheets",
                "documents",
                "mail",
                "calendar",
                "office",
                "excel",
                "pdf",
                "slides",
            ],
        ),
        (
            "设计创作",
            &[
                "huashu",
                "design",
                "figma",
                "designer",
                "imagegen",
                "ux",
                "animation",
                "visual",
                "video",
                "screenshot",
            ],
        ),
        (
            "数据分析",
            &[
                "data",
                "analytics",
                "metrics",
                "sql",
                "hive",
                "dataleap",
                "roi",
                "analyst",
                "dashboard",
                "bi",
            ],
        ),
        (
            "开发工具",
            &[
                "git",
                "github",
                "code",
                "debug",
                "debugger",
                "debugging",
                "lint",
                "testing",
                "test",
                "ci",
                "build",
                "rust",
                "developer",
                "playwright",
                "review",
                "superpowers",
                "web",
                "refactor",
            ],
        ),
        (
            "自动化",
            &[
                "workflow",
                "agent",
                "agents",
                "automation",
                "schedule",
                "browser",
                "pipeline",
                "orchestration",
            ],
        ),
    ];
    groups
        .iter()
        .find(|(_, tokens)| words.iter().any(|w| tokens.contains(w)))
        .map(|(n, _)| *n)
}
impl Summary {
    fn from_catalog(ds: &Dataset) -> Self {
        let mut m = Self {
            total: ds.skills.len(),
            ..Default::default()
        };
        let mut copies = BTreeMap::new();
        let mut versions: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut tags = BTreeSet::new();
        let mut missing = vec![];
        for s in &ds.skills {
            let slug = text(&s["slug"]);
            let locs = s["locations"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            m.locations += locs.len();
            m.scopes.extend(
                locs.iter()
                    .map(|l| text(&l["scope"]).to_owned())
                    .filter(|s| !s.is_empty()),
            );
            m.tags.extend(
                s["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(text)
                    .filter(|s| tags.insert(s.to_lowercase()))
                    .map(str::to_owned),
            );
            let mut terms = String::new();
            for t in [
                "slug",
                "name",
                "alias",
                "desc",
                "group",
                "version",
                "id",
                "assetId",
                "instanceId",
            ]
            .map(|k| text(&s[k]))
            .into_iter()
            .chain(s["legacyIds"].as_array().into_iter().flatten().map(text))
            .chain(s["tags"].as_array().into_iter().flatten().map(text))
            .chain(["host", "name"].map(|k| text(&s["origin"][k])))
            .chain(
                locs.iter()
                    .flat_map(|l| ["path", "agent", "scope"].map(|key| text(&l[key]))),
            ) {
                terms.push_str(t);
                terms.push('\n');
            }
            m.search.push(terms.to_lowercase());
            let ver = text(&s["version"]);
            if !ver.is_empty() {
                *copies.entry((slug, ver)).or_insert(0usize) += 1;
                versions.entry(slug).or_default().insert(ver);
            }
            if locs.iter().any(|l| l["broken"] == true) {
                m.broken += 1;
                missing.push(slug)
            } else if personal(s) {
                m.personal += 1;
            }
            // Labels are local metadata. A cache, built-in package or broken
            // shortcut can be organized without granting it file write access.
            if s["archived"] != true {
                let cat = text(&s["category"]);
                *m.counts.entry(cat.to_owned()).or_default() += 1;
                if cat.is_empty()
                    && let Some(name) = suggestion(slug)
                {
                    m.suggested_names.insert(slug.to_owned(), name.into());
                    m.suggestions.push((text(&s["id"]).to_owned(), name.into()))
                }
            }
        }
        m.identical = copies.values().filter(|n| **n > 1).count();
        m.divergent_names = versions
            .iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(slug, _)| (*slug).to_owned())
            .collect();
        m.divergent = m.divergent_names.len();
        for s in &ds.skills {
            if copies
                .get(&(text(&s["slug"]), text(&s["version"])))
                .is_some_and(|n| *n > 1)
            {
                m.identical_ids.insert(text(&s["id"]).to_owned());
            }
        }
        m.alternatives = missing
            .iter()
            .filter(|s| versions.contains_key(**s))
            .count();
        m
    }
    /// Category and tag changes leave session evidence unchanged.
    pub fn relabel(&mut self, ds: &Dataset) {
        let mut current = Self::from_catalog(ds);
        current.with_events = self.with_events;
        current.reviewed = self.reviewed;
        *self = current;
    }
    pub fn from_data(ds: &Dataset) -> Self {
        let mut m = Self::from_catalog(ds);
        for r in &ds.sessions {
            if r["events"].as_array().is_some_and(|a| !a.is_empty()) {
                m.with_events += 1;
            }
            if let Some(notes) = r["reviews"].as_object() {
                m.reviewed += notes
                    .values()
                    .filter(|n| matches!(text(&n["result"]), "pass" | "fail"))
                    .count()
            }
        }
        m
    }
}
