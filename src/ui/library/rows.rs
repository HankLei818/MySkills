use super::*;
use myskills::i18n::{msg, tr};
use myskills::organize::suggestion;
use std::cmp::Reverse;
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Index {
    dataset: Weak<Dataset>,
    key: Option<Key>,
    pub(super) matched: Arc<Vec<Group>>,
}
#[derive(PartialEq, Eq)]
struct Key {
    query: String,
    scope: String,
    category: Option<String>,
    tags: Vec<String>,
    agent: String,
    status: String,
    personal: bool,
    mode: usize,
    sort: usize,
}

pub(super) struct Group {
    pub(super) sources: Vec<usize>,
    pub(super) slug: String,
    pub(super) pinned: bool,
    pub(super) starred: bool,
    pub(super) label: String,
    pub(super) sessions: usize,
    pub(super) drafts: usize,
    last: Option<u64>,
}

impl Group {
    pub(super) fn ids(&self, ds: &Dataset) -> Vec<String> {
        self.sources
            .iter()
            .map(|&i| text(&ds.skills[i]["id"]).to_owned())
            .collect()
    }
    pub(super) fn single(&self, ds: &Dataset, id: &str) -> bool {
        self.sources.iter().any(|&i| ds.skills[i]["id"] == id)
    }
    pub(super) fn source_summary(&self) -> String {
        let n = self.sources.len() - self.drafts;
        match (n, self.drafts) {
            (0, d) => msg!("{d} 份草稿", d),
            (n, 0) => msg!("{n} 份原件", n),
            (n, d) => msg!("{n} 份原件 · {d} 份草稿", n, d),
        }
    }
    fn build(app: &App, slug: &str, mut sources: Vec<usize>) -> Self {
        let ds = &app.data;
        // Opening a name keeps the installed skill as the default. A draft or a
        // broken shortcut may be explicitly selected, never silently substituted.
        sources.sort_by_key(|&i| {
            let s = &ds.skills[i];
            (
                is_draft(s),
                text(&s["version"]).is_empty(),
                !myskills::organize::personal(s),
            )
        });
        let first = &ds.skills[sources[0]];
        let ids = app.ids(slug);
        let sessions = ids.len();
        let drafts = sources.iter().filter(|&&i| is_draft(&ds.skills[i])).count();
        let mut parts = vec![];
        if sources
            .iter()
            .all(|&i| ds.skills[i]["category"] == first["category"])
        {
            if !text(&first["group"]).is_empty() {
                parts.push(text(&first["group"]).to_owned())
            }
        } else {
            parts.push(tr("多个分类").into())
        }
        parts.push(if sources.len() > 1 {
            if sources.len() == drafts {
                msg!("{drafts} 份草稿", drafts)
            } else {
                msg!("{} 份来源", sources.len())
            }
        } else if !status(first).is_empty() {
            status(first).to_owned()
        } else {
            tr(text(&first["locations"][0]["scope"])).to_owned()
        });
        if sessions > 0 {
            parts.push(if sessions == 1 {
                tr("1 场会话").into()
            } else {
                msg!("{sessions} 场会话", sessions)
            })
        }
        Self {
            slug: slug.to_owned(),
            label: parts.join(" · "),
            sessions,
            drafts,
            last: ids
                .first()
                .and_then(|&i| myskills::evidence::last(&ds.sessions[i], slug))
                .map(f64::to_bits),
            pinned: sources.iter().any(|&i| ds.skills[i]["pinned"] == true),
            starred: sources.iter().any(|&i| ds.skills[i]["starred"] == true),
            sources,
        }
    }
}

