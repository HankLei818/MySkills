//! Attribute only directly supported facts to an event. Selection hints stay
//! in memory for the turn; neither message text nor arbitrary metadata is kept.
use super::{Record, Value, array, json, slug, text};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn elapsed(start: Option<f64>, end: Option<f64>) -> Option<u64> {
    let ms = (end? - start?) * 1000.;
    (ms.is_finite() && ms >= 0. && ms < u64::MAX as f64).then(|| ms.round() as u64)
}

fn version(meta: &Value) -> Option<&str> {
    static RELEASE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:v?[0-9]+(?:\.[0-9]+){1,3}(?:[-+][A-Za-z0-9.-]{1,32})?|[a-fA-F0-9]{7,64})$")
            .unwrap()
    });
    [
        "skillVersion",
        "skill_version",
        "skillFingerprint",
        "skill_fingerprint",
    ]
    .into_iter()
    .filter_map(|key| meta[key].as_str())
    .find(|v| RELEASE.is_match(v) && crate::catalog::redact(v) == *v)
}

impl Record {
    pub(super) fn begin(&mut self) {
        self.turns += 1;
        self.named.clear();
    }
    pub(super) fn clear_inherited(&mut self) {
        self.events.clear();
        self.pending.clear();
        self.seen.clear();
        self.turns = 0;
        self.usage = Default::default();
        self.named.clear();
        self.model.clear();
        self.last = None;
    }

    pub(super) fn selection_parts(&mut self, content: &Value) {
        self.selection(text(content));
        for block in array(content).iter().filter(|b| b["type"] == "text") {
            self.selection(text(&block["text"]));
        }
    }

    pub(super) fn selection(&mut self, input: &str) {
        // Only match leading invocation syntax, never a name mentioned in
        // prose, a shell example or an arbitrary path in a tool response.
        let input = input.trim_start();
        let name = if let Some(argument) = input.strip_prefix('$') {
            argument.split_whitespace().next()
        } else if let Some(command) = input.strip_prefix("<command-name>/") {
            command.split_once("</command-name>").map(|(name, _)| name)
        } else if let Some(markdown) = input.strip_prefix("[$") {
            markdown.split_once("](").and_then(|(name, rest)| {
                let (path, _) = rest.split_once(')')?;
                (super::path_skill(path) == Some(name)).then_some(name)
            })
        } else {
            None
        };
        if let Some(name) = name.filter(|s| slug(s)) {
            self.named.insert(name.to_owned());
        }
    }

    pub(super) fn event(&mut self, name: &str, kind: &str, time: Option<f64>, meta: &Value) {
        let (trigger, trigger_source) = match text(&meta["trigger"]) {
            "named" | "user_named" => ("named", Some("runtime")),
            "natural" | "automatic" => ("natural", Some("runtime")),
            _ if self.named.contains(name) => ("named", Some("user_command")),
            _ => ("unknown", None),
        };
        let model = meta["model"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or(&self.model);
        let source = match kind {
            "loaded" => "injection",
            "requested" => "native_tool",
            _ => "entry_read",
        };
        let version = if kind == "loaded" {
            version(meta)
        } else {
            None
        };
        self.events.push(json!({
            "turn":self.turns.max(1),"skill":name,"kind":kind,"time":time,
            "line":self.line,"resultLine":null,"failed":null,
            "model": if model.is_empty(){None}else{Some(crate::catalog::redact(&model.chars().take(96).collect::<String>()))},
            "source":source,"trigger":trigger,"triggerSource":trigger_source,"version":version,
            "versionSource":version.map(|_|"injection"),
            "elapsedMs":null,"recoveredByLine":null
        }));
    }

    pub(super) fn result(
        &mut self,
        id: &str,
        success: Option<bool>,
        time: Option<f64>,
        meta: &Value,
    ) {
        let Some(matches) = self.pending.remove(id) else {
            return;
        };
        let single = matches.len() == 1;
        for (idx, native) in matches {
            let event = &mut self.events[idx];
            event["resultLine"] = json!(self.line);
            if single {
                event["elapsedMs"] = json!(elapsed(event["time"].as_f64(), time));
            }
            match success {
                Some(true) => {
                    event["kind"] = json!(if native { "loaded" } else { "read" });
                    if single && let Some(v) = version(meta) {
                        event["version"] = json!(v);
                        event["versionSource"] = json!("receipt");
                    }
                }
                Some(false) => {
                    event["kind"] = json!("requested");
                    event["failed"] = json!(true);
                }
                None => (),
            }
        }
    }
}

/// A call which was already in flight when the failure arrived is not a retry.
/// A later read/load shows recovery of access, not acceptance of the delivery.
pub(super) fn recovery(events: &mut [Value]) {
    let mut failed = std::collections::HashMap::<String, Vec<usize>>::new();
    for i in 0..events.len() {
        let event = &events[i];
        let name = text(&event["skill"]);
        if event["failed"] == true {
            failed.entry(name.to_owned()).or_default().push(i);
        } else if matches!(text(&event["kind"]), "loaded" | "read")
            && let Some(previous) = failed.get_mut(name)
        {
            let call = event["line"].as_u64();
            let receipt = event["resultLine"].as_u64().or(call);
            previous.retain(|&j| {
                if call > events[j]["resultLine"].as_u64() {
                    events[j]["recoveredByLine"] = json!(receipt);
                    false
                } else {
                    true
                }
            });
        }
    }
}
