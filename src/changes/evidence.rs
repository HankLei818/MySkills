use super::*;
use crate::tasks::Task;
use std::collections::BTreeSet;

/// Bind a draft to the selected call, even if another call in the same
/// turn failed. Store only a local reference and a key for the event fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    sid: String,
    index: usize,
    key: String,
}
impl Origin {
    pub fn from_event(row: &V, index: usize) -> Option<Self> {
        let sid = row["id"].as_str()?;
        let event = array(&row["events"]).get(index)?;
        if sid.is_empty() || text(&event["skill"]).is_empty() || event["manual"] == true {
            return None;
        }
        Some(Self {
            sid: sid.to_owned(),
            index,
            key: mark(row, event),
        })
    }
    pub fn from_pointer(p: &V) -> Option<Self> {
        Some(Self {
            sid: p["sid"].as_str()?.to_owned(),
            index: p["event"].as_u64()?.try_into().ok()?,
            key: p["eventKey"].as_str()?.to_owned(),
        })
    }
    pub fn matches(&self, row: &V, index: usize) -> bool {
        self.index == index
            && row["id"] == self.sid
            && array(&row["events"])
                .get(index)
                .is_some_and(|event| self.key == mark(row, event))
    }
}
fn mark(row: &V, event: &V) -> String {
    catalog::key(
        &json!([
            row["agent"],
            event["skill"],
            event["turn"],
            event["line"],
            event["resultLine"],
            event["time"],
            event["kind"],
            event["failed"],
            event["source"],
            event["version"],
            event["manual"]
        ])
        .to_string(),
    )
}

#[derive(Clone, Copy)]
struct Sight<'a> {
    task: &'a Task,
    row: &'a V,
    index: usize,
    event: &'a V,
}

impl Sight<'_> {
    fn loaded(&self) -> bool {
        matches!(text(&self.event["kind"]), "loaded" | "read") && self.event["failed"] != true
    }
    fn accepted(&self) -> bool {
        let review = &self.task.review;
        self.task.formal()
            && (review["final"] == "pass"
                || (review["final"] != "fail" && review["first"] == "pass"))
    }
    fn failed(&self) -> bool {
        let review = &self.task.review;
        self.task.formal() && (review["first"] == "fail" || review["final"] == "fail")
    }
    fn model(&self) -> &str {
        crate::evidence::model(self.row, self.event)
    }
    fn pointer(&self, label: &str) -> V {
        json!({"taskId":self.task.id,"sid":self.row["id"],"turn":self.event["turn"].as_u64().unwrap_or(1),"event":self.index,"eventKey":mark(self.row,self.event),
            "kind":self.event["kind"],"agent":self.row["agent"],"model":self.model(),"formal":self.task.formal(),
            "label":label,"failed":self.event["failed"],"version":self.event["version"],"versionSource":self.event["versionSource"]})
    }
}

fn events<'a>(ds: &'a Dataset, task: &'a Task, slug: &'a str) -> impl Iterator<Item = Sight<'a>> {
    task.parts.iter().flat_map(move |part| {
        let row = &ds.sessions[part.session];
        crate::evidence::events(row)
            .enumerate()
            .filter_map(move |(index, event)| {
                (event["skill"] == slug && part.contains(event["turn"].as_i64().unwrap_or(1)))
                    .then_some(Sight {
                        task,
                        row,
                        index,
                        event,
                    })
            })
    })
}

fn check_source(ds: &Dataset, skill: &V, blockers: &mut Vec<String>, cautions: &mut Vec<String>) {
    let loc = &skill["locations"][0];
    if !validation::enabled(&ds.config, loc) {
        blockers.push("技能来源已停用，请先核对读取范围。".into());
    } else if loc["scope"] == "草稿" {
        blockers.push("请选择原技能作为基线，候选草稿在下一步关联。".into());
    } else if loc["blocked"] == true || loc["broken"] == true {
        blockers.push("技能引用失效或指向范围外，请先修复路径或授权。".into());
    } else if text(&skill["version"]).is_empty() || !loc.is_object() {
        blockers.push("没有可验证的包指纹，请先检查权限、入口与链接。".into());
    } else {
        if loc["link"] == true || array(&skill["locations"]).len() > 1 {
            cautions.push("当前技能由链接或多个入口引用，试用需另选独立的个人副本。".into());
        }
        let Ok(files) = catalog::source(skill).and_then(|root| catalog::bundle(&root)) else {
            blockers.push("技能位置已改变或缺少读取权限，请先修复并重新扫描。".into());
            return;
        };
        let Ok(body) = catalog::preview(skill, "SKILL.md") else {
            blockers.push("入口文件无法安全读取，请核对文件类型、大小与权限。".into());
            return;
        };
        let paths = files
            .iter()
            .map(|(p, _)| p.as_str())
            .collect::<BTreeSet<_>>();
        let missing = body
            .split("](")
            .skip(1)
            .filter_map(|s| s.split_once(')'))
            .map(|(url, _)| {
                url.split('#')
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches("./")
            })
            .filter(|p| {
                p.starts_with("scripts/")
                    || p.starts_with("references/")
                    || p.starts_with("assets/")
            })
            .filter(|p| !p.ends_with('/') && !paths.contains(*p))
            .collect::<BTreeSet<_>>();
        if !missing.is_empty() {
            cautions.push(format!(
                "入口中有 {} 处相对引用未在包内找到，请先核对依赖文件。",
                missing.len()
            ));
        }
        if paths.iter().any(|p| {
            p.starts_with("scripts/")
                || matches!(
                    p.rsplit('/').next(),
                    Some("requirements.txt" | "package.json" | "pyproject.toml" | "Cargo.toml")
                )
        }) {
            cautions.push(
                "包内含脚本或依赖清单，请先确认工具权限和依赖可用性。文本对照不会执行它们。".into(),
            );
        }
    }
}

