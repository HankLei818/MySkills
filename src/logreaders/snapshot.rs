//! The preview is metadata-only. A scan may additionally verify file contents
//! where the filesystem lacks a fine-grained change time or stable identity.
use super::{Observation, Source, inspect_with};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::Read,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::UNIX_EPOCH,
};

#[cfg(unix)]
fn generation(_: &Path, m: &Metadata) -> (String, bool) {
    use std::os::unix::fs::MetadataExt;
    let key = format!("{}:{}/{}:{}", m.dev(), m.ino(), m.ctime(), m.ctime_nsec());
    (key, m.ino() == 0 || m.ctime_nsec() % 1_000_000 == 0)
}

#[cfg(windows)]
fn generation(path: &Path, _: &Metadata) -> (String, bool) {
    use std::ffi::c_void;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};

    #[repr(C)]
    #[derive(Default)]
    struct BasicInfo {
        created: i64,
        accessed: i64,
        written: i64,
        changed: i64,
        attributes: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct IdInfo {
        volume: u64,
        id: [u8; 16],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            data: *mut c_void,
            size: u32,
        ) -> i32;
    }
    // Stable std exposes LastWriteTime, but not ChangeTime or the file ID.
    let mut basic = BasicInfo::default();
    let mut id = IdInfo::default();
    if let Ok(file) = File::options()
        .access_mode(0x80) // FILE_READ_ATTRIBUTES
        .custom_flags(0x00200000) // FILE_FLAG_OPEN_REPARSE_POINT
        .open(path)
        // SAFETY: the handle remains live for both calls. The two structures
        // match FILE_BASIC_INFO (0) and FILE_ID_INFO (18), including padding.
        && unsafe {
            GetFileInformationByHandleEx(file.as_raw_handle(), 0, (&raw mut basic).cast(), size_of::<BasicInfo>() as u32) != 0
            && GetFileInformationByHandleEx(file.as_raw_handle(), 18, (&raw mut id).cast(), size_of::<IdInfo>() as u32) != 0
        }
        && basic.attributes & 0x400 == 0 && id.id != [0; 16]
    {
        return (
            format!(
                "{}:{}/{}",
                id.volume,
                u128::from_le_bytes(id.id),
                basic.changed
            ),
            basic.changed % 10_000 == 0,
        );
    }
    ("?/?".into(), true)
}

#[cfg(not(any(unix, windows)))]
fn generation(_: &Path, _: &Metadata) -> (String, bool) {
    ("?/?".into(), true)
}

fn mark(path: &Path, meta: &Metadata, verify: Option<&AtomicU64>) -> Result<String> {
    ensure!(
        meta.is_file() && !crate::catalog::linked_meta(meta),
        "文件已变动"
    );
    let (mut key, weak) = generation(path, meta);
    if weak && let Some(bytes) = verify {
        let mut digest = Sha256::new();
        let mut reader = File::open(path)?.take(meta.len());
        let n = std::io::copy(&mut reader, &mut digest)?;
        bytes.fetch_add(n, Ordering::Relaxed);
        ensure!(n == meta.len(), "文件已变动");
        key.push_str(&format!(":{:x}", digest.finalize()));
    }
    Ok(key)
}

