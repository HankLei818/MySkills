use super::*;
use format::{Issue, Outcome, Review, Row, Status};

static EXAMPLE: std::sync::LazyLock<Review> =
    std::sync::LazyLock::new(|| format::inspect(format::sample().as_bytes()));

pub(super) fn example() -> Document {
    Document::new(EXAMPLE.clone(), true)
}

pub(super) fn preview(ui: &mut Ui) -> Option<Document> {
    let mut opened = None;
    ui.add_space(9.);
    rule(ui);
    ui.label(heading(ui, tr("示例 · 哪一笔订单该付运费？"), 17.));
    caption(ui, tr("选一道题，核对原版和草稿各自的结果。"));
    egui::Frame::new()
        .fill(pal().soft)
        .inner_margin(16)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (i, row) in EXAMPLE.rows.iter().enumerate() {
                let label = match row.number {
                    1 => tr("订单刚好满 50 美元"),
                    2 => tr("订单金额为 49.99 美元"),
                    3 => tr("55 美元的订单用掉 10 美元优惠券"),
                    _ => continue,
                };
                if i > 0 {
                    rule(ui);
                }
                let tone = match row.status {
                    Status::Improved => pal().accent,
                    Status::Regression => pal().bad,
                    _ => pal().warn,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(heading(ui, format!("#{}", row.number), 14.).color(pal().muted));
                    if link(ui, label) {
                        let mut doc = example();
                        doc.focus(Some(row.number));
                        doc.show_body = true;
                        opened = Some(doc);
                    }
                    ui.colored_label(tone, tr(row.status.label()));
                });
                caption(
                    ui,
                    format!(
                        "{} {}   →   {} {}",
                        tr("旧版"),
                        tr(row.baseline.label()),
                        tr("候选草稿"),
                        tr(row.candidate.label())
                    ),
                );
            }
        });
    opened
}

const PAIRS: usize = 10;
const ISSUES: usize = 5;

fn arms(review: &Review) -> [&'static str; 2] {
    match review.comparison {
        "version" => [tr("旧版"), tr("候选草稿")],
        "prompt" => [tr("原 Prompt"), tr("改写稿")],
        "switch" => [tr("关闭技能"), tr("启用技能")],
        _ => [tr("基准组"), tr("候选组")],
    }
}

fn status(ui: &mut Ui, review: &Review) {
    let counts = review.counts;
    let (label, tone) = match review.exit_code() {
        0 => (tr("未发现退步"), pal().accent),
        1 => (tr("退步"), pal().bad),
        2 => (tr("记录不全"), pal().warn),
        _ => (tr("格式错误"), pal().bad),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(ui, label, 18.).color(tone));
        caption(ui, msg!("命令行退出码 {}", review.exit_code()));
        if counts.cases > 0 {
            caption(
                ui,
                msg!(
                    "{} 题 · {} 个客户端 · 每题 {} 次",
                    counts.cases,
                    review.clients,
                    review.repeats
                ),
            );
        }
    });
    totals(ui, counts);
}

pub(super) fn totals(ui: &mut Ui, counts: format::Counts) {
    if counts.pairs == 0 {
        return;
    }
    ui.label(msg!(
        "改善 {}　退步 {}　持平 {}　缺测 {}　排除 {}",
        counts.improved,
        counts.regressions,
        counts.same,
        counts.incomplete,
        counts.invalid
    ));
    if counts.both_failed > 0 {
        ui.colored_label(
            pal().warn,
            msg!("持平中有 {} 组两边都未通过。", counts.both_failed),
        );
    }
    if counts.missing > 0 {
        caption(ui, msg!("缺少 {} 条单侧结果。", counts.missing));
    }
}

fn issue(ui: &mut Ui, item: &Issue, labels: [&str; 2]) {
    let mut parts = Vec::new();
    if let Some(n) = item.number {
        parts.push(format!("#{n}"));
    }
    if let Some(c) = item.client {
        parts.push(format!("{} {c}", tr("客户端")));
    }
    if let Some(n) = item.repeat {
        parts.push(format!("×{n}"));
    }
    if let Some(side) = item.side {
        parts.push(labels[usize::from(side == "candidate")].into());
    }
    parts.push(tr(item.problem.label()).into());
    ui.colored_label(pal().warn, parts.join(" · "));
}

fn row(ui: &mut Ui, r: &Row, labels: [&str; 2]) {
    let tone = match r.status {
        Status::Improved => pal().accent,
        Status::Same if r.baseline == Outcome::Pass && r.candidate == Outcome::Pass => pal().muted,
        Status::Same | Status::Incomplete => pal().warn,
        Status::Regression | Status::Invalid => pal().bad,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(
            ui,
            msg!(
                "{} · {} · 第 {} 次",
                format!("#{}", r.number),
                format!("{} {}", tr("客户端"), r.client),
                r.repeat
            ),
            14.,
        ));
        ui.colored_label(tone, tr(r.status.label()));
        caption(
            ui,
            format!(
                "{} {}  →  {} {}",
                labels[0],
                tr(r.baseline.label()),
                labels[1],
                tr(r.candidate.label())
            ),
        );
    });
}

pub(super) fn body(ui: &mut Ui, body: &format::Body, selectable: bool) {
    let mut field = |label: &str, value: &str| {
        caption(ui, label);
        ui.add(egui::Label::new(value).wrap().selectable(selectable));
    };
    field(tr("任务"), &body.task);
    if let Some(candidate) = &body.candidate_task {
        field(tr("改写稿"), candidate);
    }
    field(tr("验收规则"), &body.rule);
}

impl Document {
    pub(super) fn focus(&mut self, number: Option<u16>) {
        self.focus = number;
        self.show_body = false;
        self.page = 0;
        self.issues_page = 0;
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        rule(ui);
        status(ui, &self.review);
        let labels = arms(&self.review);
        let mut select = self.focus;
        if !self.review.cases.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut select, None, tr("全部"));
                for case in &self.review.cases {
                    ui.selectable_value(
                        &mut select,
                        Some(case.number),
                        format!("#{}", case.number),
                    );
                }
            });
        }
        if select != self.focus {
            self.focus(select);
        }
        if let Some(n) = self.focus
            && let Some(case) = self.review.cases.iter().find(|c| c.number == n)
        {
            if let Some(contents) = &case.body {
                if link(
                    ui,
                    if self.show_body {
                        tr("收起")
                    } else {
                        tr("查看题面和验收规则")
                    },
                ) {
                    self.show_body = !self.show_body;
                }
                if self.show_body {
                    body(ui, contents, true);
                }
            } else {
                caption(ui, tr("此题未附正文。"));
            }
        }
        let relevant =
            |number: Option<u16>| self.focus.is_none() || number.is_none() || self.focus == number;
        let issues = self.review.issues.iter().filter(|i| relevant(i.number));
        let n = issues.clone().count();
        if n > 0 {
            ui.label(heading(ui, msg!("待核对 {} 项", n), 16.));
            pages(ui, &mut self.issues_page, n, ISSUES);
            for item in issues.skip(self.issues_page * ISSUES).take(ISSUES) {
                issue(ui, item, labels);
            }
        }
        let rows = self
            .review
            .rows
            .iter()
            .filter(|row| relevant(Some(row.number)));
        let count = rows.clone().count();
        if count == 0 {
            return;
        }
        rule(ui);
        pages(ui, &mut self.page, count, PAIRS);
        for r in rows.skip(self.page * PAIRS).take(PAIRS) {
            row(ui, r, labels);
        }
    }
}
