//! A directory, evidence of a past load and a logged call are independent.
//! Only follow a historical link if the same event is still readable.
use super::*;

fn visibility(r: &V) -> &'static str {
    if r["visibility"] == "seen" {
        "曾加载"
    } else {
        "未知"
    }
}

fn default_agent(report: &V) -> &str {
    list(&report["agents"])
        .iter()
        .max_by_key(|r| {
            let location = !list(&r["entryLocations"]).is_empty();
            let history = r["events"].as_u64().unwrap_or_default() > 0;
            (
                location && history,
                location || history,
                r["scopeKind"] == "client",
                r["active"] == true,
            )
        })
        .map(|r| text(&r["agent"]))
        .unwrap_or_default()
}

fn history_note(h: &V, events: &V) -> Option<&'static str> {
    Some(match text(&h["state"]) {
        "disabled" => tr("日志已停用，无法核对历史调用。"),
        "unsupported" => tr("此来源不提供客户端日志。"),
        "restricted" => tr("原始日志未启用或不可读"),
        "partial" => tr("日志不完整，只统计已读到的记录。"),
        "unconfirmed" => tr("尚未确认日志来源。"),
        _ if events == 0 => tr("在可读日志中未见此技能。"),
        _ => return None,
    })
}

impl App {
    pub(crate) fn open_capabilities(&mut self) {
        let slug = self
            .skill()
            .map(|s| text(&s["slug"]).to_owned())
            .unwrap_or_default();
        self.open_capabilities_for(&slug);
    }

    pub(crate) fn open_capabilities_for(&mut self, slug: &str) {
        let agents = self
            .advice
            .lab_agents(&self.db)
            .iter()
            .map(|a| a.kind.name())
            .collect::<Vec<_>>();
        let report = myskills::capabilities::snapshot(&self.data, slug, &agents);
        let agent = default_agent(&report).to_owned();
        self.open(Dialog::Capabilities(report));
        self.form.name = agent;
    }

    fn capability_skill_picker(&mut self, ui: &mut Ui, slug: &str) -> Option<String> {
        let label = if slug.is_empty() {
            tr("全部技能")
        } else {
            slug
        };
        let width = (ui.available_width() * 0.38).clamp(190., 316.);
        let mut next = None;
        ui.allocate_ui(vec2(width, ui.spacing().interact_size.y), |ui| {
            ComboBox::from_id_salt("scope-skill")
                .width(width)
                .truncate()
                .selected_text(label)
                .close_behavior(egui::popup::PopupCloseBehavior::CloseOnClickOutside)
                .show_ui(ui, |ui| {
                    ui.set_max_width(410.);
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                    ui.add(TextEdit::singleline(&mut self.form.text).hint_text(tr("搜索技能名称")));
                    let needle = self.form.text.trim().to_lowercase();
                    if needle.is_empty()
                        && ui
                            .selectable_label(slug.is_empty(), tr("全部技能"))
                            .clicked()
                    {
                        next = Some(String::new());
                    }
                    // Include names present only in the session index after uninstall.
                    let names = self
                        .lookup
                        .keys()
                        .map(String::as_str)
                        .chain(self.data.skills.iter().map(|s| text(&s["slug"])))
                        .filter(|s| {
                            !s.is_empty()
                                && (needle.is_empty() || s.to_lowercase().contains(&needle))
                        })
                        .collect::<BTreeSet<_>>();
                    if !needle.is_empty() && names.is_empty() {
                        muted(ui, tr("暂无"));
                    }
                    for name in names {
                        if ui.selectable_label(slug == name, name).clicked() {
                            next = Some(name.to_owned());
                        }
                    }

                    if next.is_some() {
                        ui.memory_mut(|m| m.close_popup());
                    }
                })
                .response
                .on_hover_text(label);
        });
        next.filter(|name| name != slug)
    }

    fn capability_controls(&mut self, ui: &mut Ui, report: &V) -> bool {
        let slug = text(&report["skill"]);
        let mut next = None;
        let mut settings = false;
        ui.horizontal_wrapped(|ui| {
            next = self.capability_skill_picker(ui, slug);
            let selected = self.form.name.clone();
            bounded_combo(ui, "scope-agent", tr(&selected), 178., |ui| {
                for row in list(&report["agents"]) {
                    let name = text(&row["agent"]);
                    ui.selectable_value(&mut self.form.name, name.to_owned(), tr(name));
                }
            });
            muted(ui, shown(&report["scanned"]));
            settings = link(ui, tr("检查连接"));
        });
        if settings {
            self.go(Page::Settings);
            self.nav.tab = 4;
            return true;
        }
        if let Some(name) = next {
            self.open_capabilities_for(&name);
            return true;
        }
        false
    }

