//! Local preflight and portable paired experiments. Never execute skill code.
use crate::{catalog::fingerprint, lab_agent};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, path::Path, sync::LazyLock};

pub mod analysis;
pub mod batch;
pub mod cases;
pub mod database;
pub use batch::{Budget, budget};

const FORMAT: &str = "myskills.pairs/v1";
const VARIANTS: &str = "myskills.pairs/v2";
pub const SWITCH: &str = "switch";
pub const VERSION: &str = "version";
pub const PROMPT: &str = "prompt";
pub fn comparison(plan: &V) -> &str {
    plan["comparison"].as_str().unwrap_or(SWITCH)
}
pub fn arms(plan: &V) -> [&'static str; 2] {
    match comparison(plan) {
        VERSION => ["旧版", "候选草稿"],
        PROMPT => ["原 Prompt", "改写稿"],
        _ if plan["workflow"] == true => ["未附加指定指令", "附加指定指令"],
        _ if crate::lab_agent::text_plan(plan) => ["无技能指令", "已提供指令"],
        _ => ["关闭技能", "启用技能"],
    }
}
fn format_for(plan: &V) -> &'static str {
    if comparison(plan) == SWITCH {
        FORMAT
    } else {
        VARIANTS
    }
}
pub const GROUPS: [&str; 4] = ["自然请求", "明确点名", "相似干扰", "边界场景"];
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:sk-|gh[pousr]_|github_pat_|glpat-|xox[baprs]-)[\w-]{10,}|",
        r"\b(?:password|api[_-]?key|access[_-]?token|authorization|bearer)\s*[:= ]\s*\S+|",
        r"-----BEGIN .*PRIVATE KEY|://[^/\s]+:[^/\s]+@|[/\\](?:Users|home)[/\\][^/\\\s]+[/\\]|",
        r"\b[\w.+-]+@[\w.-]+\.[a-z]{2,}\b"
    ))
    .unwrap()
});

pub(crate) fn text<'a>(value: &'a V, limit: usize, label: &str) -> Result<&'a str> {
    let s = value.as_str().unwrap_or_default();
    ensure!(
        !s.trim().is_empty() && s.chars().count() <= limit && !s.contains('\0'),
        "{label}需填写 1 至 {limit} 个字符"
    );
    ensure!(!SECRET.is_match(s), "请移除{label}中的凭据、邮箱或个人路径");
    Ok(s.trim())
}

fn integer(v: &V, low: i64, high: i64, label: &str) -> Result<i64> {
    v.as_i64()
        .filter(|n| (low..=high).contains(n))
        .with_context(|| format!("{label}需为 {low} 至 {high} 的整数"))
}

fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

// The portable v1 format uses compact, key-sorted UTF-8 JSON.
fn digest(value: &V) -> String {
    let mut sorted = value.clone();
    sorted.sort_all_objects();
    format!("{:x}", Sha256::digest(sorted.to_string().as_bytes()))
}

fn preflight(loc: &V) -> Result<Vec<String>> {
    ensure!(
        loc["blocked"] != true && loc["broken"] != true,
        "链接失效或目标未授权"
    );
    let path = Path::new(loc["path"].as_str().context("缺少安装位置")?);
    if let Some(target) = loc["target"].as_str().filter(|t| !t.is_empty()) {
        let actual = path.canonicalize().context("无法读取安装位置")?;
        let target = Path::new(target);
        ensure!(
            actual == target || (cfg!(windows) && actual == target.canonicalize()?),
            "安装位置已变化，请重新扫描"
        );
    }
    let entry = path.join("SKILL.md");
    let meta = fs::symlink_metadata(&entry).context("无法读取 SKILL.md")?;
    ensure!(
        meta.is_file() && meta.len() <= 1_048_576,
        "需要 1 MB 以内的常规入口文件"
    );
    let contents = fs::read_to_string(&entry).context("无法读取 UTF-8 入口文件")?;
    let mut lines = contents.trim_start_matches('\u{feff}').lines();
    let mut header = vec![];
    let mut ended = false;
    if lines.next().is_some_and(|s| s.trim_end() == "---") {
        for line in lines.by_ref() {
            if line.trim_end() == "---" {
                ended = true;
                break;
            }
            header.push(line);
        }
    }
    let mut issues = vec![];
    for field in ["name", "description"] {
        if !ended
            || !header.iter().any(|line| {
                line.strip_prefix(&format!("{field}:")).is_some_and(|s| {
                    let s = s.trim();
                    !s.starts_with('#') && !matches!(s, "" | "''" | "\"\"")
                })
            })
        {
            issues.push(format!("未识别 {field} 字段"))
        }
    }
    if !ended || !lines.any(|line| !line.trim().is_empty()) {
        issues.push("未识别正文".into())
    }
    let current = fingerprint(path);
    if current.is_empty() || loc["version"] != current {
        issues.push("包指纹不完整或已变化，请重新扫描".into())
    }
    Ok(issues)
}

