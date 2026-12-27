use super::*;
use crate::i18n::{msg, tr};
use crate::{
    manage::{self, Upgrade},
    store::{Dataset, Store},
};
use std::{collections::HashSet, sync::mpsc, time::Duration};

mod impact;

/// An experiment may only vouch for its own target and version pair.
/// Review the whole agent's batch even if a chart filter hides regressions.
pub struct TrialRequest {
    pub candidate_id: String,
    pub agent: String,
    pub plan_uid: String,
    pub baseline: String,
    pub candidate: String,
    pub slug: String,
    blocked: Option<String>,
    plans: usize,
    text_only: bool,
}
impl TrialRequest {
    pub(super) fn from_report(report: &V, agent: &str, draft: &V) -> Self {
        Self::reviewed(std::slice::from_ref(report), agent, draft)
    }

    fn reviewed(reports: &[V], agent: &str, draft: &V) -> Self {
        let report = reports.first().unwrap_or(&V::Null);
        let plan = &report["plan"];
        let selected = list(&report["pairs"])
            .iter()
            .filter(|p| p["agent"] == agent)
            .collect::<Vec<_>>();
        let expected = list(&plan["cases"]).len()
            * plan["repeat"].as_u64().unwrap_or_default().min(5) as usize;
        let blocked = if lab::comparison(plan) != lab::VERSION
            || !list(&plan["agents"]).iter().any(|a| a == agent)
            || selected.is_empty()
            || selected.len() != expected
        {
            Some(tr("此端未测或缺少配对，请先补测"))
        } else if selected.iter().any(|p| grade(p) == 2) {
            Some(tr("存在退步，请先改进并复测"))
        } else if selected.iter().any(|p| grade(p) == 5) {
            Some(tr("存在无效配对，请核对环境后复测"))
        } else if selected.iter().any(|p| p["on"]["outcome"] != "pass") {
            Some(tr("候选仍有未通过项，请先改进"))
        } else if draft["version"] != plan["candidateVersion"]
            || draft["slug"] != plan["skill"]
            || (!plan["candidateId"].is_null() && draft["id"] != plan["candidateId"])
        {
            Some(tr("草稿与报告不符，请重新选择"))
        } else {
            None
        };
        Self {
            candidate_id: text(&draft["id"]).into(),
            agent: agent.into(),
            plan_uid: text(&plan["uid"]).into(),
            baseline: text(&plan["version"]).into(),
            candidate: text(&plan["candidateVersion"]).into(),
            slug: text(&plan["skill"]).into(),
            blocked: blocked.map(str::to_owned).or_else(|| {
                crate::changes::assess(reports, agent)
                    .err()
                    .map(|e| e.to_string())
            }),
            plans: reports.len(),
            text_only: lab_agent::text_plan(plan),
        }
    }

    fn issue(&self, agent: &str, prior: &V, draft: &V) -> Option<&str> {
        self.blocked.as_deref().or_else(|| {
            if self.agent != agent || prior["agent"] != agent {
                Some(tr("此目标与报告不符，尚未验证"))
            } else if self.baseline != prior["version"] || self.slug != prior["slug"] {
                Some(tr("当前旧版与实验基线不同，尚未验证"))
            } else if self.candidate_id != draft["id"]
                || self.candidate != draft["version"]
                || self.slug != draft["slug"]
            {
                Some(tr("草稿已变化，尚未验证"))
            } else {
                None
            }
        })
    }
}

#[derive(Default)]
pub struct TrialUi {
    binding: Option<TrialRequest>,
    key: String,
    upgrade: Option<Upgrade>,
    checked: bool,
    error: String,
    checking: Option<mpsc::Receiver<Result<V>>>,
    preview: Option<V>,
    adoption: Option<V>,
}

