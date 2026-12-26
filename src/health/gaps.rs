//! Candidates come from explicit responsibilities, task labels, verified
//! outcomes and opted-in examples. Never parse a log body for user intent.
use super::*;
use std::cmp::Reverse;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    Description {
        agent: String,
        skill: String,
        version: String,
        expected: bool,
    },
    Prompt(String),
    Combine {
        agent: String,
        skills: Vec<(String, String)>,
    },
    Extract(String),
}

#[derive(Default)]
struct Signals {
    yes: Vec<usize>,
    no: Vec<usize>,
    tagged: Vec<usize>,
    extras: usize,
}
impl Signals {
    fn mark(&mut self, i: usize, support: bool) {
        if support {
            self.yes.push(i)
        } else {
            self.no.push(i)
        }
    }
}

// Only labels are displayed verbatim after cleaning. For free-form review
// reasons and optional tasks, expose these action names, never the source text.
fn steps(s: &str) -> BTreeSet<String> {
    let s = s.to_lowercase();
    let mut topics = BTreeSet::new();
    for (step, patterns) in [
        ("去重", &["去重", "deduplicat", "remove duplicates"][..]),
        ("回读核对", &["回读", "读回", "read back"]),
        ("对账", &["对账", "reconcil"]),
        (
            "字段校验",
            &["校验字段", "字段校验", "核对字段", "validate fields"],
        ),
        (
            "权限检查",
            &["权限检查", "检查权限", "核对权限", "check permissions"],
        ),
        ("筛选", &["筛选", "过滤", "filter rows"]),
        ("合并表格", &["合并表格", "合并工作表", "merge sheets"]),
        ("汇总", &["汇总", "聚合", "aggregate", "group by"]),
        ("格式转换", &["转成", "转换为", "格式转换", "convert to"]),
        ("脱敏", &["脱敏", "打码", "redact"]),
        ("导出", &["导出", "export "]),
        ("归档", &["归档", "archive "]),
        ("备份", &["备份", "back up", "backup"]),
        ("代码审查", &["审查代码", "代码审查", "code review"]),
        ("回归测试", &["回归测试", "跑回归", "regression test"]),
        ("生成图表", &["生成图表", "绘制图表", "画图", "chart "]),
        ("生成报告", &["生成报告", "出报告", "generate report"]),
        ("翻译", &["翻译", "translate "]),
        ("排版", &["排版", "format document"]),
    ] {
        if patterns.iter().any(|word| {
            s.match_indices(word).any(|(i, _)| {
                let prefix = s[..i].trim_end();
                ![
                    "不要",
                    "无需",
                    "禁止",
                    "不需要",
                    "跳过",
                    "do not",
                    "without",
                    "skip",
                ]
                .iter()
                .any(|p| prefix.ends_with(p))
            })
        }) {
            topics.insert(step.to_owned());
        }
    }
    topics
}

