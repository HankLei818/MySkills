//! Paragraph references are relative to a single immutable package snapshot.
//! Only selected, sanitised paragraphs enter a provider packet.
use super::{Packet, Scope, Target, clean};
use crate::{
    catalog::{self, redact, text},
    manage,
    store::{Store, now},
};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde_json::{Value, json};
use std::ops::Range;

pub struct Document {
    id: String,
    version: String,
    body: String,
    parts: Vec<Range<usize>>,
}

pub struct Diff {
    pub body: String,
    pub lines: Vec<(char, String)>,
}

// Preserve untouched bytes, including BOM, blank lines and newline style.
// Frontmatter and fenced examples never become rewrite targets.
fn paragraphs(body: &str) -> Result<Vec<Range<usize>>> {
    let mut parts = Vec::new();
    let mut offset = body.len() - body.trim_start_matches('\u{feff}').len();
    let mut header = body[offset..]
        .lines()
        .next()
        .is_some_and(|s| s.trim_end() == "---");
    let mut fence = None;
    let mut paragraph: Option<Range<usize>> = None;
    for (index, raw) in body[offset..].split_inclusive('\n').enumerate() {
        let line = raw.trim_end_matches(['\n', '\r']);
        let range = offset..offset + line.len();
        offset += raw.len();
        if header {
            if index > 0 && matches!(line.trim_end(), "---" | "...") {
                header = false;
            }
            continue;
        }
        let trimmed = line.trim();
        if let Some((marker, len)) = fence {
            if trimmed.len() >= len && trimmed.chars().all(|c| c == marker) {
                fence = None;
            }
            continue;
        }
        if let Some(mark) = trimmed.chars().next().filter(|c| matches!(*c, '~' | '`')) {
            let count = trimmed.chars().take_while(|c| *c == mark).count();
            if count >= 3 {
                fence = Some((mark, count));
            }
        }
        let heading = trimmed.starts_with('#') && trimmed.trim_start_matches('#').starts_with(' ');
        if trimmed.is_empty() || heading || fence.is_some() {
            parts.extend(paragraph.take());
            if heading {
                parts.push(range);
            }
        } else if let Some(span) = &mut paragraph {
            span.end = range.end;
        } else {
            paragraph = Some(range);
        }
    }
    parts.extend(paragraph);
    ensure!(!header, "文件头未结束，请先检查 SKILL.md。");
    ensure!(
        !parts.is_empty(),
        "没有可改写的正文段落。文件头和代码块会保留。"
    );
    Ok(parts)
}

impl Document {
    pub fn read(skill: &Value) -> Result<Self> {
        let id = text(&skill["id"]);
        let version = text(&skill["version"]);
        ensure!(
            !id.is_empty() && !version.is_empty(),
            "技能版本不可用，请先扫描。"
        );
        let body = catalog::preview(skill, "SKILL.md")?;
        ensure!(
            catalog::fingerprint(&catalog::source(skill)?) == version,
            "原包已变化，请重新扫描并核对。"
        );
        ensure!(
            !body.contains("[已遮蔽]"),
            "原稿含敏感字段或遮蔽标记，无法安全生成副本。"
        );
        let parts = paragraphs(&body)?;
        Ok(Self {
            id: id.to_owned(),
            version: version.to_owned(),
            body,
            parts,
        })
    }
    pub fn matches(&self, skill: &Value) -> bool {
        skill["id"] == self.id && skill["version"] == self.version
    }
    pub fn paragraphs(&self) -> impl ExactSizeIterator<Item = &str> {
        self.parts.iter().map(|r| &self.body[r.clone()])
    }
    pub fn paragraph(&self, index: usize) -> Result<&str> {
        let span = self
            .parts
            .get(index)
            .context("所选段落已不存在，请重新核对。")?;
        Ok(&self.body[span.clone()])
    }
    pub fn attach(&self, packet: &mut Packet, selected: &[usize]) -> Result<()> {
        ensure!(
            packet.scope == Scope::Revise
                && matches!(packet.links.get("E1"), Some(Target::Skill{id,version}) if *id==self.id && *version==self.version),
            "技能来源或版本不符，请重新核对。"
        );
        ensure!((1..=3).contains(&selected.len()), "每次请选择 1 至 3 段。");
        let mut sections = json!({});
        for &i in selected {
            let original = self.paragraph(i)?;
            let handle = format!("P{}", i + 1);
            ensure!(sections.get(&handle).is_none(), "同一段只能选择一次。");
            ensure!(
                original.chars().count() <= 2000,
                "第 {} 段超过 2,000 字，请在本机编辑或选择较短的段落。",
                i + 1
            );
            sections[&handle] = json!(clean(original, 6000));
        }
        let mut preview = packet.snapshot.clone();
        let item = &mut preview["evidence"]["E1"];
        if let Some(fields) = item.as_object_mut() {
            fields.remove("instructions");
            fields.remove("truncated");
        }
        item["sections"] = sections;
        ensure!(
            preview.to_string().len() < 48000,
            "摘要过长，请减少所选段落。"
        );
        packet.snapshot = preview;
        Ok(())
    }
    pub fn preview(&self, edits: &[(usize, &str)]) -> Result<Diff> {
        ensure!(!edits.is_empty(), "请先勾选要采纳的修改。");
        let mut ordered = edits.to_vec();
        ordered.sort_by_key(|(i, _)| *i);
        let mut body = String::new();
        let mut lines = Vec::new();
        let mut offset = 0;
        for (i, value) in ordered {
            let original = self.paragraph(i)?;
            let span = &self.parts[i];
            ensure!(span.start >= offset, "同一段存在多条修改，请重新核对。");
            let newline = if original.contains("\r\n") || self.body[span.end..].starts_with("\r\n")
            {
                "\r\n"
            } else {
                "\n"
            };
            let value = value
                .trim_end_matches(['\r', '\n'])
                .replace("\r\n", "\n")
                .replace('\n', newline);
            ensure!(
                !value.trim().is_empty() && value != original && !value.contains('\0'),
                "请检查第 {} 段的内容是否有效且有变化。",
                i + 1
            );
            let context = &self.body[offset..span.start];
            lines.extend(context.lines().map(|s| (' ', s.to_owned())));
            lines.extend(original.lines().map(|s| ('-', s.to_owned())));
            lines.extend(value.lines().map(|s| ('+', s.to_owned())));
            body.push_str(context);
            body.push_str(&value);
            offset = span.end;
            if self.body[offset..].starts_with(newline) {
                body.push_str(newline);
                offset += newline.len();
            }
        }
        body.push_str(&self.body[offset..]);
        lines.extend(self.body[offset..].lines().map(|s| (' ', s.to_owned())));
        ensure!(
            body.len() < 1_000_000 && body != self.body,
            "请检查候选正文的长度与改动。"
        );
        ensure!(
            redact(&body) == body && !body.contains("[已遮蔽]"),
            "请先移除敏感字段或遮蔽标记。"
        );
        Ok(Diff { body, lines })
    }
    pub fn save(&self, db: &Store, skill: &Value, edits: &[(usize, &str)]) -> Result<String> {
        ensure!(self.matches(skill), "原技能或版本已变化，请重新核对。");
        let preview = self.preview(edits)?;
        // draft rechecks the source fingerprint and the copied package before publication.
        manage::draft(db, text(&skill["slug"]), &preview.body, Some(skill))
    }
}

