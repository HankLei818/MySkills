//! Only explicitly reported identifiers and numerical counters may leave this
//! parser. Ignore streamed deltas, provider diagnostics and untrusted prose.
use super::*;
use crate::catalog::text;
use serde_json::json;

pub(super) fn cli_version(kind: Kind, output: &str) -> Option<String> {
    let mut parts = output.split_whitespace();
    let head = parts.next()?;
    let number = if let Some(next) = parts.next() {
        if parts.next().is_some()
            || !(head.eq_ignore_ascii_case(kind.name())
                || kind == Kind::Codex && head.eq_ignore_ascii_case("codex-cli"))
        {
            return None;
        }
        next
    } else {
        head
    };
    let number = number.strip_prefix('v').unwrap_or(number);
    static VERSION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[0-9]{1,6}(?:\.[0-9]{1,8}){1,3}(?:-(?:alpha|beta|rc|dev|canary|nightly)(?:\.?[0-9]{1,10}(?:\.[0-9]{1,10}){0,3})?)?$").unwrap()
    });
    VERSION.is_match(number).then(|| number.to_owned())
}

fn model(value: &V) -> Option<&str> {
    let s = value.as_str()?.trim();
    if s.is_empty()
        || s.len() > 96
        || !s.as_bytes()[0].is_ascii_alphanumeric()
        || !s
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.:+".contains(&c))
        || crate::catalog::redact(s) != s
        || s.to_ascii_lowercase().starts_with("sk-")
    {
        return None;
    }
    Some(s)
}

fn reading(kind: Kind, model_name: Option<&str>, usage: &V, observed: bool) -> V {
    let n = |key: &str| usage[key].as_u64().filter(|n| *n <= 1_000_000_000_000);
    let pi = kind == Kind::Pi;
    let cached = if pi {
        n("cacheRead")
    } else {
        n("cached_input_tokens").or_else(|| n("cached_tokens"))
    };
    let input = if pi {
        n("input")
            .zip(cached)
            .zip(n("cacheWrite"))
            .map(|((i, r), w)| i + r + w)
    } else {
        n("input_tokens")
    };
    let output = n(if pi { "output" } else { "output_tokens" });
    let tokens = n(if pi { "totalTokens" } else { "total_tokens" })
        .or_else(|| input.zip(output).map(|(a, b)| a + b));
    let cost = usage["cost_usd"]
        .as_f64()
        .or_else(|| usage["costUsd"].as_f64())
        .or_else(|| {
            // Pi also reports catalog estimates. Only its explicit billing
            // marker distinguishes a provider charge from an estimate.
            if pi && usage["cost"]["totalFromProvider"] == true {
                usage["cost"]["total"].as_f64()
            } else {
                None
            }
        })
        .filter(|x| x.is_finite() && *x >= 0.);
    json!({"modelActual":model_name,"tokens":tokens,"inputTokens":input,"outputTokens":output,
        "cached":cached,"costUsd":cost,"toolsObserved":observed || n("tool_calls").is_some_and(|n|n>0)})
}

fn pi(raw: &str) -> Result<(String, V)> {
    let mut assistant = V::Null;
    let mut complete = false;
    for line in raw.lines().filter(|s| !s.trim().is_empty()) {
        let event: V = serde_json::from_str(line)
            .map_err(|_| anyhow::anyhow!("无法解析 Pi 事件，请检查命令行版本"))?;
        let kind = text(&event["type"]);
        ensure!(
            !kind.starts_with("tool_execution_")
                && !text(&event["assistantMessageEvent"]["type"]).starts_with("toolcall_"),
            "检测到工具调用，结果已丢弃"
        );
        let messages = if kind == "agent_end" {
            complete = true;
            event["messages"].as_array().map_or(&[][..], Vec::as_slice)
        } else if matches!(kind, "message_start" | "message_end" | "turn_end") {
            complete = false;
            std::slice::from_ref(&event["message"])
        } else {
            if kind == "agent_start" {
                complete = false;
                assistant = V::Null;
            }
            continue;
        };
        for msg in messages {
            ensure!(
                msg["role"] != "toolResult"
                    && !msg["content"]
                        .as_array()
                        .is_some_and(|items| items.iter().any(|c| c["type"] == "toolCall")),
                "检测到工具调用，结果已丢弃"
            );
            if msg["role"] != "assistant" || kind == "message_start" {
                continue;
            }
            match text(&msg["stopReason"]) {
                "stop" => assistant = msg.clone(),
                "error" => {
                    check_diagnostic("Pi", text(&msg["errorMessage"]))?;
                    return Err(ConnectionFailure::Transport)
                        .context("Pi 未完成请求，请检查登录和模型");
                }
                "length" => bail!("Pi 答复不完整，已达到输出限制"),
                "aborted" => bail!("Pi 已取消本次调用"),
                _ => {
                    return Err(ConnectionFailure::Transport)
                        .context("Pi 未返回完整答复，请检查登录和模型");
                }
            }
        }
    }
    let answer = assistant["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["type"] == "text")
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let answer = answer.trim();
    ensure!(
        complete && !answer.is_empty(),
        "Pi 没有返回完整答复，请检查本机登录和模型"
    );
    ensure!(answer.len() <= 65536, "答复过长，请缩小范围重试");
    Ok((
        answer.to_owned(),
        reading(
            Kind::Pi,
            model(&assistant["model"]),
            &assistant["usage"],
            false,
        ),
    ))
}

pub(super) fn parse(kind: Kind, raw: &str) -> Result<(String, V)> {
    if kind == Kind::Pi {
        return pi(raw);
    }
    let answer = extract(kind, raw)?;
    let mut selected = None;
    let mut stats = V::Null;
    let mut tools = false;
    for line in raw.lines().filter(|s| !s.trim().is_empty()) {
        let event: V =
            serde_json::from_str(line).map_err(|_| anyhow::anyhow!("无法解析 Agent 事件"))?;
        match (kind, text(&event["type"])) {
            (Kind::FreeHand, "tool_start" | "tool_end" | "tool_call") => tools = true,
            (Kind::FreeHand, "result") => {
                selected = model(&event["model"]).map(str::to_owned);
                stats = event["usage"].clone();
            }
            (Kind::Codex, "thread.started" | "turn.started" | "turn.completed") => {
                if let Some(m) = model(&event["model"]) {
                    selected = Some(m.to_owned());
                }
                if event["type"] == "turn.completed" {
                    stats = event["usage"].clone();
                }
            }
            _ => {}
        }
    }
    Ok((answer, reading(kind, selected.as_deref(), &stats, tools)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_cli_versions_allow_numeric_prerelease_components_only() {
        for (kind, raw, value) in [
            (
                Kind::Codex,
                "codex-cli 0.180.0-alpha.5.1",
                "0.180.0-alpha.5.1",
            ),
            (Kind::FreeHand, "freehand 0.1.6", "0.1.6"),
            (Kind::Pi, "1.10.0", "1.10.0"),
        ] {
            assert_eq!(cli_version(kind, raw).as_deref(), Some(value));
        }
        for bad in [
            "codex-cli 1.2.3-secret",
            "codex-cli 1.2.3-alpha.5.name",
            "freehand 1.0.0",
            "1.0.0 token",
        ] {
            assert!(cli_version(Kind::Codex, bad).is_none());
        }
    }
}