impl App {
    pub(super) fn groups(&mut self) -> Arc<Vec<Group>> {
        let n = &self.nav;
        let key = Key {
            query: n.query.trim().to_lowercase(),
            scope: n.model.clone(),
            category: n.category.clone(),
            tags: n.tags.clone(),
            agent: n.agent.clone(),
            status: n.filter.clone(),
            personal: n.personal,
            mode: n.mode,
            sort: self.lib.sort,
        };
        if self.lib.index.key.as_ref() == Some(&key)
            && Weak::ptr_eq(&self.lib.index.dataset, &Arc::downgrade(&self.data))
        {
            return Arc::clone(&self.lib.index.matched);
        }
        let mut buckets = BTreeMap::<&str, Vec<usize>>::new();
        for (i, s) in self.data.skills.iter().enumerate() {
            if (n.mode != STAR || s["starred"] == true)
                && (n.mode != DRAFT || is_draft(s))
                && self.matches_skill(s, i, &key.query)
            {
                buckets.entry(text(&s["slug"])).or_default().push(i);
            }
        }
        let mut visible = buckets
            .into_iter()
            .filter(|(_, indices)| n.filter != "多份来源" || indices.len() > 1)
            .map(|(name, indices)| Group::build(self, name, indices))
            .collect::<Vec<_>>();
        visible.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then_with(|| match key.sort {
                1 => b.last.cmp(&a.last),
                2 => a.slug.cmp(&b.slug),
                3 => b.sources.len().cmp(&a.sources.len()),
                _ => (Reverse(a.sessions), Reverse(a.last))
                    .cmp(&(Reverse(b.sessions), Reverse(b.last))),
            })
        });
        self.lib.index = Index {
            dataset: Arc::downgrade(&self.data),
            key: Some(key),
            matched: Arc::new(visible),
        };
        Arc::clone(&self.lib.index.matched)
    }
    pub(in crate::ui) fn matches_skill(&self, s: &V, i: usize, query: &str) -> bool {
        let n = &self.nav;
        if (s["archived"] == true) != (n.filter == "已归档" || n.page == Page::Archived)
            || n.category
                .as_deref()
                .is_some_and(|cat| text(&s["category"]) != cat)
            || n.tags.iter().any(|tag| {
                !list(&s["tags"])
                    .iter()
                    .any(|item| myskills::organize::same_tag(text(item), tag))
            })
            || n.personal && !myskills::organize::personal(s)
            || (!n.agent.is_empty() || !n.model.is_empty())
                && !list(&s["locations"]).iter().any(|l| {
                    (n.agent.is_empty() || l["agent"] == n.agent)
                        && (n.model.is_empty() || l["scope"] == n.model)
                })
        {
            return false;
        }
        let slug = text(&s["slug"]);
        let ok = match n.filter.as_str() {
            "跨端有记录" => {
                let rows = self.ids(slug);
                rows.iter().any(|&i| {
                    self.data.sessions[i]["agent"] != self.data.sessions[rows[0]]["agent"]
                })
            }
            "有失败回执" => self
                .ids(slug)
                .iter()
                .any(|&i| !self.data.sessions[i]["stats"][slug]["failureTurn"].is_null()),
            "未分类" => text(&s["category"]).is_empty(),
            "有分类建议" => text(&s["category"]).is_empty() && suggestion(slug).is_some(),
            "有会话记录" => !self.ids(slug).is_empty(),
            "未见会话" => self.ids(slug).is_empty(),
            "同名异版" => self.org.summary.divergent_names.contains(slug),
            "同内容多处安装" => self.org.summary.identical_ids.contains(text(&s["id"])),
            "共享链接" => list(&s["locations"])
                .iter()
                .any(|l| l["link"] == true && l["broken"] != true && l["blocked"] != true),
            "位置异常" => list(&s["locations"])
                .iter()
                .any(|l| l["broken"] == true || l["blocked"] == true),
            "已收藏" => s["starred"] == true,
            "" | "已归档" | "多份来源" => true,
            v => v == status(s),
        };
        ok && (query.is_empty()
            || self
                .org
                .summary
                .search
                .get(i)
                .is_some_and(|s| s.contains(query)))
    }
}

