use super::*;
use anyhow::ensure;
use myskills::i18n::{msg, tr};

fn description(ds: &Dataset, f: &V) -> String {
    let mut conditions = vec![];
    let mode = match f["mode"].as_u64() {
        Some(STAR_MODE) => tr("我的收藏"),
        Some(DRAFT_MODE) => tr("草稿"),
        _ => tr("全部技能"),
    };
    conditions.push(mode.to_owned());
    if let Some(id) = f["category"].as_str() {
        conditions.push(if id.is_empty() {
            organize::UNCATEGORIZED.into()
        } else {
            ds.categories
                .get(id)
                .cloned()
                .unwrap_or_else(|| tr("分类已移除").into())
        });
    }
    for field in ["query", "agent", "scope", "status"] {
        if !text(&f[field]).is_empty() {
            let v = text(&f[field]);
            conditions.push(
                if matches!(field, "scope" | "status") {
                    tr(v)
                } else {
                    v
                }
                .into(),
            )
        }
    }
    if f["personal"] == true {
        conditions.push(tr("仅个人、共享与草稿").into());
    }
    if !list(&f["tags"]).is_empty() {
        conditions.push(msg!("同时包含 {}", strings(&f["tags"])));
    }
    let sort = match f["sort"].as_u64() {
        Some(1) => tr("最近使用"),
        Some(2) => tr("名称 A–Z"),
        Some(3) => tr("来源最多"),
        _ => tr("关联会话最多"),
    };
    conditions.push(sort.into());
    conditions.join(" · ")
}
const STAR_MODE: u64 = STAR as u64;
const DRAFT_MODE: u64 = DRAFT as u64;

impl App {
    pub(in crate::ui::library) fn tag_filter(&mut self, ui: &mut Ui) {
        let selected = &mut self.nav.tags;
        let name = if selected.is_empty() {
            tr("全部标签").into()
        } else {
            msg!("同时包含 · {}", selected.join("、"))
        };
        bounded_combo(ui, "lib-tags", &name, 174., |ui| {
            if !selected.is_empty() && link(ui, tr("清除标签条件")) {
                selected.clear();
            }
            if self.org.summary.tags.is_empty() {
                muted(ui, tr("从技能详情页添加标签"));
            }
            for tag in &self.org.summary.tags {
                let mut on = selected.iter().any(|s| organize::same_tag(s, tag));
                if ui.checkbox(&mut on, tag).changed() {
                    if on {
                        selected.push(tag.clone());
                    } else {
                        selected.retain(|s| !organize::same_tag(s, tag));
                    }
                }
            }
        });
    }
    pub(in crate::ui::library) fn current_filter(&self) -> V {
        let n = &self.nav;
        json!({"query":n.query,"agent":n.agent,"scope":n.model,"status":n.filter,"category":n.category,"tags":n.tags,"personal":n.personal,"mode":n.mode,"sort":self.lib.sort})
    }
    pub(in crate::ui::library) fn reuse_filter(&mut self, f: &V) -> Result<()> {
        let category = f["category"].as_str().map(str::to_owned);
        ensure!(
            category
                .as_ref()
                .is_none_or(|id| id.is_empty() || self.data.categories.contains_key(id)),
            "{}",
            tr("原分类已移除，请重新设置筛选")
        );
        let mode = f["mode"].as_u64().unwrap_or(0) as usize;
        let sort = f["sort"].as_u64().unwrap_or(0) as usize;
        ensure!(
            matches!(mode, 0 | STAR | DRAFT) && sort <= 3,
            "{}",
            tr("筛选记录异常，请重新设置")
        );
        let tags = organize::normalize_tags(&f["tags"])?;
        self.library_section("all");
        self.nav.category = category;
        self.nav.tags = tags;
        self.nav.mode = mode;
        self.nav.agent = text(&f["agent"]).to_owned();
        self.nav.model = text(&f["scope"]).to_owned();
        self.nav.query = text(&f["query"]).to_owned();
        self.nav.filter = text(&f["status"]).to_owned();
        self.nav.personal = f["personal"] == true;
        self.lib.sort = sort;
        self.nav.id.clear();
        self.reveal = true;
        Ok(())
    }
    pub(in crate::ui) fn manage_filters(&mut self) {
        self.lib.filters_open = false;
        match self.db.saved_filters() {
            Ok(filters) => {
                self.lib.governance = State {
                    filters,
                    ..Default::default()
                };
                self.open(Dialog::Organize(Panel::Filters));
            }
            Err(e) => self.note(e.to_string()),
        }
    }
    pub(in crate::ui) fn filter_dialog(&mut self, ui: &mut Ui) -> bool {
        heading(ui, tr("常用筛选"), 20.);
        muted(
            ui,
            tr("只保存本机的查找条件和排序。以后使用时，按当时的技能库重新匹配。"),
        );
        let current = self.current_filter();
        let state = &mut self.lib.governance;
        let details = description(&self.data, &current);
        ui.label(RichText::new(truncate(&details, 58)).color(pal().accent))
            .on_hover_text(details);
        let save = ui
            .horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut state.name)
                        .desired_width(260.)
                        .hint_text(tr("为当前筛选命名")),
                );
                primary(ui, tr("保存当前筛选"))
            })
            .inner;
        if save {
            match self.db.save_filter(&state.name, &current) {
                Ok(row) => {
                    state.filters.push(row);
                    state.name.clear();
                    self.notice = None;
                }
                Err(e) => {
                    self.note(e.to_string());
                    return false;
                }
            }
        }
        section(ui);
        if state.filters.is_empty() {
            muted(ui, tr("还没有常用筛选。"));
        }
        for row in &state.filters {
            let id = text(&row["id"]);
            let rev = row["rev"].as_u64().unwrap_or(0);
            let name = text(&row["name"]);
            let mut reuse = false;
            let mut change = None;
            ui.push_id(id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if state.editing == id {
                        ui.add(TextEdit::singleline(&mut state.rename).desired_width(240.));
                        if primary(ui, tr("保存名称")) {
                            change = Some(self.db.rename_filter(id, rev, &state.rename));
                        }
                        if link(ui, tr("取消")) {
                            state.editing.clear();
                        }
                    } else {
                        ui.label(RichText::new(truncate(name, 25)).strong())
                            .on_hover_text(name);
                        if state.deleting == id {
                            if outline(ui, tr("确认删除筛选")) {
                                change = Some(self.db.delete_filter(id, rev));
                            }
                            if link(ui, tr("取消")) {
                                state.deleting.clear();
                            }
                        } else {
                            reuse = link(ui, tr("使用"));
                            if link(ui, tr("改名")) {
                                state.deleting.clear();
                                state.rename = name.to_owned();
                                state.editing = id.into();
                            }
                            if link(ui, tr("删除")) {
                                state.editing.clear();
                                state.deleting = id.into();
                            }
                        }
                    }
                });
                let details = description(&self.data, &row["filter"]);
                ui.label(
                    RichText::new(truncate(&details, 54))
                        .small()
                        .color(pal().muted),
                )
                .on_hover_text(details);
                ui.separator();
            });
            if reuse {
                let f = row["filter"].clone();
                match self.reuse_filter(&f) {
                    Ok(()) => return true,
                    Err(e) => {
                        self.note(e.to_string());
                        return false;
                    }
                }
            }
            if let Some(result) = change {
                match result.and_then(|_| self.db.saved_filters()) {
                    Ok(filters) => {
                        state.filters = filters;
                        state.editing.clear();
                        state.deleting.clear();
                        self.notice = None;
                    }
                    Err(e) => self.note(e.to_string()),
                }
                return false;
            }
        }
        false
    }
}
