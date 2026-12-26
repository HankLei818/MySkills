//! On-demand, in-memory display names. No prompts, model output or tool data.
use super::*;
use crate::{
    access, advisor, catalog,
    store::{self, Dataset, Store},
};
use rusqlite::OptionalExtension;

// Only a bounded metadata prefix is examined on clients without a title
// index. Large or unrecognised records fall back to the UI's evidence label.
const INDEX_LIMIT: u64 = 16 * 1024 * 1024;
const PREFIX_LIMIT: u64 = 512 * 1024;

pub(super) fn plain(home: &Path, path: &Path) -> bool {
    // Start at the home directory, so a symlink higher in the tree is
    // rejected before probing anything beneath it.
    let Ok(relative) = path.strip_prefix(home) else {
        return false;
    };
    let mut current = home.to_owned();
    relative.components().all(|part| {
        if !matches!(part, std::path::Component::Normal(_)) {
            return false;
        }
        current.push(part);
        matches!(catalog::linked(&current), Ok(false))
    })
}

fn label(raw: &str) -> String {
    let normalized: String = raw
        .chars()
        .filter(|c| {
            !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let single_line = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    advisor::clean(&single_line, 96)
}

fn codex_names(home: &Path, allowed: &HashSet<&str>) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let path = home.join(".codex/session_index.jsonl");
    if allowed.is_empty()
        || !plain(home, &path)
        || !store::regular(&path).is_ok_and(|m| m.len() <= INDEX_LIMIT)
    {
        return names;
    }
    let Ok(file) = File::open(path) else {
        return names;
    };
    let mut times = HashMap::new();
    for line in BufReader::new(file.take(INDEX_LIMIT))
        .split(b'\n')
        .map_while(std::io::Result::ok)
    {
        if line.len() > 16 * 1024 {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let Some(id) = row["id"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let id = key(&format!("Codex/{id}"));
        if !allowed.contains(id.as_str()) || row.get("thread_name").is_none() {
            continue;
        }
        if let Some(time) = stamp(&row["updated_at"]) {
            if times.get(&id).is_some_and(|previous| *previous > time) {
                continue;
            }
            times.insert(id.clone(), time);
        }
        let title = label(text(&row["thread_name"]));
        if title.is_empty() {
            names.remove(&id);
        } else {
            names.insert(id, title);
        }
    }
    names
}

fn header(source: &Source, id: &str) -> Option<String> {
    let same =
        |native: &str| !native.is_empty() && key(&format!("{}/{native}", source.agent)) == id;
    if source.format == "freehand" {
        let path = source.path.parent()?.parent()?.join("session.json");
        store::regular(&path).ok()?;
        let meta = metadata(&source.path)?;
        return same(text(&meta["id"])).then(|| label(text(&meta["title"])));
    }
    let input = open_log(source).ok()?.take(PREFIX_LIMIT);
    let mut title = String::new();
    for line in BufReader::new(input)
        .split(b'\n')
        .take(32)
        .map_while(std::io::Result::ok)
    {
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let data = &row["data"];
        let raw = match (source.format.as_str(), text(&row["type"])) {
            ("codex", "session_meta") => {
                // Forks can include inherited parent metadata later in the log.
                let p = &row["payload"];
                if !same(first(p, &["id", "session_id"])) {
                    return None;
                }
                let child = &p["source"]["subagent"]["thread_spawn"];
                return Some(
                    [
                        &child["agent_path"],
                        &p["agent_path"],
                        &child["agent_nickname"],
                        &p["agent_nickname"],
                    ]
                    .into_iter()
                    .map(|v| basename(text(v)))
                    .find(|s| slug(s) && *s != "root")
                    .map(label)
                    .unwrap_or_default(),
                );
            }
            ("pi" | "dsh", "session") if same(text(&row["id"])) => first(&row, &["title", "name"]),
            ("pi", "session_info") => text(&row["name"]),
            ("claude", "custom-title") => text(&row["customTitle"]),
            ("claude", "ai-title") => text(&row["aiTitle"]),
            ("dsh", "subagent/descriptor") => first(data, &["agentName", "agentRole"]),
            ("copilot", "session.start") if same(text(&data["sessionId"])) => text(&data["title"]),
            _ => continue,
        };
        title = label(raw);
    }
    (source.format != "codex").then_some(title)
}

/// Read display names for this GUI snapshot only. Paths come from scoped
/// discovery, never a string supplied by the database or a transcript.
pub fn read(db: &Store, ds: &Dataset) -> Result<HashMap<String, String>> {
    read_in_stages(db, ds, |_| true)
}

/// Offer the main titles to the UI before reading individual agent headers.
pub fn read_in_stages(
    db: &Store,
    ds: &Dataset,
    main: impl FnOnce(&HashMap<String, String>) -> bool,
) -> Result<HashMap<String, String>> {
    db.check_sources(ds)?;
    if ds.sessions.is_empty() || ds.config["days"] == 0 || db.setup_state()? != "ready" {
        return Ok(HashMap::new());
    }
    let sessions: HashMap<_, _> = ds
        .sessions
        .iter()
        .filter(|s| !ds.retained.contains(text(&s["id"])))
        .map(|s| (text(&s["id"]), s))
        .collect();
    let agents: HashSet<_> = sessions.values().map(|s| text(&s["agent"])).collect();
    let files = collect_matching(
        &db.home,
        &mut Tracker::new(&ds.config, &Value::Null),
        None,
        |agent, path| {
            agents.contains(agent)
                && access::enabled(&ds.config, &format!("logs|{agent}"))
                && plain(&db.home, path)
        },
    );
    let mut candidates = HashMap::new();
    {
        let mut conn = db.db()?;
        let tx = conn.transaction()?;
        let mut query = tx.prepare(
            "SELECT json_extract(info,'$.id'), stamp FROM logs
            WHERE path=?1 AND error IS NULL AND info<>''",
        )?;
        for src in files {
            let Some((id, stamp)): Option<(String, String)> = query
                .query_row([src.path.to_string_lossy()], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?
            else {
                continue;
            };
            let Some((&id, row)) = sessions.get_key_value(id.as_str()) else {
                continue;
            };
            if row["agent"] != src.agent
                || row["format"] != src.format
                || src.indexed_size(&stamp).is_none()
            {
                continue;
            }
            // Never let directory order or a copy's modification time choose
            // which transcript supplies the display name of a shared ID.
            candidates
                .entry(id)
                .and_modify(|candidate| *candidate = None)
                .or_insert_with(|| Some((src, stamp, id, !text(&row["parent"]).is_empty())));
        }
    }
    db.check_sources(ds)?;
    let mut sources: Vec<_> = candidates.into_values().flatten().collect();
    let codex = sources
        .iter()
        .filter_map(|(src, _, id, _)| (src.format == "codex").then_some(*id))
        .collect();
    let mut indexed = codex_names(&db.home, &codex);
    let mut names = HashMap::new();
    sources.sort_by_key(|(_, _, _, child)| *child);
    let mut first = Some(main);
    for (mut src, stamp, id, child) in sources {
        if child && let Some(ready) = first.take() {
            db.check_sources(ds)?;
            anyhow::ensure!(ready(&names), "窗口已关闭");
        }
        if names.contains_key(id) || !plain(&db.home, &src.path) {
            continue;
        }
        let Ok(meta) = store::regular(&src.path) else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        src.size = meta.len();
        src.mtime = modified
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        let Some(size) = src.indexed_size(&stamp) else {
            continue;
        };
        let name = if src.format == "codex" && (!child || indexed.contains_key(id)) {
            if size != src.size && header(&src, id).is_none() {
                continue;
            }
            indexed.remove(id)
        } else {
            header(&src, id)
        };
        if let Some(name) = name.filter(|s| !s.is_empty()) {
            names.insert(id.to_owned(), name);
        }
    }
    db.check_sources(ds)?;
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn setup() -> Result<(TempDir, Store)> {
        let dir = tempfile::tempdir()?;
        let db = Store::new(dir.path().into(), dir.path().join("data"))?;
        Ok((dir, db))
    }

    fn log(db: &Store, path: &str, rows: &[Value]) -> Result<PathBuf> {
        let path = db.home.join(path);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut bytes = vec![];
        for row in rows {
            serde_json::to_writer(&mut bytes, row)?;
            bytes.push(b'\n');
        }
        if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("zst" | "zstd")
        ) {
            bytes = zstd::encode_all(bytes.as_slice(), 1)?;
        }
        fs::write(&path, bytes)?;
        Ok(path)
    }

    fn codex(db: &Store) -> Result<PathBuf> {
        log(
            db,
            ".codex/sessions/main.jsonl",
            &[
                json!({"type":"session_meta","payload":{"id":"main"}}),
                json!({"type":"event_msg","payload":{"type":"user_message","message":"private prompt"}}),
            ],
        )
    }

    #[test]
    fn narrowed_window_and_moved_database_paths_cannot_authorize_a_title() -> Result<()> {
        let (_tmp, db) = setup()?;
        let path = codex(&db)?;
        log(
            &db,
            ".codex/session_index.jsonl",
            &[json!({"id":"main","thread_name":"仅旧窗口可见"})],
        )?;
        File::options().write(true).open(&path)?.set_modified(
            std::time::SystemTime::now() - std::time::Duration::from_secs(18 * 86400),
        )?;
        db.scan(Default::default())?;
        assert_eq!(read(&db, &db.load()?)?.len(), 1);
        db.configure(&json!({"days":7}))?;
        assert!(read(&db, &db.load()?)?.is_empty());
        db.configure(&json!({"days":30}))?;
        let moved = db.home.join("outside.jsonl");
        fs::rename(path, &moved)?;
        db.db()?
            .execute("UPDATE logs SET path=?1", [moved.to_string_lossy()])?;
        assert!(read(&db, &db.load()?)?.is_empty());
        Ok(())
    }

    #[test]
    fn only_indexed_and_current_names_win_without_persisting_them() -> Result<()> {
        let (_tmp, db) = setup()?;
        let path = codex(&db)?;
        let idx = ".codex/session_index.jsonl";
        log(
            &db,
            idx,
            &[
                json!({"id":"outside","thread_name":"outside"}),
                json!({"id":"main","thread_name":"核验月报\n密码=private","updated_at":"2026-01-02T00:00:00Z"}),
                json!({"id":"main","thread_name":"old","updated_at":"2026-01-01T00:00:00Z"}),
            ],
        )?;
        db.scan(Default::default())?;
        let ds = db.load()?;
        let labels = read(&db, &ds)?;
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[&key("Codex/main")], "核验月报 密码=[已遮蔽]");
        log(&db, idx, &[json!({"id":"main","thread_name":"最新名称"})])?;
        assert_eq!(read(&db, &ds)?[&key("Codex/main")], "最新名称");
        let info: String = db
            .db()?
            .query_row("SELECT info FROM logs", [], |r| r.get(0))?;
        for fragment in ["private", "核验月报", "最新名称"] {
            assert!(!info.contains(fragment));
        }
        fs::write(path, "changed after snapshot")?;
        assert!(read(&db, &ds)?.is_empty());
        Ok(())
    }

    #[test]
    fn compressed_child_uses_own_header_never_inherited_or_message_text() -> Result<()> {
        let (_tmp, db) = setup()?;
        log(
            &db,
            ".codex/sessions/child.jsonl.zst",
            &[
                json!({"type":"session_meta","payload":{"id":"c","source":{"subagent":{"thread_spawn":{"parent_thread_id":"p","agent_path":"/root/verify","agent_nickname":"fallback"}}}}}),
                json!({"type":"session_meta","payload":{"id":"p","agent_path":"/root/parent"}}),
            ],
        )?;
        log(
            &db,
            ".pi/agent/sessions/p.jsonl",
            &[
                json!({"type":"session","id":"pi"}),
                json!({"type":"session_info","name":"测试记录"}),
                json!({"type":"message","name":"secret","message":{"role":"user","content":"secret"}}),
            ],
        )?;
        log(
            &db,
            ".dsh/sessions/a/b/session.v1.jsonl.zstd",
            &[
                json!({"type":"session","id":"d"}),
                json!({"type":"turn/start"}),
                json!({"type":"subagent/descriptor","data":{"agentName":"review"}}),
            ],
        )?;
        log(
            &db,
            ".freehand/sessions/one/log/journal.jsonl",
            &[json!({"kind":"user","text":"private prompt"})],
        )?;
        log(
            &db,
            ".freehand/sessions/one/session.json",
            &[json!({"id":"one","title":"问题定位"})],
        )?;
        codex(&db)?;
        db.scan(Default::default())?;
        let ds = db.load()?;
        let labels = read(&db, &ds)?;
        assert_eq!(labels.len(), 4);
        assert_eq!(labels[&key("Codex/c")], "verify");
        assert_eq!(labels[&key("DeepSeek Harness/d")], "review");
        assert_eq!(labels[&key("Pi/pi")], "测试记录");
        assert_eq!(labels[&key("FreeHand/one")], "问题定位");
        log(
            &db,
            ".freehand/sessions/one/session.json",
            &[json!({"id":"other","title":"错误来源"})],
        )?;
        assert!(!read(&db, &ds)?.contains_key(&key("FreeHand/one")));
        Ok(())
    }

    #[test]
    fn revoked_scope_retained_and_disabled_logs_do_not_reveal_names() -> Result<()> {
        let (_tmp, db) = setup()?;
        let file = codex(&db)?;
        log(
            &db,
            ".codex/session_index.jsonl",
            &[json!({"id":"main","thread_name":"不应展示"})],
        )?;
        db.scan(Default::default())?;
        let original = db.load()?;
        assert_eq!(read(&db, &original)?.len(), 1);
        fs::write(file, "malformed")?;
        db.scan(Default::default())?;
        let ds = db.load()?;
        assert!(ds.retained.contains(&key("Codex/main")));
        assert!(read(&db, &ds)?.is_empty());
        codex(&db)?;
        db.scan(Default::default())?;
        let before = db.load()?;
        db.configure(&json!({"days":-1,"noLogs":["Codex"]}))?;
        assert!(read(&db, &before).is_err());
        assert!(read(&db, &db.load()?)?.is_empty());
        db.clear()?;
        assert!(read(&db, &db.load()?)?.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn linked_title_file_and_linked_ancestor_are_skipped() -> Result<()> {
        use std::os::unix::fs::symlink;
        let (_tmp, db) = setup()?;
        codex(&db)?;
        let idx = log(
            &db,
            ".codex/session_index.jsonl",
            &[json!({"id":"main","thread_name":"私有"})],
        )?;
        db.scan(Default::default())?;
        let ds = db.load()?;
        let moved = db.home.join("moved.jsonl");
        fs::rename(&idx, &moved)?;
        symlink(&moved, &idx)?;
        assert!(read(&db, &ds)?.is_empty());
        fs::remove_file(&idx)?;
        fs::rename(moved, idx)?;
        let root = db.home.join(".codex");
        let other = db.home.join("old");
        fs::rename(&root, &other)?;
        symlink(other, root)?;
        assert!(read(&db, &ds)?.is_empty());
        Ok(())
    }
}
