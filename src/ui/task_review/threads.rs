use super::panels::{duration, hint_width, ratio, tile, value};
use super::*;
use myskills::i18n::{msg, tr};

pub(super) fn stamp(t: &Delivery) -> String {
    if t.latest > 0. {
        shown(&json!(t.latest))
    } else {
        tr("时间未知").into()
    }
}
fn name(r: &V) -> String {
    format!(
        "{}  ·  {}  ·  {}",
        truncate(myskills::i18n::project(text(&r["project"])), 22),
        text(&r["agent"]),
        short(&r["id"])
    )
}
impl Review {
    pub(super) fn threads(
        &mut self,
        ui: &mut Ui,
        ds: &Dataset,
        t: &Delivery,
        cmd: &mut Option<Command>,
    ) {
        let parts = &t.parts;
        muted(
            ui,
            tr("点击线程查看用量与归属。拆分只调整本机分组，分段时不分摊线程总量。"),
        );
        ScrollArea::vertical()
            .id_salt("thread-list")
            .max_height(160.)
            .show_rows(ui, 34., parts.len(), |ui, range| {
                for i in range {
                    let p = &parts[i];
                    let r = &ds.sessions[p.session];
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            let role = if t.uncertain {
                                tr("待确认")
                            } else if i == 0 {
                                tr("主线程")
                            } else {
                                tr("子线程")
                            };
                            if ui
                                .selectable_label(
                                    i == self.part,
                                    msg!(
                                        "{role}   {}   ·   第 {}–{} 轮",
                                        role,
                                        name(r),
                                        p.start,
                                        p.end
                                    ),
                                )
                                .clicked()
                            {
                                self.part = i;
                                self.split = p.start + 1;
                                self.parent.clear();
                                self.parent_turn = 1;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if link(ui, tr("查看线程")) {
                                    let j = list(&r["events"])
                                        .iter()
                                        .position(|e| p.contains(e["turn"].as_i64().unwrap_or(1)));
                                    *cmd = Some(Command::Event(p.session, j));
                                }
                                muted(ui, shown(&r["time"]));
                            });
                        });
                    });
                }
            });
        let p = &parts[self.part.min(parts.len() - 1)];
        let row = &ds.sessions[p.session];
        let sid = text(&row["id"]);
        let usage = &row["usage"];
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            sub(ui, tr("所选线程"));
            muted(
                ui,
                format!(
                    "{}  ·  {}  ·  {}",
                    truncate(text(&row["model"]), 28),
                    duration(&row["elapsedMs"]),
                    text(&usage["source"])
                ),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for (label, v) in [
                (tr("总量"), &row["tokens"]),
                (tr("输入"), &usage["input"]),
                (tr("输出"), &usage["output"]),
                (tr("缓存命中"), &usage["cached"]),
                (tr("重试"), &usage["retries"]),
            ] {
                ui.label(format!("{label} {}", value(v)));
            }
            if let Some(cost) = usage["costUsd"].as_f64() {
                ui.label(msg!("费用 $ {cost:.4}", format_args!("{cost:.4}")));
            } else {
                muted(ui, tr("费用未知"));
            }
        });
        muted(
            ui,
            tr("用量以来源回执为准。已含缓存的输入不再重复加计；缺少价格时不估算费用。"),
        );
        if p.end > p.start || p.start > 1 {
            ui.horizontal_wrapped(|ui| {
                if p.end > p.start {
                    muted(ui, tr("从第"));
                    ui.add(DragValue::new(&mut self.split).range((p.start + 1)..=p.end));
                    muted(ui, tr("轮开始"));
                    if outline(ui, tr("拆为新任务")) {
                        *cmd = Some(Command::Split(sid.into(), self.split, true));
                    }
                }
                if p.start > 1 && link(ui, tr("并回前一段")) {
                    *cmd = Some(Command::Split(sid.into(), p.start, false));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if link(ui, tr("单独作为任务")) {
                *cmd = Some(Command::Assign(sid.into(), Some(String::new())));
            }
            if link(ui, tr("恢复原始归属")) {
                *cmd = Some(Command::Assign(sid.into(), None));
            }
            muted(ui, tr("归属改变后需重新确认验收结果。"));
        });
        ui.collapsing(tr("指定父线程及对应回合"), |ui| {
            ui.horizontal_wrapped(|ui| {
                let dest = ds.sessions.iter().find(|r| r["id"] == self.parent);
                let label = dest.map(name).unwrap_or_else(|| tr("选择父线程").into());
                bounded_combo(ui, "parent", &label, 310., |ui| {
                    let hint = tr("筛选项目、Agent 或线程编号");
                    ui.add(
                        TextEdit::singleline(&mut self.search)
                            .desired_width(hint_width(ui, hint, 280.))
                            .hint_text(hint),
                    )
                    .on_hover_text(hint);
                    let q = self.search.trim().to_lowercase();
                    let candidates = ds.sessions.iter().filter(|r| {
                        r["id"] != sid
                            && (q.is_empty()
                                || name(r).to_lowercase().contains(&q)
                                || text(&r["id"]).contains(&q))
                    });
                    for r in candidates.take(60) {
                        ui.selectable_value(
                            &mut self.parent,
                            text(&r["id"]).into(),
                            format!("{}  {}", name(r), shown(&r["time"])),
                        );
                    }
                    muted(ui, tr("最多显示 60 条，可继续输入缩小范围。"));
                });
                let turns = dest.and_then(|r| r["turns"].as_i64()).unwrap_or(1).max(1);
                ui.add(
                    DragValue::new(&mut self.parent_turn)
                        .range(1..=turns)
                        .prefix(tr("第 "))
                        .suffix(tr(" 轮")),
                );
                if ui
                    .add_enabled_ui(dest.is_some(), |ui| outline(ui, tr("确认归属")))
                    .inner
                {
                    *cmd = Some(Command::Assign(sid.into(), Some(self.parent.clone())));
                }
            });
        });
    }

    pub(super) fn quality(&mut self, ui: &mut Ui, ds: &Dataset) {
        let m = self
            .metrics
            .get_or_insert_with(|| ds.tasks.metrics(&ds.sessions));
        muted(
            ui,
            msg!(
                "全部索引 · {} 项交付，{} 项归属待确认。共同交付只计一次，快捷印象不计入通过率。",
                value(&m["tasks"]),
                value(&m["uncertain"])
            ),
        );
        ui.columns(3, |cols| {
            tile(
                &mut cols[0],
                tr("首次通过"),
                &ratio(&m["firstPass"], &m["firstKnown"]),
                true,
            );
            tile(
                &mut cols[1],
                tr("最终通过"),
                &ratio(&m["finalPass"], &m["finalKnown"]),
                false,
            );
            tile(
                &mut cols[2],
                tr("正式验收覆盖"),
                &ratio(&m["reviewed"], &m["tasks"]),
                false,
            );
        });
        ui.add_space(6.);
        sub(ui, tr("返工与耗时"));
        ui.horizontal_wrapped(|ui| {
            for (label, v) in [
                (tr("纠正次数已知"), &m["correctionsKnown"]),
                (tr("发生返工"), &m["rework"]),
                (tr("已确认纠正"), &m["corrections"]),
                (tr("耗时已知"), &m["elapsedMs"]["known"]),
            ] {
                ui.label(format!("{label} {}", value(v)));
            }
        });
        muted(
            ui,
            msg!(
                "耗时中位数 {}    P90 {}    有用量记录 {} 项",
                duration(&m["elapsedMs"]["median"]),
                duration(&m["elapsedMs"]["p90"]),
                value(&m["tokens"]["known"])
            ),
        );
        ui.horizontal_wrapped(|ui| {
            let fee = &m["costUsd"];
            let unit = match (fee["reviewedTotal"].as_f64(), fee["reviewedKnown"].as_u64()) {
                (Some(n), Some(k)) if k > 0 => {
                    msg!(
                        "美元 {:.4} / 项 · {} 项已计费",
                        format_args!("{:.4}", n / k as f64),
                        k
                    )
                }
                _ => tr("缺少验收费用记录").into(),
            };
            muted(
                ui,
                msg!(
                    "需求追加 {} 次（{} 项已知）   ·   {unit}",
                    value(&m["additions"]),
                    value(&m["additionsKnown"]),
                    unit
                ),
            );
        });
        sub(ui, tr("触发与职责"));
        let z = &m["trigger"];
        ui.horizontal_wrapped(|ui| {
            ui.label(msg!("应加载时命中  {}", ratio(&z["hits"], &z["positive"])));
            ui.label(msg!(
                "不应加载时触发  {}",
                ratio(&z["falsePositives"], &z["negative"])
            ));
        });
        muted(
            ui,
            msg!(
                "待判断 {} · 不可用 {} · 用户点名 {} · 自然选择 {} · 预设 {} · 事后补标 {}",
                value(&z["unknown"]),
                value(&z["unavailable"]),
                value(&z["named"]),
                value(&z["natural"]),
                value(&z["prior"]),
                value(&z["after"])
            ),
        );
        ui.collapsing(tr("按触发方式与预期来源查看分母"), |ui| {
            for (label, key) in [
                (tr("点名"), "named"),
                (tr("自然"), "natural"),
                (tr("预设"), "prior"),
                (tr("补标"), "after"),
            ] {
                let grp = &z["byGroup"][key];
                ui.label(msg!(
                    "{label}    命中 {}    误触 {}",
                    label,
                    ratio(&grp["hits"], &grp["positive"]),
                    ratio(&grp["falsePositives"], &grp["negative"])
                ));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, filter) in [
                (tr("正式验收明细"), 2),
                (tr("返工明细"), 6),
                (tr("职责明细"), 7),
                (tr("首验明细"), 8),
                (tr("终验明细"), 9),
                (tr("耗时与用量"), 0),
            ] {
                if link(ui, label) {
                    self.tab = 4;
                    self.filter = filter;
                    self.page = 0;
                    self.search.clear();
                }
            }
        });
    }

    pub(super) fn queue(&mut self, ui: &mut Ui, ds: &Dataset, cmd: &mut Option<Command>) {
        ui.horizontal_wrapped(|ui| {
            for (i, label) in [
                tr("全部"),
                tr("待复核"),
                tr("正式验收"),
                tr("归属待确认"),
                tr("快捷印象"),
                tr("终验未通过"),
                tr("有返工"),
                tr("已核对职责"),
                tr("首验已知"),
                tr("终验已知"),
            ]
            .iter()
            .enumerate()
            {
                if small_btn(ui, label, self.filter == i) {
                    self.filter = i;
                    self.page = 0;
                }
            }
        });
        let hint = tr("搜索项目、Agent、任务标签或线程编号");
        if ui
            .add(
                TextEdit::singleline(&mut self.search)
                    .hint_text(hint)
                    .desired_width(hint_width(ui, hint, 340.)),
            )
            .on_hover_text(hint)
            .changed()
        {
            self.page = 0;
        }
        let q = self.search.trim().to_lowercase();
        let matches = ds
            .tasks
            .items
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                let eligible = match self.filter {
                    1 => !t.formal() && t.review["canUndo"] != true,
                    2 => t.formal(),
                    3 => t.uncertain,
                    4 => {
                        text(&t.review["evidence"]).is_empty()
                            && ["first", "final"]
                                .iter()
                                .any(|k| !text(&t.review[*k]).is_empty())
                    }
                    5 => t.formal() && t.review["final"] == "fail",
                    6 => !t.uncertain && t.review["corrections"].as_i64().unwrap_or(0) > 0,
                    7 => t.review["expectations"]
                        .as_object()
                        .is_some_and(|m| !m.is_empty()),
                    8 => t.formal() && !text(&t.review["first"]).is_empty(),
                    9 => t.formal() && !text(&t.review["final"]).is_empty(),
                    _ => true,
                };
                eligible
                    && (q.is_empty()
                        || list(&t.review["tags"])
                            .iter()
                            .any(|v| text(v).to_lowercase().contains(&q))
                        || t.parts.iter().any(|p| {
                            let r = &ds.sessions[p.session];
                            name(r).to_lowercase().contains(&q) || text(&r["id"]).contains(&q)
                        }))
            })
            .collect::<Vec<_>>();
        self.page = self.page.min(matches.len().saturating_sub(1) / 12);
        ui.horizontal(|ui| {
            muted(
                ui,
                msg!("共 {} 项  ·  第 {} 页", matches.len(), self.page + 1),
            );
            if self.page > 0 && link(ui, tr("上一页")) {
                self.page -= 1;
            }
            if (self.page + 1) * 12 < matches.len() && link(ui, tr("下一页")) {
                self.page += 1;
            }
        });
        for &(i, t) in matches.iter().skip(self.page * 12).take(12) {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let status = if t.uncertain {
                        tr("归属待确认")
                    } else if t.formal() {
                        match text(&t.review["final"]) {
                            "pass" => tr("通过"),
                            "fail" => tr("未通过"),
                            _ => tr("已首验"),
                        }
                    } else if t.review["canUndo"] == true {
                        tr("已标记")
                    } else {
                        tr("待复核")
                    };
                    if link(ui, &name(&ds.sessions[t.parts[0].session])) {
                        *cmd = Some(Command::Move(i));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.colored_label(
                            if t.formal() {
                                pal().accent
                            } else {
                                pal().muted
                            },
                            status,
                        );
                        muted(ui, msg!("{} 个线程   {}", t.parts.len(), stamp(t)));
                    });
                });
                ui.separator();
            });
        }
    }
}
