//! Match immutable trial positions across engines. Empty counters and
//! unpriced work are unknown. Workflow trials never enter controlled scores.
use super::{PROMPT, SWITCH, VERSION, comparison, lab_agent, list};
use crate::catalog::text;
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet};

fn reason(plan: &V, a: &V, b: &V) -> &'static str {
    if plan["workflow"] == true || a["workflow"] == true || b["workflow"] == true {
        return "普通工作流含全局指令和工具，单独展示";
    }
    if a["case"] != b["case"]
        || a["agent"] != b["agent"]
        || a["repeat"] != b["repeat"]
        || a["ruleHash"] != b["ruleHash"]
    {
        return "任务、条件或顺序不一致";
    }
    let kind = comparison(plan);
    let (before, after) = if kind == SWITCH {
        ("off", "on")
    } else {
        ("baseline", "candidate")
    };
    if a["mode"] != before || b["mode"] != after {
        return "对照组不完整";
    }
    if [a, b]
        .iter()
        .any(|r| !matches!(text(&r["outcome"]), "pass" | "fail" | "timeout"))
    {
        return "环境错误、取消或缺测";
    }
    if [a, b].iter().any(|r| r["isolated"] != true) {
        return "隔离未确认";
    }
    if [a, b]
        .iter()
        .any(|r| r["toolsObserved"] == true && lab_agent::text_plan(plan))
    {
        return "纯文本实验观测到工具调用";
    }
    if [
        "environment",
        "environmentId",
        "configDigest",
        "cliVersion",
        "origin",
    ]
    .iter()
    .any(|k| a[*k] != b[*k])
    {
        return "两组运行环境、配置或执行来源不同";
    }
    if a["model"] != b["model"] || a["modelActual"] != b["modelActual"] {
        return "同一端的配对模型不同";
    }
    if lab_agent::text_plan(plan) {
        if a["injected"] != (kind != SWITCH) || b["injected"] != true {
            return "未确认两组使用约定的指令";
        }
        if plan["batch"] == true
            && [a, b].iter().any(|r| {
                r["origin"] == "local" && (r["sent"] == false || !r["input"]["sha256"].is_string())
            })
        {
            return "缺少本机实际输入摘要";
        }
    } else {
        if kind == SWITCH && a["loaded"] != false {
            return "关闭组加载未知或被污染";
        }
        if kind != SWITCH && [a, b].iter().any(|r| r["loaded"] != true) {
            return "未确认两组均加载指定版本";
        }
        if plan["question"] == "selection" && !b["loaded"].is_boolean() {
            return "自然选择的加载状态未知";
        }
    }
    ""
}
fn paired_usage(pairs: &[&V], k: &str) -> V {
    let mut values = Vec::new();
    for p in pairs {
        if let (Some(a), Some(b)) = (p["off"][k].as_f64(), p["on"][k].as_f64())
            && a >= 0.
            && b >= 0.
        {
            values.push((a, b));
        }
    }
    let n = values.len();
    let sum = |side: bool| {
        (n > 0).then(|| {
            values
                .iter()
                .map(|(a, b)| if side { *b } else { *a })
                .sum::<f64>()
        })
    };
    json!({"pairs":n,"off":sum(false),"on":sum(true)})
}
fn score(pairs: &[V], agent: &V) -> V {
    let observed = pairs
        .iter()
        .filter(|p| p["agent"] == *agent)
        .collect::<Vec<_>>();
    let valid = observed
        .iter()
        .copied()
        .filter(|p| p["issue"] == "")
        .collect::<Vec<_>>();
    let mut groups = BTreeMap::<&str, Vec<&V>>::new();
    let (mut improved, mut declined, mut same, mut missing, mut invalid) = (0, 0, 0, 0, 0);
    for p in &observed {
        let a = &p["off"]["outcome"];
        let b = &p["on"]["outcome"];
        if p["issue"] != "" {
            if [a, b]
                .iter()
                .any(|s| !matches!(text(s), "pass" | "fail" | "timeout"))
            {
                missing += 1;
            } else {
                invalid += 1;
            }
            continue;
        }
        groups.entry(text(&p["case"])).or_default().push(p);
        match (a == "pass", b == "pass") {
            (true, false) => declined += 1,
            (false, true) => improved += 1,
            _ => same += 1,
        }
    }
    let rate = |arm: &str| {
        (!groups.is_empty()).then(|| {
            groups
                .values()
                .map(|g| {
                    g.iter().filter(|p| p[arm]["outcome"] == "pass").count() as f64 / g.len() as f64
                })
                .sum::<f64>()
                / groups.len() as f64
        })
    };
    let (off, on) = (rate("off"), rate("on"));
    let mut usage = json!({});
    let mut matched = json!({});
    for k in [
        "elapsedMs",
        "tokens",
        "inputTokens",
        "outputTokens",
        "cached",
        "costUsd",
    ] {
        let rows = valid.iter().flat_map(|p| [&p["off"], &p["on"]]);
        let values: Vec<_> = rows
            .filter_map(|r| r[k].as_f64().filter(|n| *n >= 0.))
            .collect();
        let total = if values.is_empty() {
            V::Null
        } else if k == "costUsd" {
            json!(values.iter().sum::<f64>())
        } else {
            json!(
                values
                    .iter()
                    .map(|v| *v as u64)
                    .fold(0u64, u64::saturating_add)
            )
        };
        usage[k] = json!({"covered":values.len(),"total":total});
        matched[k] = paired_usage(&valid, k);
    }
    let natural: Vec<_> = valid
        .iter()
        .filter_map(|p| p["on"]["loaded"].as_bool())
        .collect();
    json!({"agent":agent,"cases":groups.len(),"valid":valid.len(),"off":off,"on":on,
        "deltaPp":off.zip(on).map(|(a,b)|(b-a)*100.),"usage":usage,"matched":matched,"totalPairs":observed.len(),
        "improved":improved,"declined":declined,"same":same,"missing":missing,"invalid":invalid,
        "observedLoads":{"yes":natural.iter().filter(|n|**n).count(),"known":natural.len()}})
}

