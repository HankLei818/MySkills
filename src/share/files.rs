//! No workspace, model or client is needed to read a review package.
use super::{MAX_BYTES, Problem};
use anyhow::{Result, ensure};
use std::{fs, io::Read, path::Path};

/// Never let a file that's still growing bypass the package size limit.
pub fn read_bounded(input: impl Read) -> Result<Vec<u8>, Problem> {
    let mut buf = Vec::new();
    input
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| Problem::Unreadable)?;
    if buf.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    Ok(buf)
}

pub fn read_file(path: &Path) -> Result<Vec<u8>, Problem> {
    let meta = fs::symlink_metadata(path).map_err(|_| Problem::Unreadable)?;
    if !meta.is_file() || crate::catalog::linked_meta(&meta) {
        return Err(Problem::Unreadable);
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err(Problem::TooLarge);
    }
    let file = fs::File::open(path).map_err(|_| Problem::Unreadable)?;
    let opened = file.metadata().map_err(|_| Problem::Unreadable)?;
    if !opened.is_file() || opened.len() != meta.len() {
        return Err(Problem::Unreadable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (meta.dev(), meta.ino()) != (opened.dev(), opened.ino()) {
            return Err(Problem::Unreadable);
        }
    }
    let bytes = read_bounded(file)?;
    if bytes.len() as u64 != meta.len() {
        return Err(Problem::Unreadable);
    }
    Ok(bytes)
}

/// The caller must preview and approve the exact contents before saving.
pub fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    ensure!(data.len() <= MAX_BYTES, "报告不能超过 1 MiB。");
    let extension = path.extension().unwrap_or_default();
    let json = extension.eq_ignore_ascii_case("json")
        && serde_json::from_slice::<serde_json::Value>(data).is_ok_and(|v| v.is_object());
    let markdown = extension.eq_ignore_ascii_case("md")
        && data.starts_with(b"## MySkills review\n")
        && std::str::from_utf8(data).is_ok();
    ensure!(json || markdown, "请为用例包和摘要选择匹配的文件扩展名。");
    crate::privacy::save_new(path, data)
        .map_err(|_| anyhow::anyhow!("未写入文件，请选择新的文件名和可写位置。"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exports_never_mislabel_a_summary_as_an_importable_package() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let package = super::super::sample().as_bytes();
        let markdown = super::super::inspect(package).markdown();
        let md = dir.path().join("report.MD");
        let json = dir.path().join("report.JSON");
        assert!(write_new(&md, package).is_err());
        assert!(write_new(&json, markdown.as_bytes()).is_err());
        assert!(write_new(&json, b"{").is_err());
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        write_new(&md, markdown.as_bytes())?;
        write_new(&json, package)?;
        assert_eq!(fs::read_to_string(md)?, markdown);
        assert_eq!(fs::read(json)?, package);
        Ok(())
    }

    #[test]
    fn saving_a_copy_never_replaces_existing_files_or_mutates_a_snapshot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path().join("report.json");
        let data = super::super::sample().as_bytes();
        assert!(write_new(&dir.path().join("report.log"), data).is_err());
        assert!(write_new(&p, &vec![0; MAX_BYTES + 1]).is_err());
        write_new(&p, data)?;
        assert!(write_new(&p, b"replacement").is_err());
        assert_eq!(read_file(&p)?, data);
        let manifest = dir.path().join(crate::migration::MANIFEST);
        assert!(write_new(&manifest, data).is_err());
        fs::write(&manifest, b"{}")?;
        let nested = dir.path().join("folder");
        fs::create_dir(&nested)?;
        assert!(write_new(&nested.join("fresh.json"), data).is_err());
        assert_eq!(fs::read_dir(nested)?.count(), 0);
        Ok(())
    }

    #[test]
    fn file_and_stream_limits_do_not_depend_on_the_working_directory() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path().join("review.json");
        assert!(read_file(dir.path()).is_err());
        assert!(read_file(&p).is_err());
        fs::write(&p, super::super::sample())?;
        assert_eq!(read_file(&p)?, super::super::sample().as_bytes());
        #[cfg(unix)]
        {
            let link = dir.path().join("review-link");
            std::os::unix::fs::symlink(&p, &link)?;
            assert!(read_file(&link).is_err());
        }
        fs::File::create(&p)?.set_len(MAX_BYTES as u64 + 1)?;
        assert!(read_file(&p).is_err());
        assert!(read_bounded(std::io::repeat(0)).is_err());
        assert_eq!(
            read_bounded(std::io::repeat(0).take(MAX_BYTES as u64))?.len(),
            MAX_BYTES
        );
        Ok(())
    }
}