pub(crate) fn slots(plan: &V) -> Vec<V> {
    let kind = comparison(plan);
    let mut result = vec![];
    for (index, case) in list(&plan["cases"]).iter().enumerate() {
        let rule = digest(&case["rule"]);
        for repeat in 1..=plan["repeat"].as_u64().unwrap_or(0).min(5) {
            for agent in list(&plan["agents"]) {
                let mut order = [false, true];
                if (index as u64 + repeat).is_multiple_of(2) {
                    order.reverse();
                }
                for newer in order {
                    let mode = match (kind, newer) {
                        (SWITCH, true) => "on",
                        (SWITCH, false) => "off",
                        (_, true) => "candidate",
                        (_, false) => "baseline",
                    };
                    let version = match (kind, newer) {
                        (SWITCH, false) => &V::Null,
                        (VERSION, true) => &plan["candidateVersion"],
                        _ => &plan["version"],
                    };
                    let mut slot = json!({"agent":agent,"case":case["uid"],"mode":mode,"repeat":repeat,
                        "model":plan["model"],"environment":plan["environment"],"ruleHash":rule,
                        "version":version});
                    if plan["batch"] == true {
                        slot["index"] = json!(result.len());
                        slot["workflow"] = json!(plan["workflow"] == true);
                    }
                    if kind != SWITCH || plan["batch"] == true {
                        let key = if kind == PROMPT && newer {
                            "candidateTask"
                        } else {
                            "task"
                        };
                        slot["taskKey"] = json!(key);
                        slot["taskHash"] = json!(digest(&case[key]));
                    }
                    result.push(slot)
                }
            }
        }
    }
    result
}

fn export(plan: &V) -> V {
    let text_only = crate::lab_agent::text_plan(plan);
    let mut rows = slots(plan);
    for row in &mut rows {
        for k in ["isolated", "loaded", "outcome", "elapsedMs", "tokens"] {
            row[k] = V::Null;
        }
        row["evidence"] = json!("");
        if text_only {
            row["injected"] = V::Null;
        }
    }
    let instructions = match comparison(plan) {
        _ if plan["workflow"] == true => {
            "FreeHand 普通工作流保留工具与全局指令，不能计入受控文本对照。"
        }
        _ if text_only => {
            "本机纯文本对照。仅提供预览中的任务与对应版本的脱敏指令，关闭组不附指令。请按 taskKey 取值，未标记时使用 task。"
        }
        VERSION => {
            "只替换被测技能包。baseline 用旧版，candidate 用草稿，逐项核对 version 指纹。两组须确认实际加载。"
        }
        PROMPT => {
            "两组使用相同技能版本。baseline 用 task，candidate 用 candidateTask，按 taskKey 取值。两组须确认实际加载。"
        }
        _ => "关闭组 off 不得加载技能。启用组 on 提供指定版本。两组输入同一个 task。",
    };
    if plan["batch"] == true {
        return json!({"format":format_for(plan),"plan":plan,"digest":digest(plan),"trials":rows,
            "instructions":[instructions,"这是本机队列的冻结计划。请在应用内核对实际输入、发送预算和每项结果，不能用文件回填本机执行记录。"]});
    }
    json!({"format":format_for(plan),"plan":plan,"digest":digest(plan),"trials":rows,"instructions":[
        instructions,
        "固定规则、模型和工具，逐条重新隔离并按表中顺序运行。只向被测端提供对应任务，按 rule 独立验收。",
        if text_only { "isolated 填是否采用独立会话。loaded 保持 null，injected 填是否提供指令。" }
        else { "isolated 填是否确认一致且隔离，loaded 填是否实际加载。均用 true 或 false，未知填 null。" },
        "outcome 必填，可选 pass, fail, timeout, cancelled, environment_error, unknown。任务开始后超时按失败。",
        "evidence 提供脱敏检查证据或缺测原因。elapsedMs 和 tokens 填非负整数或 null。保留所有试验。"
    ]})
}

// Only copy known measurement fields, not commands, credentials or model responses.
fn measurement(slot: &mut V, row: &V) -> Result<()> {
    for key in [
        "cliVersion",
        "modelActual",
        "environmentId",
        "skillSet",
        "configDigest",
        "inputHash",
    ] {
        if !row[key].is_null() {
            let s = text(&row[key], if key == "skillSet" { 512 } else { 192 }, key)?;
            ensure!(
                !s.chars().any(char::is_control)
                    && crate::catalog::redact(s) == s
                    && !s.starts_with('/')
                    && !s.contains("://"),
                "{key} 含路径或敏感信息，请先脱敏"
            );
            slot[key] = json!(s);
        }
    }
    for key in [
        "elapsedMs",
        "tokens",
        "inputTokens",
        "outputTokens",
        "cached",
    ] {
        if !row[key].is_null() {
            integer(&row[key], 0, 1_000_000_000_000, key)?;
            slot[key] = row[key].clone();
        }
    }
    for key in ["costUsd", "started"] {
        if !row[key].is_null() {
            ensure!(
                row[key]
                    .as_f64()
                    .is_some_and(|n| (0.0..=1.0e12).contains(&n)),
                "请核对 {key}"
            );
            slot[key] = row[key].clone();
        }
    }
    if !row["toolsObserved"].is_null() {
        ensure!(row["toolsObserved"].is_boolean(), "请核对工具调用状态");
        slot["toolsObserved"] = row["toolsObserved"].clone();
    }
    Ok(())
}

