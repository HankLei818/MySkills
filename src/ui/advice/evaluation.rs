//! The held-out set is separate even from the recommendation editor. It lives
//! in this view only and never becomes a review, prompt or model input.
use super::*;
use dialogs::Check;
use myskills::evaluation::{compare, from_file, validate};
use myskills::i18n::{msg, tr};

#[derive(Default)]
pub(super) struct Evaluation {
    pub(super) open: bool,
    query: String,
    agent: String,
    labels: String,
    kind: usize,
    cases: Vec<V>,
    report: Check<V>,
    basis: Weak<Dataset>,
    error: String,
    example: bool,
}

impl App {
    pub(in crate::ui) fn open_evaluation(&mut self) {
        self.advice.evaluation.open = true;
    }
    pub(in crate::ui) fn evaluating(&self) -> bool {
        self.nav.tab == 1 && (self.advice.evaluation.open || self.picks_disabled())
    }
    pub(in crate::ui) fn evaluation_link(&mut self, ui: &mut Ui) {
        if self.advice.evaluation.open {
            if outline(ui, tr("返回推荐")) {
                self.advice.evaluation = Evaluation::default();
            }
        } else if !self.picks_disabled() && outline(ui, tr("对照评测")) {
            self.open_evaluation();
        }
    }
    pub(super) fn evaluation_body(&mut self, ui: &mut Ui) {
        let state = &mut self.advice.evaluation;
        if !state.basis.ptr_eq(&Arc::downgrade(&self.data)) {
            state.report = Check::Idle;
            state.basis = Arc::downgrade(&self.data);
        }
        ui.horizontal_wrapped(|ui| {
            sub(ui, tr("关键词与个性化推荐"));
            muted(ui, msg!("{} 项留出任务", state.cases.len()));
            if state.example {
                ui.colored_label(pal().warn, tr("含示例"));
            }
        });
        paragraph(
            ui,
            tr(
                "用未参与改写或推荐的脱敏任务做对照。仅在本机计算，不发给助手。返回推荐后清空本页输入。",
            ),
            14.,
            22.,
        );
        ui.add_space(6.);
        if let Some(report) = state.report.poll(ui.ctx()) {
            match report {
                Ok(data) => summary(ui, data, &state.cases),
                Err(e) => {
                    ui.colored_label(pal().warn, e.to_string());
                }
            }
            ui.horizontal_wrapped(|ui| {
                if outline(ui, tr("调整任务")) {
                    state.report = Check::Idle;
                }
                if link(ui, tr("清空本组")) {
                    state.clear();
                }
            });
            return;
        }
        if matches!(state.report, Check::Checking(_)) {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, tr("正在逐项核对两种排序…"));
            });
            return;
        }
        state.editor(ui, &self.agents);
        if !state.error.is_empty() {
            ui.colored_label(pal().warn, tr(&state.error));
        }
        if !state.cases.is_empty() {
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                if primary(ui, tr("开始对照")) {
                    let ds = self.data.clone();
                    let cases = state.cases.clone();
                    state.report.start(move || compare(&ds, &cases));
                }
                if link(ui, tr("清空本组")) {
                    state.clear();
                }
            });
            let mut remove = None;
            for (i, item) in state.cases.iter().enumerate().take(12) {
                ui.push_id(i, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if link(ui, tr("移除")) {
                            remove = Some(i);
                        }
                        muted(ui, format!("{} · {}", i + 1, text(&item["agent"])));
                        ui.label(truncate(text(&item["query"]), 32))
                            .on_hover_text(text(&item["query"]));
                        let label = match item["expected"].as_array() {
                            None => tr("待判定").into(),
                            Some(xs) if xs.is_empty() => tr("无需技能").into(),
                            Some(list) => list.iter().map(text).collect::<Vec<_>>().join("、"),
                        };
                        muted(ui, truncate(&label, 24));
                    })
                });
            }
            if let Some(i) = remove {
                state.cases.remove(i);
                if state.cases.is_empty() {
                    state.example = false;
                }
            }
            if state.cases.len() > 12 {
                muted(ui, tr("这里只预览前 12 项，评测将包含全部导入任务。"));
            }
        }
    }
}

