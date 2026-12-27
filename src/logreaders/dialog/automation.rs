//! Interpret only known scheduler envelopes on a complete message boundary.
//! IDs and automation instructions are never copied to the display model.
use super::{Automation, Exchange};
use std::borrow::Cow;

#[derive(Default)]
struct Envelope<'a> {
    id: Option<&'a str>,
    time: Option<&'a str>,
    decision: Option<&'a str>,
    message: Option<&'a str>,
}

// Require balanced, non-repeated, top-level fields. In particular do not use
// an unanchored search for a message inside a prompt, example, or tool output.
fn envelope(text: &str) -> Option<Envelope<'_>> {
    let mut body = text
        .strip_prefix("<heartbeat>")?
        .strip_suffix("</heartbeat>")?
        .trim();
    let mut fields = Envelope::default();
    while !body.is_empty() {
        let (tag, rest) = body.strip_prefix('<')?.split_once('>')?;
        let (field, close) = match tag.trim_end_matches('/').trim() {
            "automation_id" => (&mut fields.id, "</automation_id>"),
            "current_time_iso" => (&mut fields.time, "</current_time_iso>"),
            "decision" => (&mut fields.decision, "</decision>"),
            "message" => (&mut fields.message, "</message>"),
            "instructions" => {
                body = rest.split_once("</instructions>")?.1.trim_start();
                continue;
            }
            _ => return None,
        };
        let (content, tail) = if tag.ends_with('/') {
            ("", rest)
        } else {
            rest.split_once(close)?
        };
        if field.replace(content.trim()).is_some() {
            return None;
        }
        body = tail.trim_start();
    }
    Some(fields)
}

fn trimmed(s: &str) -> &str {
    s.trim().trim_start_matches('\u{feff}').trim_start()
}

// A broken scheduler record must not expose IDs or claim a notification.
// Do not swallow ordinary prose around examples of the same tags.
pub(super) fn control_block(raw: &str) -> bool {
    let Some(body) = trimmed(raw).strip_prefix("<heartbeat>") else {
        return false;
    };
    (!body.contains("</heartbeat>") || body.ends_with("</heartbeat>"))
        && [
            "<automation_id>",
            "<current_time_iso>",
            "<decision>",
            "<instructions>",
        ]
        .iter()
        .any(|tag| body.trim_start().starts_with(tag))
}

pub(super) fn trigger(raw: &str) -> Option<Automation> {
    parse_trigger(raw, false)
}

// Replay may explain partial scheduler evidence. Hiding a whole session
// requires an unambiguous ID and a valid timestamp on every trigger.
pub(super) fn complete_trigger(raw: &str) -> bool {
    parse_trigger(raw, true).is_some()
}

fn parse_trigger(raw: &str, strict: bool) -> Option<Automation> {
    let fields = envelope(trimmed(raw))?;
    let at = fields
        .time
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
    let id = fields.id.unwrap_or_default();
    if fields.decision.is_some()
        || fields.message.is_some()
        || (id.is_empty() && at.is_none())
        || strict && (id.is_empty() || id.contains(['<', '>']) || at.is_none())
    {
        return None;
    }
    Some(Automation {
        triggered: true,
        at,
        notify: None,
    })
}

fn notification(decision: &str) -> Option<bool> {
    if decision.eq_ignore_ascii_case("NOTIFY") {
        Some(true)
    } else if decision.eq_ignore_ascii_case("DONT_NOTIFY")
        || decision.eq_ignore_ascii_case("DO_NOT_NOTIFY")
    {
        Some(false)
    } else {
        None
    }
}

impl Exchange {
    pub(super) fn clear_reply(&mut self) {
        self.answer.clear();
        self.automation = self
            .automation
            .filter(|x| x.triggered)
            .map(|x| Automation { notify: None, ..x });
    }

    pub(super) fn reply_body<'a>(&mut self, raw: &'a str) -> Cow<'a, str> {
        let text = trimmed(raw);
        let triggered = self.automation.is_some_and(|x| x.triggered);
        if triggered && let Some(notify) = notification(text) {
            self.automation.get_or_insert_default().notify = Some(notify);
            return Cow::Borrowed("");
        }
        // Some versions append an explicit scheduler receipt to a longer
        // report even when a person spoke in this turn. Keep their input
        // and the report, but leave inline or fenced XML examples alone.
        let Some((prefix, payload)) = text.split_once("<heartbeat>") else {
            return Cow::Borrowed(raw);
        };
        if !prefix.is_empty()
            && (!prefix.ends_with('\n') || prefix.contains("```") || prefix.contains("~~~"))
        {
            return Cow::Borrowed(raw);
        }
        let block = &text[prefix.len()..];
        let Some(fields) = envelope(block) else {
            // An interrupted scheduler response is not a final message.
            if control_block(block) || (triggered && payload.trim_start().starts_with("<message>"))
            {
                return Cow::Borrowed(prefix);
            }
            return Cow::Borrowed(raw);
        };
        let notify = fields.decision.and_then(notification);
        let has_id = fields.id.is_some_and(|id| !id.is_empty());
        let clear_footer = triggered || (has_id && notify.is_some());
        if !prefix.is_empty() && !clear_footer {
            return Cow::Borrowed(raw);
        }
        if fields.message.is_none() && fields.decision.is_none()
            || !triggered && !has_id && fields.decision.is_none()
        {
            return Cow::Borrowed(if control_block(block) { prefix } else { raw });
        }
        self.automation.get_or_insert_default().notify = notify;
        let message = fields.message.unwrap_or("");
        let prefix = prefix.trim_end();
        if prefix.is_empty() || message.starts_with(prefix) {
            Cow::Borrowed(message)
        } else if prefix.ends_with(message) {
            Cow::Borrowed(prefix)
        } else {
            Cow::Owned(format!("{prefix}\n\n{message}"))
        }
    }
}