impl TrialUi {
    pub fn bind(&mut self, request: TrialRequest) {
        *self = Self {
            binding: Some(request),
            ..Default::default()
        };
    }
    pub fn bind_reviewed(&mut self, reports: &[V], agent: &str, draft: &V) {
        self.bind(TrialRequest::reviewed(reports, agent, draft));
    }
    pub fn take_adoption(&mut self) -> Option<V> {
        self.adoption.take()
    }
    pub fn available(&self) -> bool {
        !self.key.is_empty() || self.binding.is_some()
    }
    pub fn context(&self, ui: &mut Ui) {
        if let Some(b) = &self.binding {
            caption(
                ui,
                msg!(
                    "计划 {} · {} · {} → {}",
                    b.plan_uid.chars().take(8).collect::<String>(),
                    b.agent,
                    b.baseline.chars().take(8).collect::<String>(),
                    b.candidate.chars().take(8).collect::<String>()
                ),
            );
            if b.plans > 1 {
                caption(
                    ui,
                    msg!("已选择 {} 份报告，逐份核对同一端的完整配对。", b.plans),
                );
            }
            if let Some(reason) = &b.blocked {
                ui.colored_label(pal().bad, reason);
            } else if b.text_only {
                ui.colored_label(
                    pal().warn,
                    tr("仅测试了脱敏指令文本，未验证自动加载、脚本或完整包。"),
                );
            } else {
                caption(ui, tr("结论来自导入的验收依据，仅适用于计划所列场景。"));
            }
        }
    }