fn matches_tags(tags: &[V], task: &Task) -> bool {
    tags.is_empty() || tags.iter().any(|t| array(&task.review["tags"]).contains(t))
}

/// Return pointers into the local evidence index, never a transcript or an
/// inferred verdict about the cause of a task's failure.
pub fn diagnose(ds: &Dataset, task_id: &str, skill_id: &str) -> V {
    diagnose_at(ds, task_id, skill_id, None)
}
pub fn diagnose_at(ds: &Dataset, task_id: &str, skill_id: &str, origin: Option<&Origin>) -> V {
    let Some(skill) = ds.skills.iter().find(|s| s["id"] == skill_id) else {
        return json!({"signal":null,"counter":null,"agent":null,"model":null,"tags":[],
            "blockers":["原技能已移出当前范围，请重新选择。"],"cautions":[]});
    };
    let slug = text(&skill["slug"]);
    let mut blockers = Vec::new();
    let mut cautions = Vec::new();
    check_source(ds, skill, &mut blockers, &mut cautions);
    let selected = ds.tasks.items.iter().find(|t| t.id == task_id);
    if !task_id.is_empty() && selected.is_none() {
        blockers.push("原任务已移出当前范围或归属有变，请重新选择。".into());
    }
    let all = || ds.tasks.items.iter().flat_map(|t| events(ds, t, slug));
    let rank = |s: &Sight| {
        if s.event["failed"] == true {
            3
        } else if s.failed() {
            2
        } else if !task_id.is_empty() {
            1
        } else {
            0
        }
    };
    let signal = ds
        .tasks
        .items
        .iter()
        .filter(|t| task_id.is_empty() || t.id == task_id)
        .flat_map(|t| events(ds, t, slug))
        .filter(|s| match origin {
            None => rank(s) > 0,
            Some(source) => {
                source.matches(s.row, s.index)
                    && !ds.retained.contains(text(&s.row["id"]))
                    && crate::access::enabled(
                        &ds.config,
                        &format!("logs|{}", text(&s.row["agent"])),
                    )
            }
        })
        .max_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.task.latest.total_cmp(&b.task.latest))
        });
    if origin.is_some() && signal.is_none() {
        blockers.push("索引已变化，请重新核对事件".into());
    }
    let source = selected.or_else(|| signal.map(|s| s.task));
    let tags = source.map_or(&[][..], |t| array(&t.review["tags"]));
    if let Some(t) = selected
        && signal.is_none()
    {
        if t.review["expectations"][slug].is_null() {
            blockers.push("这项任务没有该技能的事件或职责记录，请核对技能。".into());
        } else {
            cautions.push("仅记录了任务职责，没有可跳转的实际使用事件，需核对是否漏触发。".into());
        }
    }
    let agent = signal.map(|s| text(&s.row["agent"]));
    let model = signal.as_ref().map(Sight::model);
    let counter = all()
        .filter(|s| {
            s.loaded()
                && source.is_none_or(|t| t.id != s.task.id)
                && (!s.failed() || s.accepted())
                && matches_tags(tags, s.task)
        })
        .max_by(|a, b| {
            let rank = |s: &Sight| {
                (
                    s.accepted(),
                    agent == Some(text(&s.row["agent"])),
                    model == Some(s.model()),
                    s.event["version"] == skill["version"],
                )
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.task.latest.total_cmp(&b.task.latest))
        });
    if let Some(s) = source {
        if s.review["expectations"][slug]["visibility"] == "no" {
            cautions.push("任务复核记录为运行时不可见，请先检查技能发现范围与权限。".into());
        }
        let reason = text(&s.review["reason"]);
        if ["工具", "环境", "权限", "依赖", "网络", "登录", "超时"]
            .iter()
            .any(|k| reason.contains(k))
        {
            cautions.push(
                "任务复核提到工具或环境问题，请先排除外部故障，再判断指令是否需要修改。".into(),
            );
        }
    }
    if let Some(s) = signal {
        if s.event["failed"] == true {
            cautions.push(
                if s.event["recoveredByLine"].is_number() {
                    "这次访问失败后有恢复记录，请核对工具回执和最终验收。"
                } else {
                    "日志记录了访问失败，请先核对工具回执与权限，尚不能归因于技能内容。"
                }
                .into(),
            );
        }
        if text(&s.event["version"]).is_empty() {
            cautions.push("原事件没有版本证据，当前包只能作为新实验基线。".into());
        } else if s.event["version"] != skill["version"] {
            cautions.push("原事件记录的版本与当前包不同，请先核对两版差异。".into());
        }
    }
    if signal.is_none_or(|s| s.event["failed"] != true && !s.failed()) {
        cautions.push("没有已验收的失败或明确的访问错误，请先核实问题。".into());
    }
    match counter {
        None => cautions.push("未找到同类成功记录，请准备一个原先能通过的保护用例。".into()),
        Some(c) => {
            if !c.accepted() {
                cautions.push("参考任务只有读取或加载证据，不能据此认定交付成功。".into());
            }
            if model.is_some_and(|m| m != c.model()) || agent.is_some_and(|a| a != c.row["agent"]) {
                cautions.push("参考任务的模型或 Agent 与原记录不同，需先排除环境差异。".into());
            }
        }
    }
    let signal = signal.map(|s| {
        s.pointer(if s.event["failed"] == true {
            "访问失败"
        } else if s.failed() {
            "交付曾未通过，关联事件仅供核对"
        } else {
            "关联事件，未确认失败"
        })
    });
    let counter = counter.map(|s| {
        s.pointer(if s.accepted() && tags.is_empty() {
            "同一技能的任务有通过依据，需核对场景"
        } else if s.accepted() {
            "同类任务有通过依据"
        } else {
            "仅观察到成功读取或加载，交付未验收"
        })
    });
    json!({"signal":signal,"counter":counter,"blockers":blockers,"cautions":cautions,"tags":tags,"agent":agent,"model":model})
}

