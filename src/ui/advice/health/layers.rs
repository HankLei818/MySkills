use super::*;
use myskills::i18n::{msg, tr};

#[derive(Default)]
pub(super) struct Detail {
    group_page: usize,
    sample_page: usize,
    group: Option<usize>,
}
fn label(v: &V) -> String {
    let kind = v["type"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(tr("未标注"));
    let agent = v["agent"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(tr("未知 Agent"));
    let outcome = match text(&v["outcome"]) {
        "pass" => tr("终验通过"),
        "fail" => tr("终验未通过"),
        _ => tr("终验未判定"),
    };
    format!("{kind}  ·  {agent}  ·  {outcome}")
}
fn versions(ui: &mut Ui, v: &V) {
    let items = list(&v["versions"]);
    if items.is_empty() {
        muted(ui, tr("没有可核验的技能版本"));
        return;
    }
    let summary = items
        .iter()
        .map(|item| {
            let version = text(&item["version"]);
            let version = if version.is_empty() {
                tr("未知版本").to_owned()
            } else {
                version.chars().take(8).collect()
            };
            format!(
                "{} / {} · {version}",
                text(&item["agent"]),
                text(&item["slug"])
            )
        })
        .collect::<Vec<_>>()
        .join("　");
    ui.add(Label::new(RichText::new(&summary).color(pal().muted).size(13.)).truncate())
        .on_hover_text(summary);
}

pub(super) fn sample(ui: &mut Ui, item: &V, full: bool) -> Option<Command> {
    let mut cmd = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(truncate(&label(item), 42))
            .on_hover_text(label(item));
        if item["time"].as_f64().is_some_and(|t| t > 0.) {
            muted(ui, shown(&item["time"]));
        } else {
            muted(ui, tr("时间未记录"));
        }
        if link(ui, tr("打开验收")) {
            cmd = Some(Command::Review(text(&item["task"]).into()));
        }
    });
    if full {
        let evidence = match text(&item["evidence"]) {
            "reviewed" => tr("有验收依据"),
            "loaded" => tr("有加载回执"),
            "read" => tr("有入口读取回执"),
            "signal" => tr("只有失败信号"),
            _ => tr("没有明确回执"),
        };
        muted(
            ui,
            msg!(
                "第 {} 轮起 · {evidence} · {}",
                item["turn"],
                evidence,
                text(&item["reason"])
            ),
        );
        versions(ui, item);
    }
    cmd
}

impl Detail {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        r: &V,
        limit: &mut usize,
        focus: &mut Option<usize>,
    ) -> Option<Command> {
        let mut cmd = None;
        let layers = list(&r["strata"]);
        ui.add_space(8.);
        let outcomes = &r["outcomes"];
        ui.strong(msg!(
            "纳入汇总 {} 项　终验通过 {}　未通过 {}　未判定 {}",
            r["eligible"],
            outcomes["pass"],
            outcomes["fail"],
            outcomes["unknown"]
        ));
        muted(
            ui,
            msg!(
                "未入样 {} 项，其中过期 {}、停用 {}、归属待核 {}、缺少来源 {}、超出本次样本范围 {}。",
                r["omitted"],
                r["retained"],
                r["disabled"],
                r["uncertain"],
                r["missing"],
                r["unselected"]
            ),
        );
        if layers.is_empty() {
            return None;
        }
        paragraph(
            ui,
            tr(
                "每个任务计一次。按首个任务标签、Agent、事件记录的版本和终验结果分层。每层先取最近一项，按未通过、通过、未判定轮流补样。建议依据全量汇总。",
            ),
            14.,
            21.,
        );
        ui.horizontal_wrapped(|ui| {
            muted(ui, tr("样本上限"));
            for n in [12, 24, 60] {
                if small_btn(ui, &msg!("{n} 项", n), *limit == n && focus.is_none()) {
                    *limit = n;
                    *focus = None;
                    *self = Self::default();
                    cmd = Some(Command::Refresh);
                }
            }
            if focus.is_some() && link(ui, tr("撤销补样")) {
                *focus = None;
                self.group = None;
                self.sample_page = 0;
                cmd = Some(Command::Refresh);
            }
        });
        ui.add_space(6.);
        ui.strong(msg!("共 {} 层", layers.len()));
        let range = page(ui, &mut self.group_page, layers.len());
        ScrollArea::vertical()
            .id_salt(("health-layers", self.group_page))
            .max_height(190.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for layer in &layers[range] {
                    let id = layer["id"].as_u64().unwrap_or(0) as usize;
                    ui.push_id(id, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(truncate(&label(layer), 34))
                                .on_hover_text(label(layer));
                            muted(ui, msg!("入样 {} / {}", layer["sampled"], layer["total"]));
                            if layer["sampled"] != 0 && link(ui, tr("看样例")) {
                                self.group = Some(id);
                                self.sample_page = 0;
                            }
                            if layer["omitted"] != 0 && link(ui, tr("补齐此层")) {
                                *focus = Some(id);
                                self.group = Some(id);
                                self.sample_page = 0;
                                cmd = Some(Command::Refresh);
                            }
                        });
                        versions(ui, layer);
                        ui.separator();
                    });
                }
            });
        ui.add_space(6.);
        let samples = list(&r["samples"]);
        ui.horizontal_wrapped(|ui| {
            ui.strong(if self.group.is_some() {
                tr("本层样例")
            } else {
                tr("入样任务")
            });
            if self.group.is_some() && link(ui, tr("全部样例")) {
                self.group = None;
                self.sample_page = 0;
            }
        });
        let members = self
            .group
            .and_then(|i| layers.get(i))
            .map(|g| list(&g["members"]));
        let range = page(
            ui,
            &mut self.sample_page,
            members.map_or(samples.len(), <[V]>::len),
        );
        ScrollArea::vertical()
            .id_salt(("health-samples", self.sample_page, self.group))
            .max_height(230.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for i in range {
                    let index = members.map_or(i, |m| m[i].as_u64().unwrap_or_default() as usize);
                    if let Some(item) = samples.get(index) {
                        if let Some(c) = sample(ui, item, true) {
                            cmd = Some(c);
                        }
                        ui.separator();
                    }
                }
            });
        cmd
    }
}
