use super::*;
use myskills::i18n::{msg, tr};
use std::collections::BTreeSet;

// Keep the hint legible in longer locales. The surrounding row can wrap
// adjacent actions without changing what a single-line input accepts.
pub(super) fn hint_width(ui: &Ui, hint: &str, minimum: f32) -> f32 {
    let text = ui.painter().layout_no_wrap(
        hint.into(),
        TextStyle::Body.resolve(ui.style()),
        pal().muted,
    );
    (text.size().x + 8.)
        .max(minimum)
        .min((ui.max_rect().width() - 16.).max(1.))
}

pub(super) fn value(v: &V) -> String {
    v.as_u64()
        .map(|n| n.to_string())
        .unwrap_or_else(|| tr("未记录").into())
}
pub(super) fn duration(v: &V) -> String {
    v.as_u64()
        .map(|ms| {
            if ms >= 60000 {
                msg!("{} 分 {} 秒", ms / 60000, ms / 1000 % 60)
            } else {
                msg!("{:.1} 秒", format_args!("{:.1}", ms as f64 / 1000.))
            }
        })
        .unwrap_or_else(|| tr("未记录").into())
}
fn options(ui: &mut Ui, label: &str, v: &mut V, items: &[(&str, &str)]) {
    ui.horizontal_wrapped(|ui| {
        ui.add_sized(
            [88., 26.],
            Label::new(RichText::new(label).color(pal().muted)),
        );
        for (key, name) in items {
            let active = *v == *key || (v.is_null() && matches!(*key, "unknown" | "after" | ""));
            if small_btn(ui, name, active) {
                *v = json!(key);
            }
        }
    });
}

pub(super) fn ratio(hit: &V, n: &V) -> String {
    match (hit.as_u64(), n.as_u64()) {
        (Some(a), Some(b)) if b > 0 => {
            format!("{:.1}%   ·   {a} / {b}", 100. * a as f64 / b as f64)
        }
        _ => tr("暂无可判定结果").into(),
    }
}
pub(super) fn tile(ui: &mut Ui, label: &str, body: &str, accent: bool) {
    Frame::new()
        .fill(if accent { pal().tint } else { pal().soft })
        .inner_margin(14)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            muted(ui, label);
            ui.add(
                Label::new(
                    RichText::new(body)
                        .size(17.)
                        .color(if accent { pal().accent } else { pal().text })
                        .strong(),
                )
                .truncate(),
            )
            .on_hover_text(body);
        });
}
fn event_label(e: &V) -> &'static str {
    if e["failed"] == true {
        return tr("失败信号");
    }
    match text(&e["kind"]) {
        "loaded" => tr("明确加载"),
        "read" => tr("读取入口"),
        "inferred" => tr("推断读取"),
        _ => tr("请求"),
    }
}

