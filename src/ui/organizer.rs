use super::*;
use myskills::i18n::{msg, tr};
use myskills::organize::{Change, Labels, Summary, UNCATEGORIZED, Undo};
#[derive(Clone)]
pub(super) enum Action {
    Manage,
    Rules,
    Tags,
    Filters,
    Related,
    Create,
    Rename(String),
    Merge(String),
    Delete(String),
    Assign,
    Suggest,
    Scope,
    PromptDiff,
}
#[derive(Default)]
pub(super) struct Organizer {
    pub summary: Summary,
    pub picked: HashSet<String>,
    target: String,
    ids: Vec<String>,
    suggested: Vec<(String, String)>,
    skip: HashSet<String>,
    undo: Option<Undo>,
    feedback: String,
    pending: Option<Labels>,
}
impl Organizer {
    pub(super) fn can_undo(&self) -> bool {
        self.undo.is_some()
    }
}
fn sorted_categories(ds: &Dataset) -> Vec<(&str, &str)> {
    let mut sorted = ds
        .categories
        .iter()
        .map(|(id, name)| (id.as_str(), name.as_str()))
        .collect::<Vec<_>>();
    sorted.sort_unstable_by_key(|(_, name)| *name);
    sorted
}
fn category_name<'a>(ds: &'a Dataset, cat: Option<&str>) -> &'a str {
    match cat {
        None => tr("全部分类"),
        Some(id) => ds
            .categories
            .get(id)
            .map(String::as_str)
            .unwrap_or_else(|| tr(UNCATEGORIZED)),
    }
}
fn suggestion(ui: &mut Ui, icon: Glyph, tint: C, title: &str, desc: &str, action: &str) -> bool {
    let mut clicked = false;
    ui.add_space(3.);
    ui.horizontal(|ui| {
        let (icon_rect, _) = ui.allocate_exact_size(vec2(40., 40.), Sense::hover());
        ui.painter()
            .rect_filled(icon_rect, 10, tint.gamma_multiply(0.10));
        glyph(ui.painter(), icon_rect.center(), icon, tint);
        let w = ui.available_width() - 127.;
        ui.allocate_ui_with_layout(vec2(w, 44.), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            heading(ui, title, 16.);
            muted(ui, desc);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            clicked = outline(ui, action)
        });
    });
    ui.add_space(3.);
    ui.separator();
    clicked
}
impl App {
    pub(super) fn category_picker(&mut self, ui: &mut Ui) {
        let name = category_name(&self.data, self.nav.category.as_deref());
        ComboBox::from_id_salt("category-filter")
            .width(144.)
            .selected_text(truncate(name, 7))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.nav.category, None, tr("全部分类"));
                ui.selectable_value(
                    &mut self.nav.category,
                    Some(String::new()),
                    tr(UNCATEGORIZED),
                );
                for (id, label) in sorted_categories(&self.data) {
                    ui.selectable_value(&mut self.nav.category, Some(id.into()), label);
                }
            });
    }
    pub(super) fn open_organizer(&mut self, page: Page) {
        self.go(page);
    }
    pub(super) fn overview(&mut self, ui: &mut Ui) {
        page_header(ui, |ui| {
            heading(ui, tr("智能优化"), 26.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.nav.tab == 1 {
                    self.evaluation_link(ui);
                }
                if !self.evaluating() && primary(ui, tr("用 AI 分析")) {
                    self.run_advisor()
                }
                let history = tr("分析记录");
                let width = ui
                    .painter()
                    .layout_no_wrap(history.into(), FontId::new(14., medium()), pal().text)
                    .size()
                    .x
                    + 46.;
                let compact = width > ui.available_width();
                if tool(
                    ui,
                    Glyph::Clock,
                    if compact { "" } else { history },
                    if compact { 35. } else { width },
                    false,
                    tr("本次打开以来的报告"),
                ) {
                    self.advice_history();
                }
            });
        });
        ui.add_space(11.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            for (i, name) in [
                tr("全局体检"),
                tr("技能推荐"),
                tr("技能迭代"),
                tr("Prompt 优化"),
            ]
            .iter()
            .enumerate()
            {
                if tab(ui, name, self.nav.tab == i) {
                    self.nav.tab = i
                }
            }
            let name = self.advice.agent_name(&self.db);
            let label =
                ui.painter()
                    .layout_no_wrap(name.clone(), FontId::proportional(14.), pal().nav);
            // A wrapping row reports its full width even after laying out the tabs.
            let remaining = ui.available_rect_before_wrap().width();
            let compact = label.size().x + 62. > remaining;
            let width = if compact { 52. } else { label.size().x + 62. };
            ui.add_space((remaining - width - 1.).max(0.));
            let (r, res) = ui.allocate_exact_size(vec2(width, 34.), Sense::click());
            let p = ui.painter();
            if !compact {
                p.galley(
                    r.right_center() - vec2(23. + label.size().x, label.size().y / 2.),
                    label,
                    pal().nav,
                );
            }
            agent_badge(p, r.left_center() + vec2(19., 0.), &name);
            p.add(Shape::line(
                vec![
                    r.right_center() - vec2(14., 2.),
                    r.right_center() - vec2(9., -3.),
                    r.right_center() - vec2(4., 2.),
                ],
                Stroke::new(1.35_f32, pal().nav),
            ));
            let hint = format!("{} · {name}", tr("切换分析 Agent"));
            res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &hint));
            if res
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(hint)
                .clicked()
            {
                self.configure_advisor()
            }
        });
        ui.add_space(7.);
        ui.separator();
        ui.add_space(8.);
        ScrollArea::vertical()
            .id_salt(("organize", self.nav.tab))
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.feedback(ui);
                let tab = self.nav.tab;
                self.advice_body(ui, tab);
                if tab != 0 || self.nav.page != Page::Organize {
                    return;
                }
                self.local_health(ui);
                if self.nav.page == Page::Organize && self.nav.tab == 0 {
                    self.health(ui)
                }
            });
    }
    fn health(&mut self, ui: &mut Ui) {
        let t = pal();
        let total = ui.available_width();
        let gap = if total > 910. { 52. } else { 22. };
        let side = (total * 0.30).max(211.);
        let width = total - side - gap;
        let n = self.home.failed.len();
        let summary = &self.org.summary;
        let (reviewed, broken, identical, divergent) = (
            summary.reviewed,
            summary.broken,
            summary.identical,
            summary.divergent,
        );
        let frame = Frame::new()
            .corner_radius(13)
            .inner_margin(if width < 510. { 15 } else { 22 })
            .stroke(Stroke::new(1_f32, t.stroke));
        ui.horizontal_top(|ui|{
            ui.spacing_mut().item_spacing.x=gap;
            ui.allocate_ui_with_layout(vec2(width,0.),Layout::top_down(Align::Min),|ui|{
                ui.spacing_mut().item_spacing.x=10.;
                heading(ui,if self.home.latest.is_some(){tr("最近一次实验")}else{tr("会话复核")},18.);
                ui.add_space(6.);
                frame.fill(t.panel).show(ui,|ui|{
                    ui.set_width(ui.available_width());
                    if let Some(exp)=&self.home.latest{
                        let prompt=exp.plan["comparison"]=="prompt";
                        let result=exp.result();
                        let paired=exp.single_pair().is_some_and(|pair|pair["off"]["outcome"]=="fail"&&pair["on"]["outcome"]=="pass");
                        ui.horizontal_wrapped(|ui|{
                            ui.label(RichText::new(tr(" 对照结果 ")).background_color(t.tint).color(t.accent).size(13.));
                            ui.with_layout(Layout::right_to_left(Align::Center),|ui|muted(ui,&result));
                        });
                        ui.add_space(4.);
                        heading(ui,if paired&&prompt{tr("先改任务要求，再决定是否升级技能")}else if paired{tr("本次对照出现差异，建议增加用例复测")}else{tr("结合最近一次对照，复核改写效果")},21.);
                        let evidence=exp.single_pair().map(|pair|text(&pair["on"]["evidence"])).filter(|s|!s.is_empty()).unwrap_or(tr("请打开实验报告，核对配对条件和各组判定"));
                        paragraph(ui,&format!("{}。{}",truncate(evidence.trim_end_matches('。'),100),if list(&exp.plan["cases"]).len()==1{tr("目前只有一个用例，建议补测后再推广。")}else{tr("查看逐项判定和证据，再决定是否应用。")}),15.,24.);
                        ui.add_space(8.);
                        let (a,b,id)=(text(&exp.plan["cases"][0]["task"]).to_owned(),text(&exp.plan["cases"][0]["candidateTask"]).to_owned(),exp.id.clone());
                        ui.horizontal_wrapped(|ui|{
                            if prompt&&!b.is_empty()&&primary(ui,tr("查看原文与改写")){self.open(Dialog::Organize(Action::PromptDiff));self.form.text=a;self.form.name=b;}
                            if tool(ui,Glyph::Flask,tr("实验报告"),105.,false,tr("查看配对实验的结果和证据")){self.open_latest()}
                            if link(ui,tr("查看技能")){self.go(Page::Library);self.nav.id=id;}
                        });
                    }else{
                        heading(ui,tr("从一次真实会话开始"),21.);
                        paragraph(ui,tr("挑选有疑问的技能事件，检查后续是否恢复，标注交付结果，再保存为对照用例。"),15.,24.);
                        if primary(ui,tr("查看会话")){self.go(Page::Replay)}
                    }
                });
                ui.add_space(19.);
                heading(ui,tr("整理技能库"),18.);
                for (index,count,icon,color,name,desc,action) in [
                    (0,broken,Glyph::Link,t.warn,tr("个链接已失效"),tr("检查原目录，再决定修复路径或移除入口。"),tr("检查链接")),
                    (1,identical,Glyph::Copy,t.blue,tr("组副本内容相同"),tr("核对不同 Agent 是否依赖各自的安装位置。"),tr("查看副本")),
                    (2,divergent,Glyph::Layers,t.violet,tr("个名称有多个版本"),tr("区分工作草稿和已安装版本，保留需要的来源。"),tr("对照版本")),
                    (3,self.suggestion_count(),Glyph::Folder,t.sea,tr("个技能可按用途分组"),tr("根据名称匹配本机分类规则，逐项确认或批量采纳。"),tr("预览分类"))
                ]{if count>0&&suggestion(ui,icon,color,&format!("{count} {name}"),desc,action){
                    if index==3{self.suggest_groups()}else{self.show_cleanup(index)}
                }}
                if broken+identical+divergent+self.suggestion_count()==0{muted(ui,tr("当前没有待整理项。"))}
            });
            ui.allocate_ui_with_layout(vec2(side,0.),Layout::top_down(Align::Min),|ui|{
                ui.spacing_mut().item_spacing.x=10.;
                heading(ui,tr("复核进度"),18.);
                ui.add_space(6.);
                frame.show(ui,|ui|{
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui|{ui.label(em(n.to_string(),26.).color(t.warn));ui.label(tr("条失败信号待复核"));});
                    paragraph(ui,&msg!("已复核 {reviewed} 项技能表现。入口失败可以作为线索，交付结果还需要人工核验。", reviewed),14.,23.);
                    ui.add_space(8.);
                    if tool(ui,Glyph::Rewind,tr("查看会话证据"),134.,false,tr("跳到待复核的会话回合")){
                        if let Some(&(i,j))=self.home.failed.first(){
                            let ds=self.data.clone();let r=&ds.sessions[i];let e=&r["events"][j];
                            let (sid,slug)=(text(&r["id"]),text(&e["skill"]));self.session(sid,slug);self.replay.focus_event(sid,slug,e["turn"].as_i64().unwrap_or_default())
                        }else{self.go(Page::Replay)}
                    }
                });
                ui.add_space(20.);
                heading(ui,tr("分析范围"),18.);
                muted(ui,msg!("本机索引 · {}", shown(&self.data.status["finished"])));
                for (k,v) in [(tr("技能名"),self.home.visible),(tr("含技能事件的会话"),self.home.active.len()),(tr("会话来源"),self.home.sources)]{
                    ui.horizontal(|ui|{muted(ui,k);ui.with_layout(Layout::right_to_left(Align::Center),|ui|heading(ui,&v.to_string(),15.));});ui.separator();
                }
                ui.horizontal_wrapped(|ui|{
                    if link(ui,tr("调整来源")){self.go(Page::Settings);self.nav.tab=0}
                    if link(ui,tr("查看口径")){self.open(Dialog::Organize(Action::Scope))}
                });
            });
        });
    }
    pub(super) fn collection(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        let archive = self.nav.page == Page::Archived;
        let category = self.nav.category.as_deref();
        let title_text = if archive {
            tr("已归档")
        } else if category.is_some() {
            category_name(&ds, category)
        } else {
            tr("我的技能")
        };
        page_header(ui, |ui| {
            heading(ui, &truncate(title_text, 16), 24.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !archive && outline(ui, tr("管理分类")) {
                    self.open(Dialog::Organize(Action::Manage))
                }
                if !archive
                    && !self.org.summary.suggestions.is_empty()
                    && outline(ui, tr("分类建议"))
                {
                    self.suggest_groups()
                }
            });
        });
        self.feedback(ui);
        muted(
            ui,
            if archive {
                tr("归档只在工作台中隐藏，原文件和安装位置保持不变。")
            } else {
                tr("同一实体只显示一次，独立副本可分别分类。")
            },
        );
        ui.horizontal_wrapped(|ui| {
            let search = ui.add(
                TextEdit::singleline(&mut self.nav.query)
                    .margin(Margin::symmetric(10, 8))
                    .desired_width((ui.available_width() - 455.).clamp(144., 320.))
                    .hint_text(tr("搜索技能或目录")),
            );
            if self.search_next {
                search.request_focus();
                self.search_next = false
            }
            let prev = self.nav.agent.clone();
            selector(
                ui,
                "organize-agent",
                &mut self.nav.agent,
                tr("全部位置"),
                self.agents.clone(),
            );
            let mine = self.nav.personal;
            if !archive {
                ComboBox::from_id_salt("personal")
                    .width(125.)
                    .selected_text(if mine {
                        tr("个人与共享")
                    } else {
                        tr("全部来源")
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.nav.personal, true, tr("个人与共享"));
                        ui.selectable_value(&mut self.nav.personal, false, tr("全部来源"));
                    });
                if tool(
                    ui,
                    Glyph::Grid,
                    tr("按 Agent"),
                    97.,
                    false,
                    tr("沿用当前筛选查看安装矩阵"),
                ) {
                    self.go(Page::Matrix)
                }
            }
            if search.changed() || prev != self.nav.agent || mine != self.nav.personal {
                self.org.picked.clear()
            }
        });
        if self.nav.page == Page::Matrix {
            return;
        }
        let q = self.nav.query.trim().to_lowercase();
        let rows: Vec<_> = ds
            .skills
            .iter()
            .enumerate()
            .filter(|(i, s)| self.matches_skill(s, *i, &q))
            .map(|(_, s)| s)
            .collect();
        if rows.is_empty() {
            ui.add_space(32.);
            ui.vertical_centered(|ui| {
                sub(
                    ui,
                    if archive {
                        if q.is_empty() && self.nav.agent.is_empty() {
                            tr("还没有归档的技能")
                        } else {
                            tr("没有匹配的归档项目")
                        }
                    } else {
                        tr("没有匹配的技能")
                    },
                );
                if !archive && self.nav.category.is_some() {
                    muted(ui, tr("在「我的技能」勾选条目后，选择「移到分类」。"))
                }
                if archive && (!q.is_empty() || !self.nav.agent.is_empty()) {
                    if outline(ui, tr("清除筛选")) {
                        self.nav.query.clear();
                        self.nav.agent.clear();
                    }
                } else if outline(
                    ui,
                    if archive {
                        tr("查看我的技能")
                    } else {
                        tr("查看全部来源")
                    },
                ) {
                    self.open_organizer(Page::Collection);
                    self.nav.personal = archive;
                }
            });
            return;
        }
        let mut all = self.org.picked.len() == rows.len();
        let n = self.org.picked.len();
        Frame::new()
            .inner_margin(Margin::symmetric(8, 6))
            .corner_radius(8)
            .fill(if n > 0 { pal().tint } else { pal().soft })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let mut selected = String::new();
                    if n > 0 {
                        let locs: usize = rows
                            .iter()
                            .filter(|s| self.org.picked.contains(text(&s["id"])))
                            .map(|s| list(&s["locations"]).len())
                            .sum();
                        selected = msg!("已选 {n} 项 · {locs} 个位置", n, locs);
                    }
                    let toggle = Checkbox::new(
                        &mut all,
                        if n > 0 {
                            selected
                        } else {
                            msg!("全选匹配的 {} 项", rows.len())
                        },
                    )
                    .indeterminate(n > 0 && n < rows.len());
                    if ui.add(toggle).changed() {
                        self.org.picked.clear();
                        if all {
                            self.org
                                .picked
                                .extend(rows.iter().map(|s| text(&s["id"]).to_string()));
                        }
                    }
                    if !self.org.picked.is_empty() {
                        let ids = || {
                            rows.iter()
                                .filter(|s| self.org.picked.contains(text(&s["id"])))
                                .map(|s| text(&s["id"]).to_owned())
                                .collect::<Vec<_>>()
                        };
                        if link(ui, tr("移到分类")) {
                            self.assign_items(ids())
                        } else if link(
                            ui,
                            if archive {
                                tr("取消归档")
                            } else {
                                tr("归档")
                            },
                        ) {
                            self.edit_categories(
                                Change::Archive(&ids(), !archive),
                                if archive {
                                    tr("已恢复到技能库")
                                } else {
                                    tr("已归档，保留原位置")
                                },
                            );
                        } else if link(ui, tr("管理位置")) {
                            self.cleanup_locations(ids())
                        } else if link(ui, tr("取消选择")) {
                            self.org.picked.clear();
                        }
                    } else {
                        let title = tr("分类       安装位置");
                        let width = ui
                            .painter()
                            .layout_no_wrap(title.into(), FontId::proportional(13.), pal().muted)
                            .size()
                            .x;
                        let remaining = ui.available_rect_before_wrap().width();
                        ui.add_space((remaining - width - 2.).max(0.));
                        muted(ui, title);
                    }
                });
            });
        ui.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical()
            .auto_shrink([false; 2])
            .id_salt((
                "collection",
                archive,
                self.nav.category.clone(),
                &q,
                self.nav.agent.clone(),
                self.nav.personal,
            ))
            .show_rows(ui, 61., rows.len(), |ui, range| {
                for idx in range {
                    let s = rows[idx];
                    let id = text(&s["id"]);
                    ui.push_id(id, |ui| {
                        let mut check = self.org.picked.contains(id);
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), 60.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add_space(6.);
                                if ui.checkbox(&mut check, "").changed() {
                                    if check {
                                        self.org.picked.insert(id.into());
                                    } else {
                                        self.org.picked.remove(id);
                                    }
                                }
                                let (r, _) = ui.allocate_exact_size(vec2(33., 33.), Sense::hover());
                                tile(ui.painter(), r, text(&s["slug"]));
                                let width = ui.available_width() - 232.;
                                let (rect, res) =
                                    ui.allocate_exact_size(vec2(width, 55.), Sense::click());
                                let p = ui.painter();
                                let color = if res.hovered() {
                                    pal().accent
                                } else {
                                    pal().text
                                };
                                let gal = clipped(
                                    p,
                                    title(s),
                                    FontId::new(15., medium()),
                                    color,
                                    width - 2.,
                                );
                                p.galley(rect.left_top() + vec2(0., 6.), gal, color);
                                let loc = &s["locations"][0];
                                let mut line = library::location_summary(s);
                                let n = self.ids(text(&s["slug"])).len();
                                if !status(s).is_empty() {
                                    line.push_str(&format!(" · {}", status(s)));
                                } else if n > 0 {
                                    line.push_str(&msg!(" · {n} 条记录", n));
                                }
                                let gal = clipped(
                                    p,
                                    &line,
                                    FontId::proportional(13.),
                                    pal().muted,
                                    width - 2.,
                                );
                                p.galley(rect.left_top() + vec2(0., 30.), gal, pal().muted);
                                res.widget_info(|| {
                                    WidgetInfo::labeled(WidgetType::Button, true, title(s))
                                });
                                if res
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "{}\n{}",
                                        title(s),
                                        display_path(&self.db, text(&loc["path"]))
                                    ))
                                    .clicked()
                                {
                                    self.open_row(s, 0);
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if outline(ui, tr("位置")) {
                                        self.open_row(s, 3)
                                    }
                                    let name = category_name(&ds, Some(text(&s["category"])));
                                    let label = RichText::new(name).color(pal().accent).size(14.);
                                    if ui
                                        .add(Button::new(label).frame(false).truncate())
                                        .on_hover_text(name)
                                        .clicked()
                                    {
                                        self.assign_items(vec![id.into()])
                                    }
                                });
                            },
                        );
                        ui.painter().hline(
                            ui.min_rect().x_range(),
                            ui.min_rect().bottom(),
                            Stroke::new(1_f32, pal().line),
                        );
                    });
                }
            });
    }
    fn open_row(&mut self, s: &V, index: usize) {
        self.go(Page::Library);
        self.nav.id = text(&s["id"]).into();
        self.nav.tab = index;
        if s["archived"] == true {
            self.nav.filter = "已归档".into();
        }
    }
    pub(super) fn assign_items(&mut self, ids: Vec<String>) {
        self.org.target = ids
            .first()
            .and_then(|id| self.data.skills.iter().find(|s| s["id"] == *id))
            .map(|s| text(&s["category"]).to_string())
            .unwrap_or_default();
        self.org.ids = ids;
        self.open(Dialog::Organize(Action::Assign));
    }
    pub(super) fn suggestion_count(&self) -> usize {
        self.org.summary.suggested_names.len()
    }
    pub(super) fn suggest_groups(&mut self) {
        self.org.suggested = self
            .org
            .summary
            .suggested_names
            .clone()
            .into_iter()
            .collect();
        self.org.suggested.sort_by(|a, b| a.1.cmp(&b.1));
        self.org.skip.clear();
        self.open(Dialog::Organize(Action::Suggest));
    }
    pub(super) fn apply_pending_labels(&mut self) {
        if let Some(labels) = self.org.pending.take() {
            // Drop weak preview references without decoding the session index again.
            match Arc::try_unwrap(std::mem::take(&mut self.data)) {
                Ok(mut data) => {
                    let result = labels.apply(&mut data);
                    self.data = Arc::new(data);
                    if let Err(e) = result {
                        self.note(e.to_string());
                        return;
                    }
                    self.org.summary.relabel(&self.data);
                    self.org.picked.clear();
                    self.home.refresh_labels(&self.data);
                    self.cleanup.invalidate();
                }
                Err(data) => {
                    self.data = data;
                    self.reload()
                }
            }
            if self
                .nav
                .category
                .as_ref()
                .is_some_and(|k| !k.is_empty() && !self.data.categories.contains_key(k))
            {
                self.nav.category = None;
            }
            self.selected.retain(|id| {
                self.data
                    .skills
                    .iter()
                    .any(|s| s["id"] == *id && s["archived"] != true)
            });
        }
    }
    pub(super) fn feedback(&mut self, ui: &mut Ui) {
        if self.org.feedback.is_empty() {
            return;
        }
        Frame::new()
            .inner_margin(Margin::symmetric(12, 3))
            .corner_radius(8)
            .fill(pal().tint)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&self.org.feedback).color(pal().accent));
                    if self.org.undo.is_some() && link(ui, tr("撤销")) {
                        let undo = self.org.undo.take().unwrap();
                        match self.db.undo_organize(&undo) {
                            Ok(()) => {
                                self.org.pending = Some(undo.before);
                                self.org.feedback = tr("已撤销上一步").into();
                            }
                            Err(e) => self.org.feedback = e.to_string(),
                        }
                    }
                    if link(ui, tr("关闭")) {
                        self.org.feedback.clear();
                        self.org.undo = None
                    }
                });
            });
    }
    pub(super) fn accept_labels(&mut self, u: Undo, success: &str) {
        self.org.pending = Some(u.after.clone());
        self.org.undo = Some(u);
        self.org.feedback = success.into();
        self.org.picked.clear();
        self.notice = None;
    }
    pub(super) fn edit_categories(&mut self, c: Change<'_>, success: &str) -> bool {
        match self.db.organize(c) {
            Ok(u) => {
                self.accept_labels(u, success);
                true
            }
            Err(e) => {
                self.note(e.to_string());
                false
            }
        }
    }
    pub(super) fn organize_dialog(&mut self, ui: &mut Ui, action: &Action) -> bool {
        let ds = self.data.clone();
        match action {
            Action::Tags | Action::Rules => {
                return self.rule_dialog(ui, matches!(action, Action::Tags));
            }
            Action::Filters => return self.filter_dialog(ui),
            Action::Related => return self.related_dialog(ui),
            Action::PromptDiff => {
                heading(ui, tr("原文与改写"), 21.);
                for (name, draft) in [
                    (tr("原文"), &self.form.text),
                    (tr("改写稿"), &self.form.name),
                ] {
                    ui.horizontal(|ui| {
                        heading(ui, name, 16.);
                        if link(ui, tr("复制")) {
                            ui.ctx().copy_text(draft.clone())
                        }
                    });
                    paragraph(ui, draft, 14., 22.);
                }
                if primary(ui, tr("查看实验报告")) {
                    self.open_latest();
                    return true;
                }
            }
            Action::Scope => {
                sub(ui, tr("本机快照"));
                let m = &self.org.summary;
                paragraph(
                    ui,
                    &msg!(
                        "{} 个技能条目来自 {} 个位置。同一实体的链接合并计算，独立副本分别保留。",
                        m.total,
                        m.locations
                    ),
                    15.,
                    25.,
                );
                section(ui);
                sub(ui, tr("运行证据"));
                paragraph(
                    ui,
                    &msg!(
                        "共 {} 个线程，{} 个有技能事件，已核验 {} 条技能结果。推断与读取记录均不能代替交付验收。",
                        ds.sessions.len(),
                        m.with_events,
                        m.reviewed
                    ),
                    15.,
                    25.,
                );
                muted(ui, msg!("最近盘点  {}", shown(&ds.status["inventory"])));
                if primary(ui, tr("查看我的技能")) {
                    self.open_organizer(Page::Collection);
                    return true;
                }
            }
            Action::Manage => {
                let cats = sorted_categories(&ds);
                ui.horizontal_wrapped(|ui| {
                    sub(ui, tr("管理分类"));
                    if self.suggestion_count() > 0 && link(ui, tr("分类建议")) {
                        self.suggest_groups();
                    }
                    if link(ui, tr("＋  新建分类")) {
                        self.open(Dialog::Organize(Action::Create))
                    }
                    if link(ui, tr("整理规则")) {
                        self.start_rules();
                    }
                    if link(ui, tr("常用筛选")) {
                        self.manage_filters();
                    }
                });
                muted(
                    ui,
                    tr("将技能拖到左侧分类，或多选后一起移动。分类仅保存在本机。"),
                );
                if let Some(count) = self.org.summary.counts.get("")
                    && link(ui, &msg!("未分类    {count} 份来源  →", count))
                {
                    self.library_section("");
                    return true;
                }
                if cats.is_empty() {
                    muted(ui, tr("暂时没有分类。先创建一个，或从分类建议开始。"))
                }
                for &(id, name) in &cats {
                    ui.separator();
                    ui.horizontal(|ui| {
                        if link(ui, &truncate(name, 13)) {
                            self.library_section(id);
                        }
                        muted(
                            ui,
                            msg!(
                                "{} 项",
                                ds.skills.iter().filter(|s| s["category"] == id).count()
                            ),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if link(ui, tr("删除")) {
                                self.open(Dialog::Organize(Action::Delete(id.into())))
                            }
                            if cats.len() > 1 && link(ui, tr("合并")) {
                                self.open(Dialog::Organize(Action::Merge(id.into())));
                                self.org.target =
                                    cats.iter().find(|(i, _)| *i != id).unwrap().0.into();
                            }
                            if link(ui, tr("改名")) {
                                self.open(Dialog::Organize(Action::Rename(id.into())));
                                self.form.name = name.into()
                            }
                        });
                    });
                }
            }
            Action::Create | Action::Rename(_) => {
                let create = matches!(action, Action::Create);
                sub(
                    ui,
                    if create {
                        tr("新建分类")
                    } else {
                        tr("修改分类名称")
                    },
                );
                let edit = ui.add(
                    TextEdit::singleline(&mut self.form.name)
                        .char_limit(32)
                        .hint_text(tr("分类名称"))
                        .desired_width(f32::INFINITY),
                );
                if self.form.cursor == 0 {
                    edit.request_focus();
                    self.form.cursor = 1;
                }
                if primary(ui, tr("保存"))
                    || edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    let name = self.form.name.clone();
                    return self.edit_categories(
                        if let Action::Rename(id) = action {
                            Change::Rename(id, &name)
                        } else {
                            Change::Create(&name)
                        },
                        tr("分类已保存"),
                    );
                }
            }
            Action::Merge(id) | Action::Delete(id) => {
                let merge = matches!(action, Action::Merge(_));
                let label = category_name(&ds, Some(id));
                let count = ds.skills.iter().filter(|s| s["category"] == *id).count();
                sub(
                    ui,
                    &format!(
                        "{}「{}」",
                        if merge { tr("合并") } else { tr("删除") },
                        label
                    ),
                );
                muted(
                    ui,
                    msg!(
                        "当前索引有 {count} 个条目属于此分类，含归档。暂时离线的条目一并更新。",
                        count
                    ),
                );
                if merge {
                    self.pick_target(ui, Some(id));
                } else {
                    muted(ui, tr("原条目将回到未分类，保留文件、归档状态和会话历史。"))
                }
                if primary(
                    ui,
                    if merge {
                        tr("确认合并")
                    } else {
                        tr("删除分类")
                    },
                ) {
                    let dst = if merge {
                        self.org.target.clone()
                    } else {
                        String::new()
                    };
                    return self
                        .edit_categories(Change::Merge(id, &dst), tr("分类已更新，原文件不变"));
                }
            }
            Action::Assign => {
                sub(ui, &msg!("为 {} 项选择分类", self.org.ids.len()));
                self.pick_target(ui, None);
                muted(ui, tr("或直接填写新分类名"));
                ui.add(
                    TextEdit::singleline(&mut self.form.name)
                        .char_limit(32)
                        .hint_text(tr("新分类名称"))
                        .desired_width(270.),
                );
                let ids = self.org.ids.clone();
                if primary(ui, tr("确认移动")) {
                    let name = self.form.name.trim();
                    if !name.is_empty() {
                        let assignments = ids
                            .iter()
                            .map(|id| (id.clone(), name.to_owned()))
                            .collect::<Vec<_>>();
                        return self.edit_categories(
                            Change::Group(&assignments),
                            tr("已更新所选技能的分类"),
                        );
                    }
                    let dst = self.org.target.clone();
                    return self.edit_categories(
                        Change::Assign(&ids, &dst),
                        &msg!(
                            "已将 {} 项移到「{}」",
                            ids.len(),
                            category_name(&ds, Some(&dst))
                        ),
                    );
                }
            }
            Action::Suggest => {
                sub(ui, tr("分类建议"));
                let rows = &mut self.org.suggested;
                if rows.is_empty() {
                    muted(
                        ui,
                        tr("当前没有待采纳的建议，已分类和已归档的技能会保留原有设置。"),
                    );
                    return primary(ui, tr("完成"));
                }
                muted(
                    ui,
                    msg!(
                        "按关键词为 {} 个未分类技能分组。可逐项调整，已有分类保持不变。",
                        rows.len()
                    ),
                );
                let options = self
                    .org
                    .summary
                    .suggested_names
                    .values()
                    .chain(ds.categories.values())
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>();
                ui.horizontal(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.form.name)
                            .hint_text(tr("搜索技能名称"))
                            .desired_width((ui.available_width() - 176.).max(100.)),
                    );
                    selector(
                        ui,
                        "suggest-filter",
                        &mut self.form.group,
                        tr("全部分类"),
                        options.iter().cloned(),
                    );
                });
                let q = self.form.name.trim().to_lowercase();
                let visible = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, (slug, cat))| {
                        (self.form.group.is_empty() || self.form.group == *cat)
                            && (q.is_empty() || slug.to_lowercase().contains(&q))
                    })
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>();
                let skip = &mut self.org.skip;
                let mut all = visible.iter().all(|&i| !skip.contains(&rows[i].0));
                if visible.is_empty() {
                    muted(ui, tr("没有匹配的建议"));
                } else if ui
                    .checkbox(&mut all, msg!("全选当前列表 · {} 项", visible.len()))
                    .changed()
                {
                    for &i in &visible {
                        if all {
                            skip.remove(&rows[i].0);
                        } else {
                            skip.insert(rows[i].0.clone());
                        }
                    }
                }
                ScrollArea::vertical()
                    .id_salt("suggestions")
                    .max_height(310.)
                    .show_rows(ui, 36., visible.len(), |ui, range| {
                        for idx in range {
                            let (slug, cat) = &mut rows[visible[idx]];
                            ui.push_id(slug.as_str(), |ui| {
                                ui.horizontal(|ui| {
                                    let mut on = !skip.contains(slug);
                                    if ui.checkbox(&mut on, "").changed() {
                                        if on {
                                            skip.remove(slug);
                                        } else {
                                            skip.insert(slug.clone());
                                        }
                                    }
                                    ui.add_sized(
                                        [(ui.available_width() - 176.).max(40.), 34.],
                                        Label::new(slug.as_str()).truncate(),
                                    )
                                    .on_hover_text(slug.as_str());
                                    bounded_combo(ui, "suggest-target", &cat.clone(), 156., |ui| {
                                        for name in &options {
                                            ui.selectable_value(cat, name.clone(), name);
                                        }
                                    });
                                });
                            });
                        }
                    });
                let n = rows.len() - skip.len();
                if n > 0 && primary(ui, &msg!("采纳 {n} 项", n)) {
                    let chosen = rows
                        .iter()
                        .filter(|(slug, _)| !skip.contains(slug))
                        .map(|(slug, cat)| (slug.as_str(), cat))
                        .collect::<BTreeMap<_, _>>();
                    let assignments = ds
                        .skills
                        .iter()
                        .filter(|s| text(&s["category"]).is_empty() && s["archived"] != true)
                        .filter_map(|s| {
                            chosen
                                .get(text(&s["slug"]))
                                .map(|&name| (text(&s["id"]).to_owned(), name.clone()))
                        })
                        .collect::<Vec<_>>();
                    return self.edit_categories(
                        Change::Suggest(&assignments),
                        &msg!("已为 {n} 项技能分类", n),
                    );
                }
            }
        }
        false
    }
    fn pick_target(&mut self, ui: &mut Ui, exclude: Option<&String>) {
        ComboBox::from_id_salt("target-category")
            .width(270.)
            .selected_text(category_name(&self.data, Some(&self.org.target)))
            .show_ui(ui, |ui| {
                if exclude.is_none() {
                    ui.selectable_value(&mut self.org.target, String::new(), tr(UNCATEGORIZED));
                }
                for (id, name) in sorted_categories(&self.data) {
                    if exclude.map(String::as_str) != Some(id) {
                        ui.selectable_value(&mut self.org.target, id.to_owned(), name);
                    }
                }
            });
    }
}