pub(crate) fn matches_slot(slot: &V, row: &V) -> bool {
    slot.as_object().is_some_and(|fields| {
        fields
            .iter()
            .all(|(key, value)| row.get(key) == Some(value))
    })
}

fn valid_outcome(outcome: &str) -> bool {
    matches!(
        outcome,
        "pass" | "fail" | "timeout" | "cancelled" | "environment_error" | "unknown"
    )
}

fn validate(plan: &V, data: &V) -> Result<Vec<V>> {
    ensure!(
        data["format"] == format_for(plan)
            && data["plan"] == *plan
            && data["digest"] == digest(plan),
        "文件格式、实验摘要或计划与冻结快照不一致"
    );
    let mut slots = slots(plan);
    let rows = list(&data["trials"]);
    ensure!(
        !slots.is_empty() && slots.len() == rows.len(),
        "请保留全部组，缺测填 unknown 并写明原因"
    );
    for (i, (slot, row)) in slots.iter_mut().zip(rows).enumerate() {
        let n = i + 1;
        ensure!(matches_slot(slot, row), "第 {n} 项的试验条件或顺序已改变");
        let outcome = row["outcome"].as_str().unwrap_or_default();
        ensure!(valid_outcome(outcome), "请核对第 {n} 项的 outcome");
        slot["outcome"] = json!(outcome);
        slot["evidence"] = json!(text(&row["evidence"], 360, &format!("第 {n} 项证据"))?);
        for k in ["isolated", "loaded"] {
            ensure!(
                row[k].is_boolean() || row[k].is_null(),
                "第 {n} 项的 {k} 需填写 true、false 或 null"
            );
            slot[k] = row[k].clone();
        }
        if !row["workflow"].is_null() {
            ensure!(row["workflow"].is_boolean(), "请核对第 {n} 项的工作流类型");
            if row["workflow"] == true {
                // A self-declared ordinary workflow can never count as an
                // isolated run, even if a stale export also says isolated.
                slot["workflow"] = json!(true);
                slot["isolated"] = json!(false);
            }
        }
        if crate::lab_agent::text_plan(plan) {
            ensure!(
                row["loaded"].is_null() && row["injected"].is_boolean(),
                "第 {n} 项需记录指令是否注入，不能据此认定已自动加载技能"
            );
            slot["injected"] = row["injected"].clone();
        }
        measurement(slot, row)?;
        // Preserve the empty counters used by v1 and v2 report readers.
        for key in ["elapsedMs", "tokens"] {
            slot[key] = row[key].clone();
        }
        ensure!(
            outcome != "pass"
                || row["elapsedMs"].as_i64().unwrap_or_default()
                    <= plan["timeout"].as_i64().unwrap_or_default() * 1000,
            "第 {n} 项已超时，不能记为通过"
        );
    }
    Ok(slots)
}

/// Score stored trials identically on the workbench and the full report page.
pub fn report(plan: &V, rows: &[V]) -> V {
    analysis::report(plan, rows)
}

fn check_inputs(trials: &[V], inputs: &[String]) -> Result<()> {
    ensure!(
        !trials.is_empty()
            && trials.len() == inputs.len()
            && trials
                .iter()
                .zip(inputs)
                .all(|(t, s)| t["input"] == lab_agent::receipt(s)),
        "输入摘要缺失或不一致，无法原样还原。可按当前版本另建计划"
    );
    Ok(())
}

