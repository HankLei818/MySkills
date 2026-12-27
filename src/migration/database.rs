//! SQLite is opened only on normalized images or disposable, private copies.
//! Copying the source WAL without its shared-memory index lets SQLite rebuild
//! the index in staging without taking a lock or writing any source sidecar.
use super::*;
use crate::store::{meta, write_meta};
use rusqlite::{Connection, OpenFlags};
use std::io::{Read, Seek, SeekFrom};

fn flush_staged_database(path: &Path) -> Result<()> {
    // FlushFileBuffers needs a writable handle on Windows. Originals and
    // published snapshot images never go through this function.
    fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
    Ok(())
}

fn open(path: &Path, writable: bool) -> Result<Connection> {
    let mut header = [0; 100];
    fs::File::open(path)?
        .read_exact(&mut header)
        .context("数据库太小或不完整")?;
    ensure!(
        &header[..16] == b"SQLite format 3\0",
        "不是有效的 SQLite 数据库"
    );
    ensure!(
        writable || header[18..20] == [1, 1],
        "快照数据库仍依赖外部日志"
    );
    let access = if writable {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(
        path,
        access | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    Ok(db)
}

fn validate(db: &Connection, name: &str) -> Result<()> {
    let unsupported: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema
        WHERE type IN ('trigger','view') OR upper(sql) LIKE 'CREATE VIRTUAL TABLE%')",
        [],
        |r| r.get(0),
    )?;
    ensure!(
        !unsupported,
        "{name} 存在不属于工作台的触发器、视图或虚拟表，无法安全迁移"
    );
    if name == "index.sqlite3" {
        crate::store::validate_index(db)?;
    } else {
        crate::lab::database::validate(db)?;
    }
    let result: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    ensure!(result == "ok", "{name} 未通过 SQLite 完整性检查");
    Ok(())
}

// SQLite stops at the first bad checksum. Independently find the last commit
// marker in this WAL generation, so a damaged tail cannot silently disappear.
fn last_commit(wal: &Path) -> Result<i64> {
    if !wal.try_exists()? {
        return Ok(0);
    }
    let mut file = fs::File::open(wal)?;
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(0);
    }
    let mut header = [0; 32];
    file.read_exact(&mut header).context("WAL 头部不完整")?;
    let field = |start| u32::from_be_bytes(header[start..start + 4].try_into().unwrap());
    let page = field(8) as u64;
    ensure!(
        matches!(field(0), 0x377f0682 | 0x377f0683)
            && field(4) == 3_007_000
            && (512..=65536).contains(&page)
            && page.is_power_of_two()
            && (len - 32).is_multiple_of(page + 24),
        "WAL 格式不正确或写入尚未结束，请安全退出原应用后重试"
    );
    let mut last = 0;
    let mut frame = [0; 24];
    for index in 1..=(len - 32) / (page + 24) {
        file.read_exact(&mut frame)?;
        if frame[8..16] != header[16..24] {
            // A checkpoint can leave old frames. SQLite increments the first
            // salt and renews the second together. A mismatch in only one
            // field can mean a torn current commit, not an obsolete tail.
            ensure!(
                index > 1 && frame[8..12] != header[16..20] && frame[12..16] != header[20..24],
                "WAL 帧与日志不匹配，请检查原有数据库"
            );
            break;
        }
        if frame[4..8] != [0; 4] {
            last = index as i64;
        }
        file.seek(SeekFrom::Current(page as i64))?;
    }
    Ok(last)
}

pub(super) fn seal(payload: &Path) -> Result<()> {
    for &name in DATABASES {
        let path = payload.join(name);
        if !path.try_exists()? {
            continue;
        }
        let wal = payload.join(format!("{name}-wal"));
        let last = last_commit(&wal)?;
        let db = open(&path, true)?;
        validate(&db, name)?;
        let (busy, log, done): (i64, i64, i64) =
            db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        ensure!(
            busy == 0 && done == log && log.max(0) == last,
            "{name} 的 WAL 未能完整合并，请安全退出原应用后重试"
        );
        let mode: String = db.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
        ensure!(mode == "delete", "{name} 仍依赖 WAL，无法生成独立快照");
        drop(db);
        if wal.try_exists()? && fs::metadata(&wal)?.len() == 0 {
            fs::remove_file(wal)?;
        }
        flush_staged_database(&path)?;
        crate::recovery::move_new(&path, &payload.join(format!("{name}.image")))?;
    }
    Ok(())
}

pub(super) fn verify(payload: &Path) -> Result<()> {
    for &name in DATABASES {
        let path = payload.join(format!("{name}.image"));
        if name == "lab.sqlite3" && !path.try_exists()? {
            continue;
        }
        validate(&open(&path, false)?, name)?;
    }
    Ok(())
}