fn roles(
    signals: &mut BTreeMap<Rule, Signals>,
    i: usize,
    row: &Record<'_>,
    available: &BTreeSet<(&str, &str)>,
) {
    // A task-level expectation cannot identify a target among multiple agents.
    let Some(&agent) = row
        .key
        .agents
        .first()
        .filter(|name| !name.is_empty() && row.key.agents.len() == 1)
    else {
        return;
    };
    let mut together = vec![];
    for (skill, e) in row.task.review["expectations"]
        .as_object()
        .into_iter()
        .flatten()
    {
        if e["visibility"] != "yes"
            || !matches!(text(&e["expected"]), "yes" | "no")
            || !available.contains(&(skill, agent))
        {
            continue;
        }
        let seen = row.loaded.contains(skill.as_str());
        let loaded = match (text(&e["loaded"]), seen) {
            ("no", false) => Some(false),
            ("no", true) => continue,
            ("yes", _) | (_, true) => Some(true),
            _ => None,
        };
        let mut versions = row
            .key
            .versions
            .iter()
            .filter(|(_, name, _)| *name == skill)
            .map(|(_, _, v)| *v);
        let observed = versions.next();
        if versions.next().is_some() {
            continue;
        }
        let version = observed.unwrap_or_default();
        let expected = e["expected"] == "yes";
        // A verified entry read can support checking a possible combination.
        // A claim about a trigger mismatch still needs a known load state.
        if expected && loaded.unwrap_or(observed.is_some()) {
            together.push((skill.clone(), version.to_owned()));
        }
        if e["trigger"] == "natural"
            && let Some(loaded) = loaded
        {
            signals
                .entry(Rule::Description {
                    agent: agent.to_owned(),
                    skill: skill.clone(),
                    version: version.to_owned(),
                    expected,
                })
                .or_default()
                .mark(i, expected != loaded);
        }
    }
    if together.len() >= 2 && row.key.outcome != Outcome::Unknown {
        together.sort();
        signals
            .entry(Rule::Combine {
                agent: agent.to_owned(),
                skills: together,
            })
            .or_default()
            .mark(i, row.key.outcome == Outcome::Pass && !row.rework);
    }
}