impl Review {
    pub(super) fn verdict(&mut self, ui: &mut Ui, t: &Delivery) {
        ui.columns(3, |cols| {
            let s = &self.summary;
            tile(
                &mut cols[0],
                tr("技能事件"),
                &msg!(
                    "{} 条  ·  {} 次失败信号",
                    value(&s["events"]),
                    value(&s["failed"])
                ),
                true,
            );
            tile(
                &mut cols[1],
                tr("任务耗时"),
                &duration(&s["elapsedMs"]),
                false,
            );
            tile(
                &mut cols[2],
                tr("完整线程用量"),
                &s["tokens"]
                    .as_u64()
                    .map_or_else(|| tr("未记录").into(), |n| format!("{n} Token")),
                false,
            );
        });
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            sub(ui, tr("交付结果"));
            for (first, last, name) in [
                ("pass", "pass", tr("一次通过")),
                ("fail", "pass", tr("改后通过")),
                ("fail", "fail", tr("未通过")),
                ("", "", tr("暂不判断")),
            ] {
                let on = text(&self.draft["first"]) == first && text(&self.draft["final"]) == last;
                if small_btn(ui, name, on) {
                    self.draft["first"] = json!(first);
                    self.draft["final"] = json!(last);
                }
            }
        });
        let reason = tr("可选，如工具无权限、漏掉回读");
        ui.horizontal_wrapped(|ui| {
            muted(ui, tr("原因"));
            ui.add(
                TextEdit::singleline(&mut self.reason)
                    .desired_width(hint_width(ui, reason, 275.))
                    .char_limit(160)
                    .hint_text(reason),
            )
            .on_hover_text(reason);
            muted(ui, tr("人工纠正"));
            let mut known = self.draft["corrections"].is_number();
            if ui.checkbox(&mut known, tr("已知")).changed() {
                self.draft["corrections"] = if known { json!(0) } else { V::Null };
            }
            if known {
                let mut n = self.draft["corrections"].as_u64().unwrap_or(0);
                if ui
                    .add(DragValue::new(&mut n).range(0..=999).suffix(tr(" 次")))
                    .changed()
                {
                    self.draft["corrections"] = json!(n);
                }
            }
            let mut additions = self.draft["additions"].is_number();
            if ui.checkbox(&mut additions, tr("需求追加")).changed() {
                self.draft["additions"] = if additions { json!(1) } else { V::Null };
            }
            if additions {
                let mut n = self.draft["additions"].as_u64().unwrap_or(0);
                if ui
                    .add(DragValue::new(&mut n).range(0..=999).suffix(tr(" 次")))
                    .changed()
                {
                    self.draft["additions"] = json!(n);
                }
            }
            if link(ui, tr("分开判定")) {
                self.separate = !self.separate;
            }
        });
        if self.separate {
            for (k, n) in [("first", tr("首验")), ("final", tr("终验"))] {
                let mut choice = self.draft[k].clone();
                options(
                    ui,
                    n,
                    &mut choice,
                    &[
                        ("pass", tr("通过")),
                        ("fail", tr("未通过")),
                        ("", tr("未知")),
                    ],
                );
                if !choice.is_null() {
                    self.draft[k] = choice;
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            sub(ui, tr("验收依据"));
            muted(ui, tr("留空仅保存印象。请填脱敏的检查结果或已有测试编号。"));
            if link(ui, tr("关联本机产物"))
                && let Some(path) = rfd::FileDialog::new().pick_file()
            {
                let check = || -> Result<String> {
                    use sha2::{Digest, Sha256};
                    let m = path.symlink_metadata()?;
                    anyhow::ensure!(
                        m.is_file() && m.len() <= 16 * 1024 * 1024,
                        "{}",
                        tr("请选择 16 MiB 内的普通文件")
                    );
                    let mut hash = Sha256::new();
                    std::io::copy(&mut std::fs::File::open(path)?, &mut hash)?;
                    Ok(format!("SHA256 {:x}", hash.finalize()))
                };
                match check() {
                    Ok(reference) => {
                        self.evidence.push_str(&format!(" {reference}"));
                        self.message = tr("只关联内容摘要，不保存路径或文件").into();
                        self.error = false;
                    }
                    Err(_) => {
                        self.message = tr("无法读取，请选 16 MiB 内的普通文件").into();
                        self.error = true;
                    }
                }
            }
        });
        ui.add(
            TextEdit::multiline(&mut self.evidence)
                .desired_rows(2)
                .char_limit(800)
                .desired_width(f32::INFINITY)
                .hint_text(tr("例如，回读结果与目标清单一致，12 项检查全部通过")),
        );
        let tags = tr("可选，用逗号分隔，如文档更新，回读");
        ui.horizontal_wrapped(|ui| {
            muted(ui, tr("任务标签"));
            ui.add(
                TextEdit::singleline(&mut self.tags)
                    .desired_width(hint_width(ui, tags, 340.))
                    .hint_text(tags),
            )
            .on_hover_text(tags);
            if link(ui, tr("核对技能职责  →")) {
                self.tab = 1;
            }
        });
        if t.uncertain {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(pal().warn, tr("缺少父记录或归属存在歧义。"));
                if link(ui, tr("核对线程")) {
                    self.tab = 2;
                }
            });
        }
    }

    pub(super) fn responsibility(
        &mut self,
        ui: &mut Ui,
        ds: &Dataset,
        t: &Delivery,
        cmd: &mut Option<Command>,
    ) {
        let mut names = BTreeSet::new();
        let mut events = vec![];
        for p in &t.parts {
            let row = &ds.sessions[p.session];
            for (j, e) in list(&row["events"]).iter().enumerate() {
                if p.contains(e["turn"].as_i64().unwrap_or(1)) {
                    names.insert(text(&e["skill"]).to_owned());
                    events.push((p.session, j, e));
                }
            }
            names.extend(
                row["stats"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(_, v)| v["manual"] == true)
                    .map(|(s, _)| s.clone()),
            );
        }
        names.extend(
            self.draft["expectations"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, _)| k.clone()),
        );
        if !names.contains(&self.pick) {
            self.pick = names.first().cloned().unwrap_or_default();
        }
        ui.horizontal_wrapped(|ui| {
            let title = if self.pick.is_empty() {
                tr("选择技能").into()
            } else {
                truncate(&self.pick, 25)
            };
            bounded_combo(ui, "responsible", &title, 215., |ui| {
                for s in &names {
                    ui.selectable_value(&mut self.pick, s.clone(), s);
                }
            });
            let missing = tr("未触发的技能名");
            ui.add(
                TextEdit::singleline(&mut self.add)
                    .desired_width(hint_width(ui, missing, 180.))
                    .hint_text(missing),
            )
            .on_hover_text(missing);
            if link(ui, tr("补录预期")) && !self.add.trim().is_empty() {
                let slug = self.add.trim().to_owned();
                if slug.chars().count() <= 128
                    && slug
                        .chars()
                        .all(|c| c.is_alphanumeric() || "_-.:".contains(c))
                {
                    self.draft["expectations"][&slug]["expected"] = json!("yes");
                    self.draft["expectations"][&slug]["origin"] = json!("after");
                    self.pick = slug;
                    self.add.clear();
                } else {
                    self.error = true;
                    self.message = tr("请核对技能名称").into();
                }
            }
        });
        if self.pick.is_empty() {
            muted(ui, tr("暂无技能事件。可手工补充预期，保留实际观测为空。"));
            return;
        }
        let slug = &self.pick;
        let hits: Vec<_> = events
            .iter()
            .filter(|(_, _, e)| e["skill"] == *slug)
            .collect();
        let loaded = hits
            .iter()
            .any(|(_, _, e)| e["kind"] == "loaded" && e["failed"] != true);
        let mut x = self.draft["expectations"][slug].clone();
        let original = x.clone();
        ui.add_space(2.);
        let yn = [("yes", tr("是")), ("no", tr("否")), ("unknown", tr("未知"))];
        options(ui, tr("应该加载"), &mut x["expected"], &yn);
        options(ui, tr("当时可见"), &mut x["visibility"], &yn);
        if loaded {
            ui.colored_label(pal().accent, tr("日志已记录明确加载"));
        } else {
            options(ui, tr("确认已加载"), &mut x["loaded"], &yn);
        }
        options(
            ui,
            tr("触发方式"),
            &mut x["trigger"],
            &[
                ("named", tr("用户点名")),
                ("natural", tr("自然选择")),
                ("unknown", tr("未知")),
            ],
        );
        options(
            ui,
            tr("预期来源"),
            &mut x["origin"],
            &[("prior", tr("事前已定")), ("after", tr("事后补标"))],
        );
        if x != original
            && !(original.is_null() && x.as_object().is_some_and(|v| v.values().all(V::is_null)))
        {
            if let Some(o) = x.as_object_mut() {
                o.retain(|_, v| !v.is_null());
            }
            if x["origin"].is_null() {
                x["origin"] = json!("after");
            }
            self.draft["expectations"][slug] = x;
        }
        if self.draft["expectations"][slug].is_object()
            && link(ui, tr("移除这项职责标记"))
            && let Some(obj) = self.draft["expectations"].as_object_mut()
        {
            obj.remove(slug);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            sub(ui, &msg!("实际证据   ·   {} 条", hits.len()));
            muted(ui, tr("仅人工标记不会增加观测次数。"));
            let available = ds.skills.iter().any(|s| s["slug"] == *slug);
            if available && link(ui, tr("改进这个技能")) {
                *cmd = Some(Command::Improve(slug.clone()));
            }
            if available && link(ui, tr("生成脱敏用例")) {
                let (i, n) = hits
                    .first()
                    .map(|(i, _, e)| (*i, e["turn"].as_i64().unwrap_or(1)))
                    .unwrap_or((t.parts[0].session, t.parts[0].start));
                *cmd = Some(Command::Case(i, slug.clone(), n));
            }
        });
        let mut follow_ups = std::collections::HashMap::new();
        for &&(i, j, e) in hits.iter().take(100) {
            ui.push_id((i, j), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let row = &ds.sessions[i];
                    ui.colored_label(
                        if e["failed"] == true {
                            pal().bad
                        } else {
                            pal().accent
                        },
                        event_label(e),
                    );
                    muted(
                        ui,
                        msg!(
                            "{} · 第 {} 轮 · 行 {} · {}",
                            text(&row["agent"]),
                            e["turn"],
                            value(&e["line"]),
                            myskills::evidence::model(row, e)
                        ),
                    );
                    let trigger = match text(&e["trigger"]) {
                        "named" => tr("用户点名"),
                        "natural" => tr("自然选择"),
                        _ => tr("触发未知"),
                    };
                    let version = text(&e["version"]);
                    let observed = if version.is_empty() {
                        tr("版本未知").to_owned()
                    } else {
                        let source = match text(&e["versionSource"]) {
                            "receipt" => tr("回执"),
                            "injection" => tr("注入"),
                            _ => tr("来源未知"),
                        };
                        format!("{source} · {}", truncate(version, 13))
                    };
                    ui.label(
                        RichText::new(format!("{trigger} · {observed}"))
                            .size(12.)
                            .color(pal().muted),
                    )
                    .on_hover_text(if version.is_empty() {
                        tr("没有历史版本证据，不使用当前安装指纹")
                    } else {
                        version
                    });
                    if e["failed"] == true {
                        let retries = follow_ups
                            .entry(i)
                            .or_insert_with(|| myskills::replay_ui::FollowUps::new(row));
                        for (target, caption) in retries.links(j) {
                            if hits
                                .iter()
                                .any(|(session, index, _)| (*session, *index) == (i, target))
                                && link(ui, &caption)
                            {
                                *cmd = Some(Command::Event(i, Some(target)));
                            }
                        }
                    }
                    if link(ui, tr("查看证据")) {
                        *cmd = Some(Command::Event(i, Some(j)));
                    }
                });
            });
        }
        if hits.len() > 100 {
            muted(ui, tr("已列出前 100 条，打开相应线程可逐条复盘。"));
        }
    }
}