pub fn handle(action: &str, body: &V, data: &Path, skills: &[V]) -> Result<V> {
    let sid = body["id"].as_str().context("请选择技能")?;
    let skill = skills
        .iter()
        .find(|s| s["id"] == sid)
        .context("请选择已登记技能")?;
    let locations = list(&skill["locations"]);
    if action == "check" {
        let checks: Vec<_> = locations
            .iter()
            .map(|l| {
                json!({"agent":l["agent"],"version":l["version"],
            "issues":preflight(l).unwrap_or_else(|e|vec![e.to_string()])})
            })
            .collect();
        return Ok(json!({"checks":checks}));
    }
    let writing = matches!(
        action,
        "save" | "freeze" | "plan" | "repeat" | "forgetInputs"
    ) || action == "import" && body["confirm"] == true;
    let mut db = if writing {
        database::write(data, action == "save" && body["uid"].is_null())?
    } else if let Some(db) = database::read(data, std::time::Duration::from_millis(80))? {
        db
    } else if action == "status" {
        return Ok(json!({"cases":[],"plans":[]}));
    } else {
        bail!("未找到本机实验库，请先保存用例");
    };
    let tx = if writing {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        database::upgrade(&tx)?;
        tx
    } else {
        db.transaction()?
    };
    let get = |kind: &str| -> Result<(V, Option<String>)> {
        let uid = text(&body["uid"], 32, "编号")?;
        let (raw, results): (String, Option<String>) = tx
            .query_row(
                "SELECT value,trials FROM lab WHERE uid=? AND skill=? AND kind=?",
                params![uid, sid, kind],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .context("记录不存在，请刷新后重试")?;
        Ok((database::record(&raw, uid, kind)?, results))
    };
    let items = |kind: &str| -> Result<Vec<V>> {
        let mut q = tx.prepare(
            "SELECT value,trials IS NOT NULL,uid FROM lab WHERE skill=? AND kind=? ORDER BY rowid DESC",
        )?;
        let mut rows = q.query(params![sid, kind])?;
        let mut out = vec![];
        while let Some(row) = rows.next()? {
            let mut item =
                database::record(&row.get::<_, String>(0)?, &row.get::<_, String>(2)?, kind)?;
            if kind == "plan" {
                item["done"] = json!(row.get::<_, bool>(1)?);
                item["count"] = json!(list(&item["cases"]).len());
                item.as_object_mut()
                    .context("实验记录异常")?
                    .remove("cases");
            }
            out.push(item);
        }
        Ok(out)
    };
    let new_uid = || {
        tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| {
            row.get::<_, String>(0)
        })
    };
    let result = match action {
        "status" => json!({"cases":items("case")?,"plans":items("plan")?}),
        "save" | "freeze" => {
            let mut item = if body["uid"].is_string() {
                let (old, _) = get("case")?;
                ensure!(
                    old["frozen"] == false && old["rev"] == body["rev"],
                    "用例已冻结或已更新，请复制编辑"
                );
                old
            } else {
                ensure!(action == "save", "请选择待冻结的草稿");
                let mut value = json!({"uid":new_uid()?,"rev":0,"frozen":false});
                if body["sid"].as_str().is_some_and(|s| !s.is_empty()) {
                    value["sid"] = json!(text(&body["sid"], 256, "会话标识")?);
                    value["agent"] = json!(text(&body["a"], 80, "来源")?);
                    value["round"] = json!(integer(&body["round"], 1, 1_000_000, "轮次")?);
                }
                value
            };
            if action == "save" {
                let group = body["group"].as_str().unwrap_or(GROUPS[0]);
                ensure!(GROUPS.contains(&group), "未知用例类型");
                item["group"] = json!(group);
                for (key, limit, label) in [
                    ("name", 80, "用例名"),
                    ("task", 2000, "任务"),
                    ("rule", 1000, "验收条件"),
                ] {
                    item[key] = json!(text(&body[key], limit, label)?);
                }
                if body["candidateTask"]
                    .as_str()
                    .is_some_and(|t| !t.trim().is_empty())
                {
                    let task = text(&body["candidateTask"], 2000, "改写稿")?;
                    ensure!(item["task"] != task, "改写稿与原任务相同");
                    item["candidateTask"] = json!(task);
                } else if let Some(obj) = item.as_object_mut() {
                    obj.remove("candidateTask");
                }
            } else {
                ensure!(body["reviewed"] == true, "请确认内容已脱敏");
                item["frozen"] = json!(true);
            }
            let revision = item["rev"]
                .as_i64()
                .and_then(|n| n.checked_add(1))
                .context("用例版本号异常")?;
            item["rev"] = json!(revision);
            let query = if body["uid"].is_string() {
                "UPDATE lab SET value=?3 WHERE uid=?1 AND skill=?2 AND kind='case' AND trials IS NULL"
            } else {
                "INSERT INTO lab(uid,skill,kind,value) VALUES(?1,?2,'case',?3)"
            };
            ensure!(
                tx.execute(query, params![item["uid"].as_str(), sid, item.to_string()])? == 1,
                "用例已变化，请刷新后重试"
            );
            json!({"case":item})
        }
        "plan" => {
            let question = body["question"].as_str().unwrap_or_default();
            let workflow = body["workflow"] == true;
            ensure!(
                body["question"].is_null()
                    || matches!(
                        question,
                        "selection" | "package" | "instruction" | "version" | "prompt" | "workflow"
                    ),
                "请选择实验问题"
            );
            let kind = match question {
                VERSION | PROMPT if body["comparison"].is_null() => question,
                _ => comparison(body),
            };
            ensure!(matches!(kind, SWITCH | VERSION | PROMPT), "未知对照方式");
            ensure!(
                match question {
                    VERSION | PROMPT => kind == question,
                    "selection" | "package" | "instruction" => kind == SWITCH && !workflow,
                    "workflow" => workflow,
                    _ => true,
                },
                "所选实验问题与对照方式不一致"
            );
            let ids = list(&body["cases"]);
            ensure!((1..=40).contains(&ids.len()), "请选 1 至 40 个用例");
            let pool = items("case")?;
            let mut selected = HashSet::new();
            let mut cases = vec![];
            for id in ids {
                ensure!(selected.insert(id), "用例不能重复");
                let c = pool
                    .iter()
                    .find(|c| c["uid"] == *id && c["frozen"] == true)
                    .context("仅可使用冻结用例")?;
                let mut case = json!({"uid":id,"name":c["name"],"task":c["task"],"rule":c["rule"],"group":c["group"]});
                if kind == PROMPT {
                    let alt = text(&c["candidateTask"], 2000, "已冻结的改写稿")?;
                    ensure!(c["task"] != alt, "改写稿与原任务相同");
                    case["candidateTask"] = json!(alt);
                }
                cases.push(case);
            }
            cases::assign(&mut cases, kind, body.get("caseRoles"))?;
            let agents: Vec<_> = list(&body["agents"])
                .iter()
                .map(|a| text(a, 64, "Agent"))
                .collect::<Result<_>>()?;
            ensure!(
                (1..=2).contains(&agents.len())
                    && (agents.len() == 1 || agents[0].to_lowercase() != agents[1].to_lowercase()),
                "请选择一至两个不同的 Agent"
            );
            ensure!(
                locations
                    .iter()
                    .any(|l| l["version"] == body["version"]
                        && preflight(l).is_ok_and(|v| v.is_empty())),
                "当前版本未通过静态检查，请核对入口与包指纹"
            );
            let uid = new_uid()?;
            let mut plan = json!({"uid":uid,"created":chrono::Utc::now().timestamp(),"skill":skill["slug"],"version":body["version"],
                "name":text(&body["name"],80,"实验名")?,"agents":agents,"cases":cases,"model":text(&body["model"],96,"模型配置")?,
                "environment":text(&body["environment"],200,"隔离环境")?,"repeat":integer(&body["repeat"],1,5,"重复次数")?,
                "timeout":integer(&body["timeout"],1,3600,"单次超时")?});
            if kind != SWITCH {
                plan["comparison"] = json!(kind);
            }
            if !question.is_empty() {
                plan["question"] = json!(question);
            }
            if plan["model"] == lab_agent::MODEL && plan["environment"] == lab_agent::ENVIRONMENT {
                ensure!(
                    !matches!(question, "selection" | "package"),
                    "自然选择和整包实验需使用外部执行，不能用指令注入代替"
                );
                if workflow {
                    ensure!(
                        agents == ["FreeHand"],
                        "普通工作流只能单独选择 FreeHand，不能混入受控实验"
                    );
                    plan["workflow"] = json!(true);
                    plan["environment"] = json!(lab_agent::WORKFLOW);
                    plan["question"] = json!("workflow");
                } else {
                    ensure!(
                        agents.iter().all(|a| matches!(*a, "Codex" | "Pi")),
                        "本机隔离对照仅支持 Codex 或 Pi。FreeHand 需要单独确认普通工作流"
                    );
                }
                plan["execution"] = json!("text");
                plan["recipe"] = json!(lab_agent::RECIPE);
                if body["batch"] == true
                    || workflow
                    || cases.len() > 1
                    || agents.len() > 1
                    || plan["repeat"] != 1
                {
                    plan["batch"] = json!(true);
                    plan["slotCount"] = json!(
                        budget(
                            cases.len(),
                            agents.len(),
                            plan["repeat"].as_u64().unwrap() as usize,
                            0
                        )
                        .total
                    );
                    if plan["question"].is_null() {
                        plan["question"] = json!(if kind == SWITCH { "instruction" } else { kind });
                    }
                }
            } else {
                ensure!(
                    body["batch"] != true && !workflow,
                    "请使用本机实验的模型和环境预设，外部执行不进入本机队列"
                );
            }
            if let Some(limit) = body.get("batchLimit") {
                ensure!(plan["batch"] == true, "仅本机批量实验可以设置请求上限");
                batch::validate_limit(limit, plan["slotCount"].as_u64().unwrap_or(0))?;
                plan["batchLimit"] = limit.clone();
            }
            if kind == VERSION {
                let candidate = skills
                    .iter()
                    .find(|s| s["id"] == body["candidateId"])
                    .context("请先选择同名技能的候选草稿")?;
                ensure!(
                    candidate["slug"] == skill["slug"]
                        && candidate["version"] != plan["version"]
                        && candidate["version"] == body["candidateVersion"]
                        && list(&candidate["locations"])
                            .iter()
                            .any(|l| l["scope"] == "草稿"
                                && l["version"] == candidate["version"]
                                && preflight(l).is_ok_and(|v| v.is_empty())),
                    "请选择已通过检查、内容不同的同名草稿"
                );
                plan["candidateVersion"] = candidate["version"].clone();
                plan["candidateId"] = candidate["id"].clone();
            }
            tx.execute(
                "INSERT INTO lab(uid,skill,kind,value) VALUES(?,?,'plan',?)",
                params![uid, sid, plan.to_string()],
            )?;
            json!({"plan":plan})
        }
        "inputs" | "forgetInputs" | "repeat" => {
            let (mut plan, raw) = get("plan")?;
            let uid = text(&body["uid"], 32, "编号")?;
            let trials = database::trials(&raw.context("请先完成本次实验")?, &plan)?;
            if action == "forgetInputs" {
                tx.execute("DELETE FROM lab_inputs WHERE uid=?", [uid])?;
                json!({"removed":true})
            } else if action == "inputs" {
                ensure!(
                    lab_agent::text_plan(&plan),
                    "外部导入只记录冻结条件，未核验实际输入"
                );
                ensure!(
                    trials
                        .iter()
                        .any(|t| t["input"]["recipe"] == lab_agent::RECIPE),
                    "本次没有可核验的实际输入摘要，无法还原原文"
                );
                let stored: Option<String> = if database::has_inputs(&tx)? {
                    tx.query_row("SELECT inputs FROM lab_inputs WHERE uid=?", [uid], |r| {
                        r.get(0)
                    })
                    .optional()?
                } else {
                    None
                };
                let inputs: Vec<String> = match &stored {
                    Some(raw) => serde_json::from_str(raw)?,
                    None => lab_agent::build_many(&plan, &trials, skills, sid)?,
                };
                if plan["batch"] == true {
                    // Keep the original indices, but never present a skipped
                    // or uncertain send as an observed model input.
                    let mut verified = Vec::with_capacity(inputs.len());
                    for (index, (t, input)) in trials.iter().zip(inputs).enumerate() {
                        ensure!(t["index"] == index, "执行顺序与报告不一致");
                        if t["sent"] == true {
                            ensure!(
                                t["input"] == lab_agent::receipt(&input),
                                "第 {} 项实际输入摘要不符",
                                index + 1
                            );
                            verified.push(Some(input));
                        } else {
                            verified.push(None);
                        }
                    }
                    json!({"stored":false,"inputs":verified})
                } else {
                    check_inputs(&trials, &inputs)?;
                    json!({"stored":stored.is_some(),"inputs":inputs})
                }
            } else {
                ensure!(
                    skill["slug"] == plan["skill"]
                        && locations.iter().any(|l| l["version"] == plan["version"]
                            && preflight(l).is_ok_and(|v| v.is_empty())),
                    "原计划的基线版本缺失或已变化，请按当前版本另建计划"
                );
                if comparison(&plan) == VERSION {
                    ensure!(
                        skills.iter().any(|s| s["slug"] == plan["skill"]
                            && s["version"] == plan["candidateVersion"]
                            && (plan["candidateId"].is_null() || s["id"] == plan["candidateId"])
                            && list(&s["locations"]).iter().any(|l| l["scope"] == "草稿"
                                && l["version"] == plan["candidateVersion"]
                                && preflight(l).is_ok_and(|v| v.is_empty()))),
                        "原候选草稿已变化或移除，请按当前版本另建计划"
                    );
                }
                if lab_agent::text_plan(&plan) {
                    ensure!(
                        plan["batch"] != true || trials.iter().all(|r| r["sent"] == true),
                        "存在未发送或发送结果不明的位置，不能原样复测，请另建计划"
                    );
                    let inputs = lab_agent::build_many(&plan, &trials, skills, sid)?;
                    check_inputs(&trials, &inputs)?;
                    plan["replayInputs"] =
                        json!(trials.iter().map(|t| &t["input"]).collect::<Vec<_>>());
                }
                let next = new_uid()?;
                plan["repeatOf"] = json!(uid);
                plan["uid"] = json!(next);
                plan["created"] = json!(chrono::Utc::now().timestamp());
                tx.execute(
                    "INSERT INTO lab(uid,skill,kind,value) VALUES(?,?,'plan',?)",
                    params![next, sid, plan.to_string()],
                )?;
                json!({"plan":plan})
            }
        }
        "export" | "report" | "import" => {
            let (plan, raw) = get("plan")?;
            if action == "export" {
                export(&plan)
            } else {
                let previous = raw
                    .as_deref()
                    .map(|raw| database::trials(raw, &plan))
                    .transpose()?;
                let trials = if action == "import" {
                    ensure!(
                        plan["batch"] != true,
                        "本机实验队列只接受逐项核验，外部结果请另建导入计划"
                    );
                    let mut trials = validate(&plan, &body["data"])?;
                    // The desktop session supplies the actual preview separately. An
                    // imported document cannot identify itself as an in-app run.
                    if let Some(inputs) = body["localInputs"].as_array() {
                        ensure!(lab_agent::text_plan(&plan), "仅本机文本对照可关联输入");
                        let inputs: [String; 2] = serde_json::from_value(json!(inputs))?;
                        for (t, raw) in trials.iter_mut().zip(list(&body["data"]["trials"])) {
                            t["origin"] = json!("local");
                            t["input"] = raw["input"].clone();
                        }
                        check_inputs(&trials, &inputs)?;
                    } else if previous.is_none()
                        || previous
                            .as_ref()
                            .is_some_and(|p| p.iter().any(|r| r["origin"].is_string()))
                    {
                        for t in &mut trials {
                            t["origin"] = json!("external");
                        }
                    }
                    ensure!(
                        previous.as_ref().is_none_or(|old| old == &trials),
                        "该报告已入库，请新建复测计划"
                    );
                    if body["confirm"] == true && previous.is_none() {
                        if body["retainInputs"] == true && body["localInputs"].is_array() {
                            tx.execute(
                                "INSERT INTO lab_inputs(uid,inputs) VALUES(?,?)",
                                params![plan["uid"].as_str(), body["localInputs"].to_string()],
                            )?;
                        }
                        tx.execute(
                            "UPDATE lab SET trials=? WHERE uid=?",
                            params![serde_json::to_string(&trials)?, plan["uid"].as_str()],
                        )?;
                    }
                    trials
                } else {
                    previous.context("暂无已保存报告")?
                };
                report(&plan, &trials)
            }
        }
        _ => bail!("未知实验操作"),
    };
    tx.commit()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_digest_and_legacy_draft() -> Result<()> {
        // Existing v1 files must remain importable.
        assert_eq!(
            digest(&json!({"b":"复测\nA","a":["name",true,null,2]})),
            "415b60daca81394893dacbfb3140d40f5780f6f468e91f361edcea7466fc07e7"
        );
        let dir = tempfile::tempdir()?;
        let db = Connection::open(dir.path().join("lab.sqlite3"))?;
        db.execute_batch("CREATE TABLE lab(uid TEXT PRIMARY KEY, skill TEXT, kind TEXT, value TEXT, trials TEXT)")?;
        db.execute("INSERT INTO lab VALUES('draft','s','case',?,NULL)",[r#"{"frozen":false,"group":"自然请求","name":"恢复","rev":1,"rule":"齐全","task":"核对","uid":"draft"}"#])?;
        let skills = [json!({"id":"s"})];
        let frozen = handle(
            "freeze",
            &json!({"id":"s","uid":"draft","rev":1,"reviewed":true}),
            dir.path(),
            &skills,
        )?;
        assert_eq!(frozen["case"]["rev"], 2);
        assert_eq!(frozen["case"]["name"], "恢复");
        assert!(
            handle(
                "save",
                &json!({"id":"s","uid":"draft","rev":1}),
                dir.path(),
                &skills
            )
            .is_err()
        );
        assert!(text(&json!("C:\\Users\\test\\file"), 128, "路径").is_err());
        Ok(())
    }

    #[test]
    fn paired_results_are_immutable_and_share_valid_repetitions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("sample");
        fs::create_dir(&root)?;
        let entry = root.join("SKILL.md");
        fs::write(
            &entry,
            "---\r\nname: sample\r\ndescription: Check counts\r\n---\r\nVerify output.",
        )?;
        let version = fingerprint(&root);
        let skills = [
            json!({"id":"s","slug":"sample","locations":[{"agent":"A","version":version,"path":root}]}),
        ];
        let call = |a: &str, mut b: V| {
            b["id"] = json!("s");
            handle(a, &b, dir.path(), &skills)
        };
        assert_eq!(call("check", json!({}))?["checks"][0]["issues"], json!([]));
        let mut ids = vec![];
        for name in ["first", "second"] {
            let c = call(
                "save",
                json!({"name":name,"task":"copy input","rule":"equal","sid":"private-session","a":"A","round":2}),
            )?;
            let uid = &c["case"]["uid"];
            call("freeze", json!({"uid":uid,"rev":1,"reviewed":true}))?;
            ids.push(uid.clone());
        }
        let args = json!({"cases":ids,"version":version,"model":"model","name":"paired","environment":"private","agents":["A","B"],"repeat":2,"timeout":30});
        let plan = call("plan", args.clone())?;
        let uid = &plan["plan"]["uid"];
        let mut data = call("export", json!({"uid":uid}))?;
        assert!(!data.to_string().contains("private-session"));
        assert_eq!(list(&data["trials"]).len(), 16);
        for r in data["trials"].as_array_mut().unwrap() {
            let on = r["mode"] == "on";
            r["outcome"] = json!(if on { "pass" } else { "fail" });
            r["loaded"] = json!(on);
            r["isolated"] = json!(true);
            r["evidence"] = json!("Checked output");
            r["elapsedMs"] = json!(500);
        }
        data["trials"][0]["loaded"] = json!(true);
        data["trials"][4]["outcome"] = json!("timeout");
        let report = call("import", json!({"uid":uid,"data":data}))?;
        assert_eq!(call("status", json!({}))?["plans"][0]["done"], false);
        assert_eq!(report["scores"][0]["valid"], 3);
        assert_eq!(report["scores"][0]["on"], 0.5);
        assert_eq!(report["scores"][1]["on"], 1.);
        assert!(report["scores"][1]["usage"]["tokens"]["total"].is_null());
        assert_eq!(report["scores"][0]["usage"]["elapsedMs"]["total"], 3000);
        call("import", json!({"uid":uid,"data":data,"confirm":true}))?;
        assert_eq!(report, call("report", json!({"uid":uid}))?);
        data["trials"][1]["outcome"] = json!("fail");
        assert!(call("import", json!({"uid":uid,"data":data,"confirm":true})).is_err());
        data["trials"][0]["model"] = json!("alternative");
        assert!(validate(&plan["plan"], &data).is_err());
        fs::write(&entry, "changed")?;
        assert!(call("plan", args).is_err());
        Ok(())
    }

    #[test]
    fn version_and_prompt_pairs_validate_each_arm_and_source() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut skills = Vec::new();
        for (id, scope) in [("base", "个人"), ("draft", "草稿")] {
            let root = dir.path().join(id);
            fs::create_dir(&root)?;
            fs::write(
                root.join("SKILL.md"),
                format!("---\nname: merge\ndescription: check\n---\nRun {id}."),
            )?;
            let version = fingerprint(&root);
            skills.push(json!({"id":id,"slug":"merge","version":version,"locations":[{"agent":scope,"scope":scope,"version":version,"path":root}]}));
        }
        let call = |action: &str, mut input: V| {
            input["id"] = json!("base");
            handle(action, &input, dir.path(), &skills)
        };
        let mut item = json!({"name":"task","task":"Count rows","rule":"Twelve rows","candidateTask":"Count rows"});
        assert!(call("save", item.clone()).is_err());
        item["candidateTask"] = json!("Don't send /Users/user/file");
        assert!(call("save", item.clone()).is_err());
        item["candidateTask"] = json!("Count all rows, including the header");
        let uid = call("save", item)?["case"]["uid"].clone();
        call("freeze", json!({"uid":uid,"rev":1,"reviewed":true}))?;
        let mut params = json!({"cases":[uid],"version":skills[0]["version"],"model":"fixed","name":"check","environment":"offline","agents":["A"],"repeat":2,"timeout":45});
        let legacy = call("plan", params.clone())?;
        let data = call("export", json!({"uid":legacy["plan"]["uid"]}))?;
        assert_eq!(data["format"], FORMAT);
        assert!(data["plan"]["cases"][0].get("candidateTask").is_none());
        for kind in [PROMPT, VERSION] {
            params["comparison"] = json!(kind);
            if kind == VERSION {
                assert!(call("plan", params.clone()).is_err());
                params["candidateId"] = json!("draft");
                params["candidateVersion"] = skills[1]["version"].clone();
            }
            let plan = call("plan", params.clone())?["plan"].clone();
            let id = &plan["uid"];
            let mut data = call("export", json!({"uid":id}))?;
            assert_eq!(data["format"], VARIANTS);
            let t = &data["trials"];
            assert_eq!(t[0]["mode"], "baseline");
            assert_eq!(t[2]["mode"], "candidate");
            assert_eq!(t[0]["taskHash"] == t[1]["taskHash"], kind == VERSION);
            assert_eq!(t[0]["version"] == t[1]["version"], kind == PROMPT);
            for row in data["trials"].as_array_mut().unwrap() {
                row["loaded"] = json!(true);
                row["isolated"] = json!(true);
                row["outcome"] = json!(if row["mode"] == "candidate" {
                    "pass"
                } else {
                    "fail"
                });
                row["evidence"] = json!("Row count checked");
            }
            let mut tampered = data.clone();
            tampered["trials"][0]["taskKey"] = json!("candidateTask");
            assert!(validate(&plan, &tampered).is_err());
            tampered = data.clone();
            tampered["trials"][0]["version"] = V::Null;
            assert!(validate(&plan, &tampered).is_err());
            data["trials"][1]["loaded"] = V::Null;
            let report = call("import", json!({"uid":id,"data":data,"confirm":true}))?;
            assert_eq!(report["scores"][0]["valid"], 1);
            assert_eq!(report["scores"][0]["off"], 0.);
            assert_eq!(report["scores"][0]["on"], 1.);
            assert_eq!(call("report", json!({"uid":id}))?, report);
        }
        fs::write(dir.path().join("draft/SKILL.md"), "mutated")?;
        assert!(call("plan", params).is_err());
        Ok(())
    }
}