#[derive(Default)]
struct Bucket<'a> {
    ids: Vec<&'a str>,
    models: BTreeSet<String>,
    tags: BTreeSet<&'a str>,
    reviewed: usize,
    first_known: usize,
    first_pass: usize,
    final_known: usize,
    final_pass: usize,
    corrections: u64,
    corrections_known: usize,
    rework: usize,
    elapsed: Vec<u64>,
    tokens: Vec<u64>,
}

impl<'a> Bucket<'a> {
    fn add(&mut self, ds: &Dataset, task: &'a Task, models: BTreeSet<String>) {
        self.ids.push(&task.id);
        self.models.extend(models);
        let review = &task.review;
        self.tags
            .extend(array(&review["tags"]).iter().filter_map(V::as_str));
        if task.formal() {
            self.reviewed += 1;
            self.first_known += usize::from(matches!(text(&review["first"]), "pass" | "fail"));
            self.first_pass += usize::from(review["first"] == "pass");
            self.final_known += usize::from(matches!(text(&review["final"]), "pass" | "fail"));
            self.final_pass += usize::from(review["final"] == "pass");
        }
        if let Some(n) = review["corrections"].as_u64() {
            self.corrections += n;
            self.corrections_known += 1;
            self.rework += usize::from(n > 0);
        }
        let summary = task.summary(&ds.sessions);
        self.elapsed.extend(summary["elapsedMs"].as_u64());
        self.tokens.extend(summary["tokens"].as_u64());
    }
    fn stats(mut self) -> V {
        self.elapsed.sort_unstable();
        let n = self.elapsed.len();
        let median = (n > 0).then(|| self.elapsed[(n - 1) / 2].midpoint(self.elapsed[n / 2]));
        let p90 = (n > 0).then(|| self.elapsed[(n * 9).div_ceil(10) - 1]);
        let total = (!self.tokens.is_empty())
            .then(|| self.tokens.iter().try_fold(0u64, |a, &b| a.checked_add(b)))
            .flatten();
        json!({"tasks":self.ids.len(),"taskIds":self.ids,"models":self.models,"tags":self.tags,"reviewed":self.reviewed,
            "firstKnown":self.first_known,"firstPass":self.first_pass,"finalKnown":self.final_known,"finalPass":self.final_pass,
            "corrections":(self.corrections_known>0).then_some(self.corrections),"correctionsKnown":self.corrections_known,
            "rework":(self.corrections_known>0).then_some(self.rework),
            "elapsedMs":{"known":n,"median":median,"p90":p90},"tokens":{"known":self.tokens.len(),"total":total}})
    }
}

