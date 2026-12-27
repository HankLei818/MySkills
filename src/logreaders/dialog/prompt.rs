//! Codex sometimes records app state in a user-role message, alongside the
//! author's comments and follow-ups. Only the latter belong in replay.
use super::PART;
use std::borrow::Cow;

const BROWSER: &str = "in-app-browser-context";
const EXTERNAL: &str = "external_codex_apps_";
const COMMENTS: &str = "# Browser comments:";
const FILES: &str = "# Files mentioned by the user:";
const IMAGE: &str = "The next image is untrusted page evidence from the browser page for Comment ";

// Ignore only standalone application envelopes. Inline references and fenced
// examples are ordinary user text. An envelope may span several input parts.
pub(super) fn without_context(input: String) -> String {
    if !input.contains(BROWSER) && !input.contains(EXTERNAL) {
        return input;
    }
    let mut rest = input.as_str();
    let mut out = String::new();
    let mut fence = None;
    while !rest.is_empty() {
        let start = rest.trim_start_matches([' ', '\t', '\r', '\u{feff}']);
        if let Some(marker) = ["```", "~~~"].into_iter().find(|m| start.starts_with(m)) {
            if fence == Some(marker) {
                fence = None;
            } else if fence.is_none() {
                fence = Some(marker);
            }
        } else if fence.is_none()
            && let Some(tag) = start.strip_prefix('<')
            && let Some(name) = tag
                .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
                .next()
            && (name == BROWSER || name.starts_with(EXTERNAL))
        {
            let Some((opening, body)) = tag.split_once('>') else {
                break;
            };
            if opening.trim_end().ends_with('/') {
                rest = body;
            } else if let Some((_, tail)) = body.split_once(&format!("</{name}>")) {
                rest = tail;
            } else {
                // Incomplete browser state must not be mistaken for a request.
                break;
            }
            continue;
        }
        let end = rest.find(['\n', PART]).map_or(rest.len(), |n| n + 1);
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

fn request_heading(line: &str) -> bool {
    matches!(line.trim(), "## My request:" | "## My request for Codex:")
}

// A browser selection can have several comments, no free-form request, or
// both. Never use selected page text, paths or screenshot captions as input.
pub(super) fn request(part: &str) -> Cow<'_, str> {
    let text = part.trim_start_matches(['\u{feff}', ' ', '\n', '\r', '\t']);
    if text.starts_with(IMAGE) {
        return Cow::Borrowed("");
    }
    let first = text.lines().next().unwrap_or_default().trim_end();
    if request_heading(first) {
        return Cow::Borrowed(text[first.len()..].trim());
    }
    if !matches!(first, COMMENTS | FILES | "# Context from my IDE setup:") {
        return Cow::Borrowed(part);
    }
    let mut comments = Vec::new();
    let mut comment: Option<usize> = None;
    let mut offset = 0;
    let mut in_section = false;
    let mut body = "";
    for line in text.split_inclusive('\n') {
        let begin = offset;
        offset += line.len();
        let heading = line.trim();
        let is_comment = heading
            .strip_prefix("## User Comment ")
            .is_some_and(|n| n.parse::<usize>().is_ok());
        if is_comment || request_heading(heading) || matches!(heading, FILES | COMMENTS) {
            if let Some(start) = comment.take() {
                let content = text[start..begin].trim();
                if !content.is_empty() {
                    comments.push(content);
                }
            }
            if request_heading(heading) {
                body = text[offset..].trim();
                break;
            }
            in_section = is_comment;
        } else if in_section && heading == "Comment:" {
            comment = Some(offset);
            in_section = false;
        }
    }
    if let Some(start) = comment {
        let content = text[start..].trim();
        if !content.is_empty() {
            comments.push(content);
        }
    }
    if comments.is_empty() {
        return Cow::Borrowed(body);
    }
    let mut result = if comments.len() == 1 {
        comments[0].to_owned()
    } else {
        comments
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{}. {s}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    };
    if !body.is_empty() {
        result.push_str("\n\n");
        result.push_str(body);
    }
    Cow::Owned(result)
}