pub(super) fn rank(
    ds: &Dataset,
    records: &[Record<'_>],
    chosen: &[Option<usize>],
    extras: &BTreeSet<String>,
) -> Vec<V> {
    let mut signals = BTreeMap::<Rule, Signals>::new();
    let mut available = BTreeSet::new();
    for skill in &ds.skills {
        for loc in skill["locations"].as_array().into_iter().flatten() {
            let agent = text(&loc["agent"]);
            if crate::access::enabled(&ds.config, &format!("skills|{agent}"))
                && crate::suggestions::group(skill, agent) == Some("ready")
            {
                available.insert((text(&skill["slug"]), agent));
            }
        }
    }
    for (i, row) in records.iter().enumerate() {
        if !row.task.formal() {
            // Explicit tags are a weak lead, never promoted to a verdict.
            for tag in row.tags.iter().collect::<BTreeSet<_>>() {
                signals
                    .entry(Rule::Prompt(tag.clone()))
                    .or_default()
                    .tagged
                    .push(i);
            }
            continue;
        }
        roles(&mut signals, i, row, &available);
        if row.key.outcome == Outcome::Unknown && !row.rework {
            continue;
        }
        let review = &row.task.review;
        let mut topics = row.tags.iter().cloned().collect::<BTreeSet<_>>();
        if let Some(reason) = clean(text(&review["reason"]), 500) {
            topics.extend(steps(&reason));
        }
        let friction = row.key.outcome == Outcome::Fail || row.rework;
        let no_activity = !row.failed
            && !row.read
            && row.loaded.is_empty()
            && !review["expectations"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(_, e)| e["expected"] == "yes" || e["loaded"] == "yes");
        for topic in topics {
            signals
                .entry(Rule::Prompt(topic.clone()))
                .or_default()
                .mark(i, friction);
            signals
                .entry(Rule::Extract(topic))
                .or_default()
                .mark(i, !friction && no_activity);
        }
    }
    for task in extras {
        for topic in steps(task) {
            signals.entry(Rule::Prompt(topic)).or_default().extras += 1;
        }
    }
    let mut choices = signals
        .into_iter()
        .filter(|(_, s)| s.yes.len() >= 2 || s.extras >= 2 || s.tagged.len() >= 2)
        .collect::<Vec<_>>();
    // Established trigger mismatches and rework have a direct remedy. A
    // hypothesis supported only by supplemental tasks is deliberately last.
    choices.sort_by_key(|(rule, s)| {
        let priority = match rule {
            Rule::Description { .. } => 0,
            Rule::Prompt(_) if s.yes.len() >= 2 => 1,
            Rule::Combine { .. } => 2,
            Rule::Extract(_) => 3,
            Rule::Prompt(_) => 4,
        };
        (
            priority,
            Reverse(s.yes.len()),
            s.no.len(),
            Reverse(s.extras),
            Reverse(s.tagged.len()),
        )
    });
    choices
        .into_iter()
        .take(8)
        .map(|(rule, s)| candidate(rule, s, chosen))
        .collect()
}

fn candidate(rule: Rule, s: Signals, chosen: &[Option<usize>]) -> V {
    let n = s.yes.len();
    let (kind, topic, skills, title, reason, caution) = match rule {
        Rule::Description {
            agent,
            skill,
            version,
            expected,
        } => {
            let mismatch = if expected {
                "预期加载却未加载"
            } else {
                "不该加载却已加载"
            };
            let version: String = if version.is_empty() {
                "版本未记录".into()
            } else {
                version.chars().take(8).collect()
            };
            (
                "description",
                skill.clone(),
                vec![skill.clone()],
                format!("核对「{skill}」的触发描述"),
                format!("{agent} 有 {n} 个已验收任务在可见、自然触发条件下{mismatch}。{version}。"),
                "先核对正反例与可用版本，再调整触发条件。记录不能单独证明描述存在问题。",
            )
        }
        Rule::Prompt(topic) if n >= 2 => (
            "prompt",
            topic.clone(),
            vec![],
            format!("先整理「{topic}」的任务要求"),
            format!("有 {n} 个相关任务终验未通过或需要人工纠正。先写清输入、步骤和验收条件。"),
            "返工也可能与权限、工具或需求变化有关，请先核对验收记录。",
        ),
        Rule::Prompt(topic) if s.extras >= 2 => (
            "prompt",
            topic.clone(),
            vec![],
            format!("把「{topic}」整理成可复用的 Prompt"),
            format!(
                "你补充的 {} 条不同任务都提到这一步。可以先写一份模板，再用新任务验证。",
                s.extras
            ),
            "补充任务只提供步骤线索，不计入验收结果，也不能代表实际发生频率。",
        ),
        Rule::Prompt(topic) => (
            "prompt",
            topic.clone(),
            vec![],
            format!("核对「{topic}」是否适合整理成模板"),
            format!(
                "{} 个尚无正式验收的任务使用了同一标签。先核对这些任务是否有共用步骤。",
                s.tagged.len()
            ),
            "标签只能说明主题相同。补充验收依据后，再判断是否值得抽取技能。",
        ),
        Rule::Combine { agent, skills } => {
            let names = skills.into_iter().map(|(slug, _)| slug).collect::<Vec<_>>();
            let topic = names.join(" + ");
            (
                "combine",
                topic.clone(),
                names,
                format!("核对「{topic}」能否组合复用"),
                format!(
                    "{agent} 有 {n} 个终验通过的任务明确要求这些技能，并有入口读取或加载记录。"
                ),
                "共同出现不能证明执行顺序或收益。先核对职责与依赖，再安排同任务对照。",
            )
        }
        Rule::Extract(topic) => (
            "extract",
            topic.clone(),
            vec![],
            format!("看看「{topic}」能否抽成个人技能"),
            format!("{n} 个同类任务终验通过，未看到明确加载或读取入口的记录。先查本机已有能力。"),
            "日志可能缺少入口证据。确认现有技能无法覆盖时，再把稳定步骤写进独立草稿。",
        ),
    };
    let examples = |rows: &[usize]| {
        rows.iter()
            .filter_map(|&i| chosen[i])
            .take(3)
            .collect::<Vec<_>>()
    };
    json!({"kind":kind,"topic":topic,"skills":skills,"title":title,"reason":reason,"caution":caution,
            "support":n,"against":s.no.len(),"extras":s.extras,
            "tagged":s.tagged.len(),"tagExamples":examples(&s.tagged),
            "examples":examples(&s.yes),"counterexamples":examples(&s.no)})
}