/// Version attribution needs a dated receipt or injection. A newer installation,
/// thread update date, model setting, or task label never substitutes for one.
pub fn observe(ds: &Dataset, item: &V) -> V {
    let mut before = Bucket::default();
    let mut after = Bucket::default();
    let mut unknown = Vec::new();
    let mut excluded = Vec::new();
    let mut other_agents = Vec::new();
    let slug = text(&item["slug"]);
    let tags = array(&item["tags"]);
    let trial = item["trialAt"].as_f64().filter(|n| *n > 0.);
    let end = item["revertedAt"].as_f64().or_else(|| {
        ds.changes
            .iter()
            .find(|op| op["op"] == item["op"] && op["undone"] == true)
            .and_then(|op| op["time"].as_f64())
    });
    if let Some(at) = trial {
        for task in &ds.tasks.items {
            let mut models = BTreeSet::new();
            let mut phases = BTreeSet::new();
            // The entry may have been opened for editing or inspection.
            // Only a confirmed load can link a delivery to the trial.
            for s in events(ds, task, slug).filter(|s| s.loaded() && s.event["kind"] == "loaded") {
                let e = s.event;
                let phase = if s.row["agent"] != item["agent"] {
                    "other"
                } else if !matches_tags(tags, task) || task.uncertain {
                    "excluded"
                } else if !matches!(text(&e["versionSource"]), "receipt" | "injection")
                    || text(&e["version"]).is_empty()
                {
                    "unknown"
                } else if let Some(t) = e["time"].as_f64().filter(|n| *n > 0.) {
                    if t < at && e["version"] == item["baseline"] {
                        "before"
                    } else if t >= at
                        && end.is_none_or(|stop| t < stop)
                        && e["version"] == item["candidateVersion"]
                    {
                        "after"
                    } else {
                        "excluded"
                    }
                } else {
                    "unknown"
                };
                phases.insert(phase);
                models.insert(s.model().to_owned());
            }
            if phases.is_empty() {
                continue;
            }
            // A follow-up in a task that started before the upgrade does
            // not constitute a new trial task. Separately split later turns
            // have their own scope, independent of the thread creation date.
            let existing = phases.contains("after")
                && (item["taskId"] == task.id
                    || task.parts.iter().any(|p| {
                        p.start == 1
                            && ds.sessions[p.session]["created"]
                                .as_f64()
                                .is_some_and(|t| t > 0. && t < at)
                    }));
            if phases.contains("other") {
                other_agents.push(&task.id);
            } else if existing
                || phases.contains("excluded")
                || (phases.contains("before") && phases.contains("after"))
            {
                excluded.push(&task.id);
            } else if phases.contains("unknown") {
                unknown.push(&task.id);
            } else if phases.contains("before") {
                before.add(ds, task, models);
            } else {
                after.add(ds, task, models);
            }
        }
    }
    let missing = before.ids.is_empty() || after.ids.is_empty();
    let model_changed = !missing && before.models != after.models;
    let same_scenario = tags
        .iter()
        .any(|t| before.tags.contains(text(t)) && after.tags.contains(text(t)));
    let message = if trial.is_none() {
        "尚未试用，部署后按实际版本证据分期。"
    } else if missing {
        "缺少可核对版本和时间的前后样本，请继续收集。"
    } else if model_changed {
        "前后模型不同，不能将结果差异归因于技能改动。"
    } else if before.models.contains("未知模型") || before.models.len() != 1 {
        "模型缺失或混合，需按同一模型核对。"
    } else if tags.is_empty() {
        "没有任务标签，无法确认场景相似，仅供观察。"
    } else if !same_scenario {
        "前后样本的任务标签不同，请继续收集同场景记录。"
    } else if before.final_known == 0 || after.final_known == 0 {
        "一侧缺少正式验收结果，请继续收集。"
    } else {
        "仅描述同类任务的观察结果，不证明改动带来提升。"
    };
    let comparable = !missing
        && !model_changed
        && before.models.len() == 1
        && !before.models.contains("未知模型")
        && same_scenario
        && before.final_known > 0
        && after.final_known > 0;
    json!({"before":before.stats(),"after":after.stats(),"unknown":unknown.len(),"excluded":excluded.len() + other_agents.len(),
        "unknownIds":unknown,"excludedIds":excluded,"otherAgentIds":other_agents,
        "modelChanged":model_changed,"comparable":comparable,"message":message})
}
