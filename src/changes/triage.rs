//! Suggest a next check for a single event, without writing a verdict or
//! examining conversation text, skill files, or a different task's review.
use super::{Dataset, V, array, text};
use crate::{access, capabilities, evidence, replay_ui::FollowUps, tasks::Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Install,
    Draft,
    Verify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Invisible,
    LoadFailed,
    MissingEntry,
    Recovered,
    ReadOnly,
    External,
    Mismatch,
    Unconfirmed,
    Inconclusive,
}

impl Reason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Invisible => "任务复核标记此技能在运行时不可见。",
            Self::LoadFailed => "加载失败，尚未确认这次任务后来成功加载。",
            Self::MissingEntry => "入口读取失败，当前扫描也没有找到该客户端的可用入口。",
            Self::Recovered => "后续已确认访问成功，请核对工具结果和交付。",
            Self::ReadOnly => "日志只确认读过入口，无法判断是否执行了技能。",
            Self::External => "复核提到工具或环境问题，请先核对执行结果。",
            Self::Mismatch => "已确认加载，验收记录指出步骤或输出不符合要求。",
            Self::Unconfirmed => "缺少成功回执，暂时无法判断。",
            Self::Inconclusive => "当前证据不足以判断是否要修改技能。",
        }
    }

    fn suggestion(self) -> Triage {
        let route = match self {
            Self::Invisible | Self::LoadFailed | Self::MissingEntry => Route::Install,
            Self::Mismatch => Route::Draft,
            _ => Route::Verify,
        };
        Triage {
            route,
            reason: self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Triage {
    pub route: Route,
    pub reason: Reason,
}

fn has_entry(ds: &Dataset, agent: &str, slug: &str) -> bool {
    ds.skills.iter().any(|s| {
        s["slug"] == slug
            && array(&s["locations"]).iter().any(|loc| {
                loc["agent"] == agent
                    && loc["broken"] != true
                    && loc["blocked"] != true
                    && text(&loc["entryName"]).eq_ignore_ascii_case("SKILL.md")
                    && capabilities::directory_allowed(&ds.config, agent, loc)
            })
    })
}

// A task-level review cannot be attributed to each loaded skill by default.
fn attributable(ds: &Dataset, task: &Task, slug: &str) -> bool {
    if task.review["expectations"][slug]["expected"] == "no" {
        return false;
    }
    if text(&task.review["reason"])
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.'))
        .any(|word| word == slug)
    {
        return true;
    }
    task.parts.iter().all(|part| {
        let Some(row) = ds.sessions.get(part.session) else {
            return false;
        };
        !ds.retained.contains(text(&row["id"]))
            && access::enabled(&ds.config, &format!("logs|{}", text(&row["agent"])))
            && !evidence::events(row).any(|e| {
                e["kind"] == "loaded"
                    && e["skill"] != slug
                    && evidence::verified_access(e)
                    && part.contains(e["turn"].as_i64().unwrap_or(1))
            })
    })
}

fn reviewed_load(ds: &Dataset, task: &Task, slug: &str) -> Reason {
    let review = &task.review;
    if !task.formal()
        || review["final"] == "pass"
        || (review["final"] != "fail" && review["first"] != "fail")
    {
        return Reason::Inconclusive;
    }
    // Only use the reviewer's stated reason. The transcript and evidence
    // may contain examples, quoted instructions, or information about others.
    let note = text(&review["reason"]).to_lowercase();
    let mentions = |terms: &[&str]| terms.iter().any(|term| note.contains(term));
    if mentions(&[
        "工具",
        "环境",
        "权限",
        "依赖",
        "网络",
        "登录",
        "超时",
        "tool",
        "permission",
        "network",
        "timeout",
        "timed out",
        "environment",
        "ツール",
        "タイムアウト",
        "도구",
        "시간 초과",
        "outil",
        "délai",
        "ferramenta",
        "tempo limite",
    ]) {
        return Reason::External;
    }
    let missing = mentions(&["遗漏", "漏掉", "漏了", "缺少", "缺失", "少了", "未按要求"])
        && mentions(&[
            "步骤", "流程", "汇总", "合计", "总计", "字段", "回读", "输出", "列名",
        ]);
    if !mentions(&[
        "并非",
        "不是",
        "不确定",
        "没有遗漏",
        "无误",
        "not a ",
        "no missing",
    ]) && (missing
        || mentions(&[
            "缺步骤",
            "缺任务步骤",
            "格式错误",
            "格式不符",
            "格式不对",
            "格式与验收规则不一致",
            "输出不符合",
            "missing step",
            "omitted step",
            "skipped step",
            "missing task step",
            "wrong format",
            "incorrect format",
            "format mismatch",
            "手順の漏れ",
            "手順が不足",
            "形式が違",
            "단계 누락",
            "형식 오류",
            "étape manquante",
            "format incorrect",
            "etapa ausente",
            "formato incorreto",
        ]))
        && attributable(ds, task, slug)
    {
        return Reason::Mismatch;
    }
    Reason::Inconclusive
}

/// The caller supplies the original event index, not a filtered row number.
/// A missing or restricted source has no actionable suggestion.
pub fn triage(ds: &Dataset, sid: &str, event: usize) -> Option<Triage> {
    if sid.is_empty() || ds.retained.contains(sid) {
        return None;
    }
    let first = ds.tasks.items.get(ds.tasks.locate(sid, 1)?)?;
    let row = first
        .parts
        .iter()
        .find_map(|part| ds.sessions.get(part.session).filter(|r| r["id"] == sid))?;
    let agent = text(&row["agent"]);
    let selected = array(&row["events"]).get(event)?;
    let slug = text(&selected["skill"]);
    if selected["manual"] == true
        || slug.is_empty()
        || agent.is_empty()
        || !access::enabled(&ds.config, &format!("logs|{agent}"))
    {
        return None;
    }
    let task_at = |e: &V| ds.tasks.locate(sid, e["turn"].as_i64().unwrap_or(1));
    let index = task_at(selected)?;
    let task = ds.tasks.items.get(index)?;
    let reason = if !task.uncertain && task.review["expectations"][slug]["visibility"] == "no" {
        Reason::Invisible
    } else if selected["failed"] == true {
        if FollowUps::new(row).links(event).any(|(next, _)| {
            let later = &row["events"][next];
            evidence::confirms_recovery(selected, later) && task_at(later) == Some(index)
        }) {
            Reason::Recovered
        } else if selected["source"] == "native_tool" {
            Reason::LoadFailed
        } else if selected["source"] == "entry_read"
            && access::enabled(&ds.config, &format!("skills|{agent}"))
            && !has_entry(ds, agent, slug)
        {
            Reason::MissingEntry
        } else {
            Reason::Unconfirmed
        }
    } else {
        match text(&selected["kind"]) {
            "read" => Reason::ReadOnly,
            "loaded" => reviewed_load(ds, task, slug),
            "requested" | "inferred" => Reason::Unconfirmed,
            _ => return None,
        }
    };
    Some(reason.suggestion())
}