/// A structurally valid SQLite file can still have unreadable records or
/// receipts that cannot be archived. Rehearse on a disposable private copy
/// of the index. Other data, including upgrade receipts, is only read.
pub(super) fn rehearse(payload: &Path) -> Result<()> {
    let scratch = files::staging(&files::root(&std::env::temp_dir())?)?;
    let index = scratch.path().join("index.sqlite3");
    let mut source = files::open(&payload.join("index.sqlite3.image"))?;
    std::io::copy(&mut source, &mut files::create(&index, false)?)?;
    restrict(&index, payload).context("恢复预演失败，请核对本机索引与操作回执")
}

fn restrict(index: &Path, payload: &Path) -> Result<()> {
    let mut db = open(index, true)?;
    let tx = db.transaction()?;
    crate::store::ensure_index_tables(&tx)?;
    let mut config = meta(&tx, "config", json!({}))?;
    ensure!(config.is_object(), "原有扫描配置无法识别");
    config["days"] = json!(0);
    config["skills"] = json!(false);
    config["project"] = json!(false);
    let mut disabled = config["disabledRoots"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for item in config["roots"].as_array().into_iter().flatten() {
        ensure!(item.is_string(), "原有扫描路径无法识别");
        if !disabled.contains(item) {
            disabled.push(item.clone());
        }
    }
    config["disabledRoots"] = json!(disabled);
    write_meta(&tx, "config", &config)?;
    write_meta(&tx, "setup", &json!("restored"))?;
    write_meta(&tx, "backup-schedule-v1", &Value::Null)?;
    history::archive(&tx, payload)?;
    let mut catalog = meta(&tx, "catalog", Value::Null)?;
    if !catalog.is_null() {
        for skill in catalog.as_array_mut().context("原有目录索引无法识别")? {
            ensure!(skill.is_object(), "原有技能索引无法识别");
            skill["blocked"] = json!(true);
            if let Some(locations) = skill.get_mut("locations") {
                for location in locations.as_array_mut().context("原有来源索引无法识别")?
                {
                    ensure!(location.is_object(), "原有来源索引无法识别");
                    location["blocked"] = json!(true);
                }
            }
        }
        write_meta(&tx, "catalog", &catalog)?;
    }
    tx.commit()?;
    drop(db);
    let check = open(index, false)?;
    validate(&check, "index.sqlite3")?;
    crate::privacy::check_restored_records(&check)?;
    ensure!(
        meta(&check, "config", Value::Null)? == config
            && meta(&check, "setup", Value::Null)? == "restored"
            && meta(&check, "backup-schedule-v1", json!(false))?.is_null()
            && meta(&check, "catalog", Value::Null)? == catalog,
        "恢复后的权限未能安全收敛"
    );
    Ok(())
}

/// Count private records without fetching a single prompt, answer or note.
/// Task review revisions and individual notes are both retained by snapshots.
pub(crate) fn record_counts(db: &Connection, lab: Option<&Connection>) -> Result<Value> {
    let records = |table: &str, sql: &str| -> Result<u64> {
        let present: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
            [table],
            |row| row.get(0),
        )?;
        if present {
            Ok(db.query_row(sql, [], |r| r.get(0))?)
        } else {
            Ok(0)
        }
    };
    let notes = records("notes", "SELECT count(*) FROM notes")?;
    let tasks = records("task_reviews", "SELECT count(*) FROM task_reviews")?;
    let (plans, experiments): (u64, u64) = if let Some(lab) = lab {
        lab.query_row(
            "SELECT count(*),count(trials) FROM lab WHERE kind='plan'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
    } else {
        (0, 0)
    };
    Ok(
        json!({"notes":notes, "taskReviews":tasks, "reviews":notes+tasks,
        "plans":plans, "experiments":experiments}),
    )
}

fn optional_lab(path: &Path) -> Result<Option<Connection>> {
    if path.try_exists()? {
        Ok(Some(open(path, false)?))
    } else {
        Ok(None)
    }
}

pub(super) fn image_counts(payload: &Path) -> Result<Value> {
    let db = open(&payload.join("index.sqlite3.image"), false)?;
    let lab = optional_lab(&payload.join("lab.sqlite3.image"))?;
    record_counts(&db, lab.as_ref())
}

pub(super) fn activate(dest: &Path, report: &Value) -> Result<()> {
    for &name in DATABASES {
        let image = dest.join(format!("{name}.image"));
        if name == "lab.sqlite3" && !image.try_exists()? {
            continue;
        }
        let db = dest.join(name);
        crate::recovery::move_new(&image, &db)?;
        if name == "index.sqlite3" {
            restrict(&db, dest)?;
        }
        flush_staged_database(&db)?;
    }
    let index = dest.join("index.sqlite3");
    let db = open(&index, true)?;
    let lab = optional_lab(&dest.join("lab.sqlite3"))?;
    let mut counts = record_counts(&db, lab.as_ref())?;
    ensure!(counts == report["counts"], "暂存数据与快照不一致，未恢复");
    counts["verified"] = json!(true);
    counts["digest"] = report["digest"].clone();
    write_meta(&db, "migration:workspace", &counts)?;
    drop(db);
    flush_staged_database(&index)
}