impl Source {
    fn snapshot(&self, verify: Option<&AtomicU64>) -> Result<String> {
        let meta = self.path.symlink_metadata()?;
        let modified = meta.modified()?.duration_since(UNIX_EPOCH)?;
        ensure!(
            meta.len() == self.size && modified.as_secs_f64() == self.mtime,
            "文件已变动"
        );
        let generation = mark(&self.path, &meta, verify)?;
        let mut stamp = format!(
            "native-5/{}/{}/{generation}",
            self.size,
            modified.as_nanos()
        );
        if self.format == "freehand"
            && let Some(parent) = self.path.parent().and_then(Path::parent)
        {
            let sidecar = parent.join("session.json");
            match sidecar.symlink_metadata() {
                Ok(m) if m.is_file() && !crate::catalog::linked_meta(&m) => {
                    stamp.push_str(&format!("/{}:{}", m.len(), mark(&sidecar, &m, verify)?));
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => (),
            }
        }
        Ok(stamp)
    }

    /// Used by the scope estimate. Never open a transcript for its content.
    pub fn stamp(&self) -> String {
        self.snapshot(None).unwrap_or_default()
    }

    pub(crate) fn verified_stamp(&self, bytes: &AtomicU64) -> Result<String> {
        self.snapshot(Some(bytes))
    }

    pub(crate) fn inspect_stable(
        &self,
        running: impl Fn() -> bool,
        bytes: &AtomicU64,
    ) -> Result<(String, Observation)> {
        let before = self.verified_stamp(bytes)?;
        let result = inspect_with(self, running)?;
        ensure!(self.verified_stamp(bytes)? == before, "会话日志已变动");
        Ok((before, result))
    }

    // Appending to the same Codex log permits replay of its original prefix.
    // Never apply that boundary to another file occupying the same path.
    pub(super) fn indexed_size(&self, stamp: &str) -> Option<u64> {
        let current = self.verified_stamp(&AtomicU64::new(0)).ok()?;
        if stamp == current {
            return Some(self.size);
        }
        if self.format != "codex" || self.path.extension()? != "jsonl" {
            return None;
        }
        let mut parts = stamp.strip_prefix("native-5/")?.split('/');
        let bytes: u64 = parts.next()?.parse().ok()?;
        let time: u128 = parts.next()?.parse().ok()?;
        let identity = parts.next()?;
        let mut now = current.split('/').skip(2);
        let modified: u128 = now.next()?.parse().ok()?;
        (bytes > 0
            && bytes < self.size
            && time <= modified
            && identity != "?"
            && identity == now.next()?
            && parts.next().is_some())
        .then_some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use serde_json::json;
    use std::{cell::Cell, fs};

    #[test]
    fn replacement_during_read_never_attaches_the_old_result_to_the_new_stamp() -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().canonicalize()?;
        let store = Store::new(home.clone(), home.join("test-index"))?;
        let path = home.join(".codex/sessions/unit.jsonl");
        fs::create_dir_all(path.parent().unwrap())?;
        let log = [
            json!({"type":"session_meta","payload":{"id":"session"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command",
                "call_id":"a","arguments":{"cmd":"cat ~/.codex/skills/audit/SKILL.md"}}}),
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a",
                "output":"Process exited with code 0"}}),
        ]
        .iter()
        .map(|v| format!("{v}\n"))
        .collect::<String>();
        fs::write(&path, &log)?;
        store.scan(Default::default())?;
        let original = store.load()?;
        let metadata = path.metadata()?;
        let replacement = path.with_extension("replacement");
        fs::write(&replacement, log.replace("code 0", "code 1"))?;
        File::options()
            .write(true)
            .open(&replacement)?
            .set_modified(metadata.modified()?)?;
        let src = Source {
            path: path.clone(),
            format: "codex".into(),
            agent: "Codex".into(),
            mtime: metadata
                .modified()?
                .duration_since(UNIX_EPOCH)?
                .as_secs_f64(),
            size: metadata.len(),
        };
        let lines = Cell::new(0);
        let result = src.inspect_stable(
            || {
                // The first line has already been read from the original handle.
                if lines.get() == 1 {
                    fs::rename(&replacement, &path).unwrap();
                }
                lines.set(lines.get() + 1);
                true
            },
            &AtomicU64::new(0),
        );
        assert!(lines.get() > 1 && !replacement.exists());
        assert!(result.is_err());
        assert_eq!(original.sessions, store.load()?.sessions);
        store.scan(Default::default())?;
        let clean = Store::new(home.clone(), home.join("clean-index"))?;
        clean.scan(Default::default())?;
        let expected = clean.load()?;
        assert_eq!(expected.sessions[0]["events"][0]["failed"], true);
        assert_eq!(expected.sessions, store.load()?.sessions);
        Ok(())
    }
}