impl Evaluation {
    fn clear(&mut self) {
        *self = Self {
            open: true,
            ..Default::default()
        };
    }
    fn add(&mut self, mut items: Vec<V>) {
        let len = self.cases.len();
        self.cases.append(&mut items);
        if let Err(e) = validate(&self.cases) {
            self.cases.truncate(len);
            self.error = e.to_string();
            return;
        }
        self.error.clear();
        self.query.clear();
        self.labels.clear();
    }
    fn editor(&mut self, ui: &mut Ui, agents: &[String]) {
        panel().show(ui,|ui|{
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui|{
                selector(ui,"heldout-agent",&mut self.agent,tr("选择目标端"),agents.iter().cloned());
                for (i,name) in [tr("有合适技能"),tr("无需技能"),tr("待判定")].iter().enumerate(){
                    ui.radio_value(&mut self.kind,i,*name);
                }
            });
            ui.add_space(6.);
            ui.add(TextEdit::singleline(&mut self.query)
                .margin(Margin::symmetric(11,9))
                .hint_text(tr("脱敏任务，例如，核对表格里两列金额是否一致"))
                .char_limit(2000)
                .desired_width(f32::INFINITY));
            if self.kind==0{
                ui.add(TextEdit::singleline(&mut self.labels)
                    .margin(Margin::symmetric(11,9))
                    .hint_text(tr("预期的技能名，可用逗号分隔多个备选"))
                    .char_limit(1024)
                    .desired_width(f32::INFINITY));
            }
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui|{
                if outline(ui,tr("加入本组")){
                    let expected=match self.kind{
                        0=>json!(self.labels.split([',','，','、']).map(str::trim).collect::<Vec<_>>()),
                        1=>json!([]),
                        _=>V::Null,
                    };
                    if self.agent.is_empty()
                        || self.query.trim().is_empty()
                        || self.kind==0 && self.labels.trim().is_empty()
                    {
                        self.error=tr("请选择目标端、填写脱敏任务和对应的预期。").into();
                    }else{
                        self.add(vec![json!({"agent":self.agent,"query":self.query.trim(),"expected":expected})]);
                    }
                }
                if link(ui,tr("导入 JSON")) && let Some(path)=rfd::FileDialog::new()
                    .set_title(tr("选择脱敏评测任务"))
                    .add_filter("JSON",&["json"])
                    .pick_file()
                {
                    match from_file(&path){Ok(rows)=>self.add(rows),Err(e)=>self.error=e.to_string()}
                }
                if self.cases.is_empty() && link(ui,tr("试用两道示例")){
                    self.add(vec![
                        json!({"agent":"Codex","query":"从 PDF 提取第二页的表格","expected":["pdf"]}),
                        json!({"agent":"Codex","query":"请把谢谢翻译成英文","expected":[]})]);
                    self.example=true;
                }
            });
        });
    }
}

fn share(a: &V, b: &V) -> String {
    match (a.as_u64(), b.as_u64()) {
        (Some(n), Some(d)) if d > 0 => format!("{n} / {d}"),
        _ => tr("未判定").into(),
    }
}

fn summary(ui: &mut Ui, r: &V, cases: &[V]) {
    let a = &r["baseline"];
    let b = &r["candidate"];
    panel().show(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, tr("默认仍用关键词"), 16.);
        paragraph(ui, text(&r["reason"]), 14., 22.);
        ui.add_space(6.);
        Grid::new("rank-results")
            .num_columns(3)
            .spacing(vec2(28., 7.))
            .show(ui, |ui| {
                for label in [tr("同组任务"), tr("关键词"), tr("个性化")] {
                    muted(ui, label);
                }
                ui.end_row();
                for (name, key, den) in [
                    (tr("前三命中"), "hit", "positive"),
                    (tr("无需技能却推荐"), "falsePositive", "negative"),
                    (tr("候选在本端不可用"), "unavailable", "availableKnown"),
                    (tr("误标为可用"), "falseReady", "readyChecked"),
                ] {
                    ui.label(name);
                    for v in [a, b] {
                        ui.label(share(
                            &v[key],
                            if r[den].is_null() { &v[den] } else { &r[den] },
                        ));
                    }
                    ui.end_row();
                }
                ui.label(tr("耗时 P95"));
                for v in [a, b] {
                    ui.label(format!(
                        "{:.2} ms",
                        v["p95us"].as_f64().unwrap_or(0.) / 1000.
                    ));
                }
                ui.end_row();
            });
        ui.add_space(8.);
        muted(
            ui,
            msg!(
                "改善 {}  ·  退步 {}  ·  持平 {}  ·  预期未知 {}",
                r["improved"],
                r["regressed"],
                r["unchanged"],
                r["unknown"]
            ),
        );
        muted(
            ui,
            msg!(
                "未标注候选可用性  ·  关键词 {} 项，个性化 {} 项",
                a["availableUnknown"],
                b["availableUnknown"]
            ),
        );
    });
    ui.add_space(6.);
    muted(
        ui,
        tr("命中按任一预期名称计算。可用性只统计独立标注的候选。真实使用与验收请查推荐记录。"),
    );
    ui.collapsing(tr("逐项核对"), |ui| {
        for (case, row) in cases.iter().zip(list(&r["rows"])) {
            ui.separator();
            ui.label(format!(
                "{}  ·  {}  ·  {}",
                row["number"],
                text(&case["agent"]),
                text(&case["query"])
            ));
            for (field, label) in [("baseline", tr("关键词")), ("candidate", tr("个性化"))] {
                let names = list(&row[field])
                    .iter()
                    .map(|item| text(&item["slug"]))
                    .collect::<Vec<_>>()
                    .join("、");
                muted(
                    ui,
                    format!(
                        "{}  {}",
                        label,
                        if names.is_empty() {
                            tr("无候选")
                        } else {
                            &names
                        }
                    ),
                );
            }
        }
    });
}