    fn adoption_ui(
        &mut self,
        ui: &mut Ui,
        store: &Store,
        data: &Dataset,
        draft: &V,
        agent: &str,
        ready: bool,
    ) {
        let mut matches = data.skills.iter().filter(|s| {
            let loc = &s["locations"][0];
            s["slug"] == draft["slug"]
                && list(&s["locations"]).len() == 1
                && loc["scope"] == "个人"
                && loc["agent"] == agent
                && loc["link"] == false
                && loc["broken"] == false
                && loc["blocked"] == false
        });
        let Some(actual) = matches.next().filter(|_| matches.next().is_none()) else {
            ui.colored_label(
                pal().warn,
                tr("未发现唯一的独立个人副本，不能接管共享、插件或链接位置。"),
            );
            self.checked = false;
            return;
        };
        let loc = &actual["locations"][0];
        if text(&loc["targetIdentity"]).is_empty()
            || text(&draft["locations"][0]["targetIdentity"]).is_empty()
        {
            ui.colored_label(pal().warn, tr("缺少目录身份，请重新扫描后再预览"));
            self.checked = false;
            return;
        }
        let prior = json!({"agent":agent,"slug":actual["slug"],"version":actual["version"]});
        if let Some(reason) = self
            .binding
            .as_ref()
            .and_then(|b| b.issue(agent, &prior, draft))
        {
            ui.colored_label(pal().warn, reason);
            return;
        }
        if data
            .changes
            .iter()
            .any(|op| op["path"] == loc["path"] && op["undone"] == false)
        {
            ui.colored_label(
                pal().warn,
                tr("此位置与已有回执不符，请在「变更与回退」中核对。"),
            );
            return;
        }
        ui.label(heading(ui, tr("先核对现有副本"), 16.));
        caption(
            ui,
            tr("接管只备份并登记当前版本。原包留在原处，确认升级时才会切换。"),
        );
        if let Some(rx) = &self.checking {
            match rx.try_recv() {
                Ok(result) => {
                    self.checking = None;
                    match result {
                        Ok(preview) => self.preview = Some(preview),
                        Err(e) => self.error = e.to_string(),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.checking = None;
                    self.error = tr("核对中断，请重试").into();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    caption(ui, tr("正在核对归属、其他引用和完整包指纹…"));
                    ui.ctx().request_repaint_after(Duration::from_millis(80));
                    return;
                }
            }
        }
        if let Some(preview) = &self.preview {
            caption(
                ui,
                msg!(
                    "原包 {} · 初始备份保存在 {}",
                    short(&preview["version"]),
                    text(&preview["backupRoot"])
                ),
            );
            ui.checkbox(
                &mut self.checked,
                tr("已确认这是我的独立个人副本，同意备份并接管"),
            );
            if ui
                .add_enabled_ui(self.checked && ready, |ui| primary(ui, tr("备份并接管")))
                .inner
            {
                self.checked = false;
                self.adoption = self.preview.take();
            }
        } else {
            if !self.error.is_empty() {
                ui.colored_label(pal().bad, tr(&self.error));
            }
            if ui
                .add_enabled_ui(ready, |ui| primary(ui, tr("检查独立副本")))
                .inner
            {
                self.error.clear();
                let (tx, rx) = mpsc::channel();
                self.checking = Some(rx);
                let (db, actual, agent) = (store.clone(), actual.clone(), agent.to_owned());
                std::thread::spawn(move || {
                    let _ = tx.send(manage::preview_adoption(&db, &actual, &agent));
                });
                ui.ctx().request_repaint();
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        store: &Store,
        data: &Dataset,
        selected: &HashSet<String>,
        agent: &str,
        ready: bool,
    ) -> Option<Upgrade> {
        self.show_with_diff(ui, store, data, selected, agent, |_, _| ready)
    }

    /// Keep the same evidence gates for the stand-alone trial panel and for
    /// the deployment dialog with its shared, asynchronous package comparison.
    pub fn show_with_diff(
        &mut self,
        ui: &mut Ui,
        store: &Store,
        data: &Dataset,
        selected: &HashSet<String>,
        agent: &str,
        render: impl FnOnce(&mut Ui, Option<(&V, &V)>) -> bool,
    ) -> Option<Upgrade> {
        let draft = if selected.len() == 1 {
            data.skills
                .iter()
                .find(|s| selected.contains(text(&s["id"])))
        } else {
            None
        };
        let Some(draft) = draft.filter(|d| d["locations"][0]["scope"] == "草稿") else {
            self.clear_preview();
            if self.binding.as_ref().is_some_and(|b| b.blocked.is_none()) {
                ui.colored_label(pal().warn, tr("找不到已验证的原草稿，请重新核对来源。"));
            }
            return None;
        };
        let Some(impact) = manage::trial_impact(&data.skills, draft, agent) else {
            self.clear_preview();
            if self.binding.as_ref().is_some_and(|b| b.blocked.is_none()) {
                ui.colored_label(
                    pal().warn,
                    tr("未发现唯一的独立个人副本，不能接管共享、插件或链接位置。"),
                );
            }
            return None;
        };
        self.prepare_preview(data, store, draft, agent, &impact);
        if impact.shared {
            impact::show(ui, store, &impact, None);
            ui.colored_label(
                pal().warn,
                tr("目录被共用或通过链接访问。请先为此 Agent 建立独立副本，再试用。"),
            );
            return None;
        }
        let Some(plan) = &self.upgrade else {
            if self.binding.as_ref().is_some_and(|b| b.blocked.is_none())
                && draft["locations"][0]["link"] == false
            {
                impact::show(ui, store, &impact, None);
                let ready = render(ui, None);
                self.adoption_ui(ui, store, data, draft, agent, ready);
            } else {
                self.clear_preview();
            }
            return None;
        };
        let (old, new) = (&plan.prior, &plan.candidate);
        ui.add_space(6.);
        ui.label(heading(
            ui,
            msg!("升级 {} 的受管副本", text(&old["slug"])),
            16.,
        ));
        impact::show(ui, store, &impact, Some(plan));
        egui::Frame::new()
            .fill(pal().soft)
            .inner_margin(12)
            .corner_radius(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.columns(2, |cols| {
                    for (col, (title, pkg)) in cols
                        .iter_mut()
                        .zip([(tr("当前版本"), old), (tr("候选草稿"), new)])
                    {
                        caption(col, title);
                        col.monospace(short(&pkg["version"]));
                    }
                });
            });
        let original = data
            .skills
            .iter()
            .find(|s| s["locations"][0]["path"] == old["path"])?;
        if text(&original["locations"][0]["targetIdentity"]).is_empty()
            || text(&new["locations"][0]["targetIdentity"]).is_empty()
        {
            ui.colored_label(pal().warn, tr("缺少目录身份，请重新扫描后再预览"));
            self.checked = false;
            return None;
        }
        let ready = render(ui, Some((original, new)));
        if !ready {
            self.checked = false;
        }
        if !self.error.is_empty() {
            ui.colored_label(pal().bad, tr(&self.error));
        }
        caption(
            ui,
            tr("仅切换此端。验证目录归属、引用和包指纹后保留旧版。在「变更与回退」恢复。"),
        );
        if self.binding.is_none() && old["action"] == "接管快照" {
            ui.colored_label(
                pal().warn,
                tr("请从已验证的版本对照报告进入试用，再切换此端副本。"),
            );
            return None;
        }
        if let Some(b) = &self.binding
            && let Some(reason) = b.issue(agent, old, new)
        {
            if b.blocked.is_none() {
                ui.colored_label(pal().warn, reason);
            }
            self.checked = false;
            return None;
        }
        ui.add_enabled(
            ready && self.error.is_empty(),
            egui::Checkbox::new(
                &mut self.checked,
                tr("已核对草稿来源与改动，同意替换此端副本"),
            ),
        );
        let confirmed = ui
            .add_enabled_ui(self.checked && ready && self.error.is_empty(), |ui| {
                primary(ui, tr("保存旧版并升级"))
            })
            .inner;
        if confirmed {
            self.checked = false;
            self.upgrade.take()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trial_is_bound_to_every_result_for_one_agent_and_the_exact_artifacts() {
        let mut report = json!({
            "plan":{"uid":"plan","skill":"demo","agents":["A","B"],"cases":[{"uid":"x"},{"uid":"y"}],
                "repeat":1,"comparison":"version","version":"v1","candidateVersion":"v2","candidateId":"draft"},
            "pairs":[
                {"agent":"A","case":"x","issue":"","off":{"outcome":"fail"},"on":{"outcome":"pass"}},
                {"agent":"A","case":"y","issue":"","off":{"outcome":"pass"},"on":{"outcome":"pass"}},
                {"agent":"B","case":"x","issue":"","off":{"outcome":"pass"},"on":{"outcome":"fail"}},
                {"agent":"B","case":"y","issue":"","off":{"outcome":"pass"},"on":{"outcome":"pass"}}
            ]
        });
        for (i, case) in report["plan"]["cases"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            case["task"] = json!(format!("case {i}"));
            case["rule"] = json!("validate");
        }
        for pair in report["pairs"].as_array_mut().unwrap() {
            pair["repeat"] = json!(1);
            for (arm, mode, v) in [("off", "baseline", "v1"), ("on", "candidate", "v2")] {
                pair[arm]["agent"] = pair["agent"].clone();
                pair[arm]["case"] = pair["case"].clone();
                pair[arm]["version"] = json!(v);
                pair[arm]["mode"] = json!(mode);
                pair[arm]["repeat"] = json!(1);
                pair[arm]["evidence"] = json!("Observed");
            }
        }
        let prior = json!({"agent":"A","version":"v1","slug":"demo"});
        let draft = json!({"id":"draft","version":"v2","slug":"demo"});
        let trial = TrialRequest::from_report(&report, "A", &draft);
        assert_eq!(trial.plan_uid, "plan");
        assert!(trial.issue("A", &prior, &draft).is_none());
        assert!(trial.issue("B", &prior, &draft).is_some());
        let mut new_prior = prior.clone();
        new_prior["version"] = json!("different");
        assert!(trial.issue("A", &new_prior, &draft).is_some());
        let mut changed = draft.clone();
        changed["id"] = json!("other");
        assert!(trial.issue("A", &prior, &changed).is_some());
        let blocked = |report: &V, agent: &str| {
            TrialRequest::from_report(report, agent, &draft)
                .blocked
                .unwrap()
        };
        assert!(blocked(&report, "B").contains("退步"));
        assert!(blocked(&report, "untested").contains("未测"));
        report["pairs"][2]["issue"] = json!("invalid");
        assert!(blocked(&report, "B").contains("无效"));
        report["pairs"].as_array_mut().unwrap().pop();
        assert!(blocked(&report, "B").contains("缺少"));
    }
}