/// Append-only, user-saved pairs. No provider report, excerpt or log is stored.
pub struct Prompt {
    pub id: i64,
    pub purpose: String,
    pub original: String,
    pub candidate: String,
    pub created: i64,
}
impl Prompt {
    pub fn save(
        db: &Store,
        skill: &str,
        purpose: &str,
        original: &str,
        candidate: &str,
    ) -> Result<i64> {
        ensure!(!skill.is_empty(), "请先选择关联技能。");
        for (value, max) in [(purpose, 160), (original, 2000), (candidate, 2000)] {
            ensure!(
                !value.trim().is_empty() && value.chars().count() <= max && !value.contains('\0'),
                "请填写适用任务和两份 Prompt，任务限 160 字，每份 Prompt 限 2,000 字。"
            );
            ensure!(
                redact(value) == value && !value.contains("[已遮蔽]"),
                "请先移除敏感字段和遮蔽标记。"
            );
        }
        ensure!(
            original.trim() != candidate.trim(),
            "原稿与改写稿须有差异。"
        );
        let conn = db.db()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS prompt_versions(
          id INTEGER PRIMARY KEY AUTOINCREMENT, skill TEXT NOT NULL, purpose TEXT NOT NULL,
          original TEXT NOT NULL,candidate TEXT NOT NULL,created INTEGER NOT NULL,
          UNIQUE(skill,purpose,original,candidate))",
        )?;
        let count = conn.execute(
            "INSERT INTO prompt_versions(skill,purpose,original,candidate,created)
            VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
            params![skill, purpose.trim(), original, candidate, now()],
        )?;
        ensure!(count == 1, "本机已有相同版本。");
        Ok(conn.last_insert_rowid())
    }
    pub fn list(db: &Store, skill: &str) -> Result<Vec<Self>> {
        let conn = db.db()?;
        let exists = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='prompt_versions')",
            [],
            |row| row.get::<_,bool>(0)
        )?;
        if !exists {
            return Ok(Vec::new());
        }
        let mut query = conn.prepare(
            "SELECT id,purpose,original,candidate,created FROM prompt_versions
             WHERE skill=? ORDER BY id DESC",
        )?;
        let all = query.query_map([skill], |r| {
            Ok(Self {
                id: r.get(0)?,
                purpose: r.get(1)?,
                original: r.get(2)?,
                candidate: r.get(3)?,
                created: r.get(4)?,
            })
        })?;
        Ok(all.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn discard(db: &Store, skill: &str, id: i64) -> Result<()> {
        let deleted = db.db()?.execute(
            "DELETE FROM prompt_versions WHERE skill=? AND id=?",
            params![skill, id],
        )?;
        ensure!(deleted == 1, "此版本已移除或不属于当前技能。");
        Ok(())
    }
}