#[derive(Default)]
pub(super) struct SessionIndex {
    dataset: Weak<Dataset>,
    key: Option<SessionKey>,
    rows: Arc<Vec<usize>>,
    pub(super) scheduled: Scheduled,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Scheduled {
    pub total: usize,
    failures: usize,
    pub first: Option<usize>,
    pub failed_event: Option<usize>,
}

impl Scheduled {
    pub(super) fn summary(self) -> String {
        msg!("{} 场巡检，{} 场有失败", self.total, self.failures)
    }

    fn collect(app: &App, rows: &mut Vec<usize>) -> Self {
        let ds = &app.data;
        let mut pure = HashSet::new();
        for &i in rows.iter() {
            if ds.sessions[i]["scheduledOnly"] == true {
                pure.insert(app.threads.root(i));
            }
        }
        if pure.is_empty() {
            return Self::default();
        }
        // A filtered-out child can still contain a human reply. Check every
        // member of the actual family, independently of the current grouping.
        for (i, row) in ds.sessions.iter().enumerate() {
            let root = app.threads.root(i);
            if row["scheduledOnly"] != true
                || ds.retained.contains(text(&row["id"]))
                || (i == root && !text(&row["parent"]).is_empty())
            {
                pure.remove(&root);
            }
        }
        let mut summary = Self::default();
        rows.retain(|&i| {
            if !pure.contains(&app.threads.root(i)) {
                return true;
            }
            summary.total += 1;
            summary.first.get_or_insert(i);
            if let Some((j, _)) =
                scoped_events(&ds.sessions[i], &app.nav).find(|(_, event)| event["failed"] == true)
            {
                summary.failures += 1;
                if summary.failed_event.is_none() {
                    summary.first = Some(i);
                    summary.failed_event = Some(j);
                }
            }
            !app.nav.fold_scheduled
        });
        summary
    }
}
#[derive(PartialEq)]
struct SessionKey {
    query: String,
    agent: String,
    filter: String,
    project: String,
    model: String,
    skill: Option<String>,
    fold_scheduled: bool,
}
impl App {
    pub(super) fn session_entries(&mut self) -> Arc<Vec<usize>> {
        let nav = &self.nav;
        let key = SessionKey {
            query: nav.query.trim().to_lowercase(),
            agent: nav.agent.clone(),
            filter: nav.filter.clone(),
            project: nav.project.clone(),
            model: nav.model.clone(),
            skill: (nav.mode == 1).then(|| nav.focus.clone()),
            fold_scheduled: nav.fold_scheduled,
        };
        let cache = &self.lib.sessions;
        let dataset = Arc::downgrade(&self.data);
        if cache.key.as_ref() == Some(&key) && cache.dataset.ptr_eq(&dataset) {
            return Arc::clone(&cache.rows);
        }
        let indexed = !key.query.is_empty() && !event_scoped(nav) && !key.query.contains('\n');
        let verify_event = matches!(nav.filter.as_str(), "有失败回执" | "待核验" | "补录预期");
        let mut rows = self
            .data
            .sessions
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                if indexed && let Some(terms) = self.threads.terms.get(i) {
                    return ((terms.contains(&key.query) || self.matches_title(i, &key.query))
                        && self.matches_session(r, if verify_event { &key.query } else { "" }))
                    .then_some(i);
                }
                self.matches_session(r, &key.query).then_some(i)
            })
            .collect::<Vec<_>>();
        if event_scoped(nav) {
            rows.sort_by_cached_key(|&i| {
                Reverse(
                    sidebar_time(&self.data.sessions[i], nav)
                        .as_f64()
                        .filter(|t| *t > 0.)
                        .map(f64::to_bits),
                )
            });
        }
        let scheduled = Scheduled::collect(self, &mut rows);
        let rows = Arc::new(rows);
        self.lib.sessions = SessionIndex {
            dataset,
            scheduled,
            key: Some(key),
            rows: Arc::clone(&rows),
        };
        rows
    }
}