    fn installation(&self, ui: &mut Ui, r: &V) {
        let entries = list(&r["entryLocations"]);
        if entries.is_empty() {
            muted(ui, tr(text(&r["directory"])));
            return;
        }
        ScrollArea::vertical()
            .max_height(110.)
            .id_salt(("skill-folders", text(&r["agent"])))
            .show(ui, |ui| {
                for entry in entries {
                    let location = self
                        .data
                        .skills
                        .iter()
                        .find(|s| s["id"] == entry["skillId"])
                        .and_then(|s| {
                            list(&s["locations"]).get(entry["locationIndex"].as_u64()? as usize)
                        })
                        .filter(|l| l["agent"] == r["agent"]);
                    let Some(loc) = location else {
                        muted(ui, tr("安装位置已变化，请重新扫描"));
                        continue;
                    };
                    let scope = tr(text(&entry["scope"]));
                    let issue = if entry["broken"] == true {
                        tr(" · 断链")
                    } else if entry["blocked"] == true {
                        tr(" · 受限")
                    } else if entry["link"] == true {
                        tr(" · 链接")
                    } else {
                        ""
                    };
                    let file = entry["entryName"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .unwrap_or(tr("入口文件名未知"));
                    ui.add(Label::new(em(format!("{scope}{issue} · {file}"), 14.)).wrap());
                    let path = display_path(&self.db, text(&loc["path"]));
                    ui.add(
                        Label::new(RichText::new(path).color(pal().muted).size(13.))
                            .wrap()
                            .selectable(true),
                    );
                }
            });
    }

    fn recent_event(&self, row: &V, slug: &str) -> Option<usize> {
        let last = &row["history"]["last"];
        let sid = text(&last["sid"]);
        let agent = text(&row["agent"]);
        let index = last["eventIndex"].as_u64()? as usize;
        if self.privacy_busy()
            || !matches!(text(&row["history"]["state"]), "available" | "partial")
            || last["retained"] == true
            || self.data.retained.contains(sid)
            || !myskills::access::enabled(&self.data.config, &format!("logs|{agent}"))
        {
            return None;
        }
        let session = self.data.sessions.get(self.threads.get(sid)?)?;
        let event = list(&session["events"]).get(index)?;
        (session["agent"] == agent
            && event["skill"] == slug
            && event["turn"] == last["turn"]
            && event["kind"] == last["kind"]
            && (event["failed"] == true) == (last["failed"] == true))
            .then_some(index)
    }

    fn call_history(&mut self, ui: &mut Ui, r: &V, slug: &str) {
        let history = &r["history"];
        if let Some(note) = history_note(history, &r["events"]) {
            muted(ui, note);
        }
        if history["retained"] == true {
            muted(ui, tr("含上次扫描保留的记录。"));
        }
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [
                ("loaded", tr("明确加载")),
                ("reads", tr("读取入口")),
                ("inferred", tr("推断读取")),
                ("requested", tr("仅有请求")),
                ("failed", tr("请求失败")),
            ] {
                if let Some(total) = history[key].as_u64().filter(|n| *n > 0) {
                    let color = if key == "failed" {
                        pal().warn
                    } else {
                        pal().text
                    };
                    ui.colored_label(color, format!("{label} {total}"));
                }
            }
        });
        let last = &history["last"];
        if let Some(turn) = last["turn"].as_u64().filter(|n| *n > 0) {
            let date = if last["time"].is_number() {
                shown(&last["time"])
            } else {
                tr("时间未知").into()
            };
            let kind = if last["failed"] == true {
                tr("请求失败")
            } else {
                match text(&last["kind"]) {
                    "loaded" => tr("明确加载"),
                    "read" => tr("读取入口"),
                    "inferred" => tr("推断读取"),
                    _ => tr("仅有请求"),
                }
            };
            let label = msg!("{} · 第 {} 轮", kind, turn);
            muted(ui, date);
            if let Some(index) = self.recent_event(r, slug) {
                if link(ui, &label) {
                    self.open_replay_event(text(&last["sid"]), slug, Some(index));
                }
            } else {
                muted(ui, label);
            }
        }
    }

    pub(crate) fn agent_capabilities(&mut self, ui: &mut Ui, report: &V) {
        if self.capability_controls(ui, report) {
            return;
        }
        let slug = text(&report["skill"]);
        if !slug.is_empty()
            && let Some(r) = list(&report["agents"])
                .iter()
                .find(|r| r["agent"] == self.form.name)
        {
            ui.add_space(5.);
            panel().inner_margin(12).show(ui, |ui| {
                ui.columns(3, |cols| {
                    heading(&mut cols[0], tr("安装位置"), 14.);
                    self.installation(&mut cols[0], r);
                    heading(&mut cols[1], tr("客户端可见性"), 14.);
                    cols[1].label(tr(visibility(r)));
                    muted(&mut cols[1], tr("目录和历史加载都不能证明现在可用。"));
                    heading(&mut cols[2], tr("历史调用"), 14.);
                    self.call_history(&mut cols[2], r, slug);
                });
            });
        } else {
            muted(
                ui,
                tr("“曾加载”只代表选中技能有明确的历史加载记录。已安装命令行不代表模型服务可用。"),
            );
        }
        ui.add_space(7.);
        self.capability_grid(ui, report);
    }

    fn capability_grid(&mut self, ui: &mut Ui, report: &V) {
        // Measure the viewport before the scroll area offers unlimited width.
        let gap = 10.;
        let column = ((ui.available_width() - 6. * gap - 18.) / 7.).max(80.);
        ScrollArea::both()
            .id_salt("capability-grid")
            .max_height((ui.ctx().screen_rect().height() * 0.42).min(374.))
            .show(ui, |ui| {
                Grid::new("capability-rows")
                    .striped(true)
                    .min_col_width(column - 1.)
                    .max_col_width(column)
                    .spacing(vec2(gap, 12.))
                    .show(ui, |ui| {
                        for label in [
                            "Agent",
                            tr("技能目录"),
                            tr("运行时可见"),
                            tr("日志"),
                            tr("分析连接"),
                            tr("隔离文本"),
                            tr("完整包"),
                        ] {
                            ui.add(Label::new(em(label, 14.)).wrap());
                        }
                        ui.end_row();
                        for r in list(&report["agents"]) {
                            let name = text(&r["agent"]);
                            let selected = self.form.name == name;
                            if ui
                                .add(
                                    Button::new(RichText::new(tr(name)).color(if selected {
                                        pal().accent
                                    } else {
                                        pal().text
                                    }))
                                    .fill(if selected { pal().tint } else { C::TRANSPARENT })
                                    .corner_radius(6)
                                    .stroke(Stroke::NONE)
                                    .min_size(vec2(column - 3., 25.))
                                    .truncate(),
                                )
                                .on_hover_text(tr(name))
                                .clicked()
                            {
                                self.form.name = name.to_string();
                            }
                            let state = self.advice.execution_state(name);
                            let isolation = myskills::capabilities::isolation(
                                name,
                                self.advice.has_client(name),
                            );
                            let dir = if r["directory"] == "已发现" {
                                msg!("{} 处", r["locations"])
                            } else {
                                text(&r["directory"]).into()
                            };
                            for (key, value) in [
                                ("directory", dir.as_str()),
                                ("runtime", visibility(r)),
                                ("logs", text(&r["logs"])),
                                ("analysis", state.unwrap_or(text(&r["analysis"]))),
                                ("isolation", isolation),
                                ("package", text(&r["package"])),
                            ] {
                                let color = if ["可用", "曾加载", "可隔离", "可读取"]
                                    .iter()
                                    .any(|s| tr(value) == tr(s))
                                {
                                    pal().accent
                                } else if ["登录失效", "受限", "有异常", "连接失败", "普通模式"]
                                    .iter()
                                    .any(|s| tr(value) == tr(s))
                                {
                                    pal().warn
                                } else if key == "directory"
                                    && r["locations"].as_u64().unwrap_or(0) > 0
                                {
                                    pal().text
                                } else {
                                    pal().muted
                                };
                                let rsp = ui
                                    .add(Label::new(RichText::new(tr(value)).color(color)).wrap());
                                if key == "runtime" && r["lastLoad"].is_number() {
                                    rsp.on_hover_text(msg!(
                                        "{} 条加载证据 · 最近 {}",
                                        r["loadEvents"],
                                        shown(&r["lastLoad"])
                                    ));
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(7.);
        muted(
            ui,
            tr(
                "FreeHand 保留工具与全局指令，单列普通工作流。检查完整包时先导出任务，在独立环境运行后再导入。",
            ),
        );
    }
}