pub fn report(plan: &V, rows: &[V]) -> V {
    let mut pairs = Vec::with_capacity(rows.len().div_ceil(2));
    let mut sets = BTreeMap::<(&str, u64), Vec<usize>>::new();
    for (j, chunk) in rows.chunks(2).enumerate() {
        let left = &chunk[0];
        let right = chunk.get(1).unwrap_or(&V::Null);
        let (a, b) = if matches!(text(&left["mode"]), "off" | "baseline") {
            (left, right)
        } else {
            (right, left)
        };
        let issue = if chunk.len() != 2 {
            "缺失配对位置"
        } else {
            reason(plan, a, b)
        };
        let key = (text(&left["case"]), left["repeat"].as_u64().unwrap_or(0));
        sets.entry(key).or_default().push(j);
        pairs.push(
            json!({"agent":left["agent"],"case":left["case"],"repeat":left["repeat"],
            "off":a,"on":b,"issue":issue,"firstMode":left["mode"]}),
        );
    }
    let agents = list(&plan["agents"]);
    let required = agents.iter().map(text).collect::<BTreeSet<_>>();
    for group in sets.values() {
        let issue = {
            let present = group
                .iter()
                .map(|&i| text(&pairs[i]["agent"]))
                .collect::<BTreeSet<_>>();
            if present != required || group.len() != required.len() {
                "缺少另一端记录或位置重复"
            } else if group.iter().any(|&i| pairs[i]["issue"] != "") {
                "另一端本次无效"
            } else if group.len() > 1
                && ["environmentId", "origin", "ruleHash", "taskHash"]
                    .iter()
                    .any(|k| {
                        ["off", "on"].iter().any(|arm| {
                            group
                                .iter()
                                .any(|&i| pairs[i][*arm][*k] != pairs[group[0]][*arm][*k])
                        })
                    })
            {
                "跨端环境、来源或任务条件不一致"
            } else if group.len() > 1
                && lab_agent::text_plan(plan)
                && ["off", "on"].iter().any(|arm| {
                    group.iter().any(|&i| {
                        pairs[i][*arm]["input"]["sha256"]
                            != pairs[group[0]][*arm]["input"]["sha256"]
                    })
                })
            {
                "跨端实际输入摘要不一致"
            } else {
                ""
            }
        };
        if !issue.is_empty() {
            for &i in group {
                if pairs[i]["issue"] == "" {
                    pairs[i]["issue"] = json!(issue);
                }
            }
        }
    }
    let scores = agents.iter().map(|a| score(&pairs, a)).collect::<Vec<_>>();
    let local = !rows.is_empty() && rows.iter().all(|r| r["origin"] == "local");
    let source = if local && plan["batch"] == true && !rows.iter().any(|r| r["sent"] == true) {
        "本机队列 · 未确认完成请求"
    } else if local {
        "本机实测"
    } else if !lab_agent::text_plan(plan) || rows.iter().any(|r| r["origin"] == "external") {
        "外部导入"
    } else {
        "旧版记录 · 来源未知"
    };
    let workflow = plan["workflow"] == true;
    let question = match (
        workflow,
        comparison(plan),
        lab_agent::text_plan(plan),
        text(&plan["question"]),
    ) {
        (true, _, _, _) => "普通工作流，保留工具与全局指令，不能作为受控文本对照",
        (_, VERSION, _, _) => "相同任务与验收规则下，候选版本能否解决原问题",
        (_, PROMPT, _, _) => "相同技能与验收规则下，改写 Prompt 是否更合适",
        (_, _, true, _) => "提供指定文本指令能否帮助完成任务",
        (_, _, _, "selection") => "开放技能后是否实际选择了目标技能",
        (_, _, _, "package") => "完整包及其依赖在指定环境下是否可用",
        _ => "开启与关闭技能时的任务结果",
    };
    let models = rows
        .iter()
        .map(|r| text(&r["modelActual"]))
        .collect::<BTreeSet<_>>();
    let model_aligned = models.len() == 1 && !models.contains("");
    let comparable =
        scores.iter().all(|s| s["valid"].as_u64().unwrap_or(0) > 0) && !scores.is_empty();
    let conclusion = if workflow {
        "只列普通工作流记录"
    } else if !comparable {
        "暂无共同有效配对"
    } else if agents.len() > 1 && !model_aligned {
        "模型不同或未知，仅比较 Agent 与模型组合"
    } else if !model_aligned {
        "实际模型未知，结论仅限本次环境"
    } else {
        "仅限已测任务与模型，不作排名"
    };
    let counted = rows
        .iter()
        .filter(|r| matches!(text(&r["outcome"]), "pass" | "fail" | "timeout"))
        .count();
    json!({"plan":plan,"scores":scores,"pairs":pairs,"source":source,"question":question,"workflow":workflow,
        "modelAligned":model_aligned,"conclusion":conclusion,"positions":rows.len(),"judged":counted,
        "workflowPassed":if workflow{Some(rows.iter().filter(|r|r["outcome"]=="pass").count())}else{None}})
}
