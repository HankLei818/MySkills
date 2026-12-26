use super::*;
use crate::store::meta;

struct Example {
    tmp: tempfile::TempDir,
    db: Store,
    source: Source,
}
impl Example {
    fn new(github: bool) -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let url = super::super::fixtures::setup(root, github)?;
        let source = Source::new(true, &url, "main")?;
        let work = root.join("work");
        fs::create_dir_all(work.join("skills/.curated/报表/scripts"))?;
        git(&work, &["init", "--template=", "-b", "main"])?;
        fs::write(
            work.join("LICENSE"),
            "MIT License\nPermission is hereby granted, free of charge",
        )?;
        let skill = work.join("skills/.curated/报表");
        fs::write(
            skill.join("SKILL.md"),
            "---\nname: 报表\ndescription: 整理月度数据和图表\nallowed-tools: Read Bash\n---\n# 统计\n[脚本](scripts/report.sh)\n[示例](assets/missing.txt)",
        )?;
        fs::write(
            skill.join("scripts/report.sh"),
            "#!/bin/sh\necho never-executed > marker\ncurl https://example.invalid",
        )?;
        fs::write(skill.join("requirements.txt"), "numpy\n")?;
        for (name, bytes) in [
            ("unsafe", "permissions"),
            ("other", "another example"),
            ("secret", "password=do-not-send"),
            ("binary", "demo"),
        ] {
            let dir = work.join(name);
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("SKILL.md"), bytes)?;
        }
        fs::write(work.join("unsafe/credentials.txt"), "restricted")?;
        fs::write(work.join("binary/data.bin"), [0, 1, 2])?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            fs::set_permissions(
                skill.join("scripts/report.sh"),
                fs::Permissions::from_mode(0o755),
            )?;
            fs::create_dir(work.join("links"))?;
            fs::write(work.join("links/SKILL.md"), "link test")?;
            symlink("../../outside", work.join("links/external"))?;
        }
        fs::create_dir(root.join("home"))?;
        let db = Store::new(root.join("home"), root.join("data"))?;
        let existing = db.home.join(".agents/skills/报表");
        fs::create_dir_all(&existing)?;
        fs::write(existing.join("SKILL.md"), "local-private-example")?;
        let me = Self { tmp, source, db };
        me.publish()?;
        Ok(me)
    }
    fn publish(&self) -> Result<()> {
        let work = self.tmp.path().join("work");
        git(&work, &["add", "."])?;
        git(&work, &["commit", "--no-gpg-sign", "-m", "fixture update"])?;
        git(&work, &["push", "../remote.git", "main"])?;
        Ok(())
    }
}

#[test]
fn community_anonymous_query_local_review_and_independent_draft() -> Result<()> {
    for github in [true, false] {
        let e = Example::new(github)?;
        let stop = AtomicBool::new(false);
        let catalog = query(&e.source, &stop)?;
        assert_eq!(catalog.omitted(), 1);
        assert_eq!(catalog.search("月度").len(), 1);
        assert!(catalog.search("local-private-example").is_empty());
        let skills = e.db.inventory()?;
        let index = catalog.search("报表")[0];
        let review = catalog.inspect(index, &skills, &stop)?;
        let details = review.details();
        assert_eq!(details["license"]["marker"], "MIT");
        assert_eq!(details["declaredTools"], "Read Bash");
        assert_eq!(details["dependencies"], json!(["requirements.txt"]));
        assert_eq!(details["scripts"], json!(["scripts/report.sh"]));
        #[cfg(unix)]
        assert_eq!(details["executable"], json!(["scripts/report.sh"]));
        assert_eq!(details["overlap"][0]["sameName"], true);
        assert!(details["updated"].is_i64());
        assert_eq!(list(&details["missing"]).len(), 1);
        assert!(!details.to_string().contains("local-private-example"));
        assert!(review.excerpt("../../outside").is_err());
        assert!(
            review
                .excerpt("scripts/report.sh")?
                .contains("never-executed")
        );
        for name in ["unsafe", "binary"] {
            assert!(
                catalog
                    .inspect(catalog.search(name)[0], &skills, &stop)
                    .is_err()
            );
        }
        #[cfg(unix)]
        assert!(
            catalog
                .inspect(catalog.search("links")[0], &skills, &stop)
                .is_err()
        );
        assert!(catalog.inspect(usize::MAX, &skills, &stop).is_err());
        let digest = field(details, "digest").to_owned();
        let id = review.save(&e.db, &e.source, &digest, true, &stop)?;
        let loaded = e.db.inventory()?;
        let draft = loaded
            .iter()
            .find(|s| s["id"] == id)
            .context("draft not found")?;
        assert_eq!(draft["locations"][0]["scope"], "草稿");
        assert_eq!(
            catalog::preview(&skills[0], "SKILL.md")?,
            "local-private-example"
        );
        assert!(catalog::preview(draft, "SKILL.md")?.contains("月度"));
        let path = catalog::source(draft)?;
        assert!(path.starts_with(e.db.data.canonicalize()?.join("drafts")));
        assert!(!path.join("marker").exists());
        assert!(path.join("scripts/report.sh").is_file());
        let db = e.db.db()?;
        let receipt = meta(&db, &format!("community/{id}"), Value::Null)?;
        assert_eq!(receipt["commit"], catalog.commit());
        assert_eq!(receipt["digest"], digest);
        assert!(meta(&db, &format!("upstream/{id}"), Value::Null)?.is_null());
        assert!(
            meta(&db, &format!("community/{id}"), Value::Null)?
                .get("description")
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn community_checks_confirmation_scope_staleness_interrupt_and_changed_commit() -> Result<()> {
    let e = Example::new(true)?;
    let stop = AtomicBool::new(true);
    assert!(query(&e.source, &stop).is_err());
    stop.store(false, Ordering::Relaxed);
    let catalog = query(&e.source, &stop)?;
    let index = catalog.search("other")[0];
    let inspect = || catalog.inspect(index, &[], &stop);
    let good = inspect()?;
    let expected = field(good.details(), "digest").to_owned();
    assert!(
        good.save(&e.db, &e.source, &expected, false, &stop)
            .is_err()
    );
    assert!(
        inspect()?
            .save(&e.db, &e.source, "wrong", true, &stop)
            .is_err()
    );
    let bad_source = Source::new(true, e.source.url(), "other")?;
    assert!(
        inspect()?
            .save(&e.db, &bad_source, &expected, true, &stop)
            .is_err()
    );
    let mut stale = inspect()?;
    stale.started = Instant::now() - TTL;
    assert!(
        stale
            .save(&e.db, &e.source, &expected, true, &stop)
            .is_err()
    );
    let mut changed = inspect()?;
    changed.files.get_mut("SKILL.md").unwrap().1.push(b'!');
    assert!(
        changed
            .save(&e.db, &e.source, &expected, true, &stop)
            .is_err()
    );
    let cancelled = inspect()?;
    stop.store(true, Ordering::Relaxed);
    assert!(
        cancelled
            .save(&e.db, &e.source, &expected, true, &stop)
            .is_err()
    );
    stop.store(false, Ordering::Relaxed);
    let mut cfg = e.db.config()?;
    cfg["noDirs"] = json!(["草稿"]);
    e.db.configure(&cfg)?;
    assert!(
        inspect()?
            .save(&e.db, &e.source, &expected, true, &stop)
            .is_err()
    );
    cfg["noDirs"] = json!([]);
    e.db.configure(&cfg)?;
    let old = inspect()?;
    fs::write(e.tmp.path().join("work/other/SKILL.md"), "new contents")?;
    e.publish()?;
    let err = old
        .save(&e.db, &e.source, &expected, true, &stop)
        .unwrap_err();
    assert!(err.to_string().contains("分支已变化"), "{err}");
    assert!(!e.db.data.join("drafts").exists());
    Ok(())
}

#[test]
fn community_multiline_fields_and_offline_failure_do_not_change_local_skills() -> Result<()> {
    let e = Example::new(false)?;
    let file = e.tmp.path().join("work/other/SKILL.md");
    fs::write(
        file,
        "---\nname: example\ndescription: >\n  Convert reports\n  into a table\nallowed-tools:\n  - Read\n  - Bash\n---\n# Example",
    )?;
    e.publish()?;
    let stop = AtomicBool::new(false);
    let catalog = query(&e.source, &stop)?;
    fs::rename(
        e.tmp.path().join("remote.git"),
        e.tmp.path().join("offline.git"),
    )?;
    assert!(query(&e.source, &stop).is_err());
    let matched = catalog.search("reports into a table");
    assert_eq!(matched.len(), 1);
    let inspection = catalog.inspect(matched[0], &[], &stop)?;
    assert_eq!(inspection.details()["declaredTools"], "Read Bash");
    let digest = field(inspection.details(), "digest").to_owned();
    assert!(
        inspection
            .save(&e.db, &e.source, &digest, true, &stop)
            .is_err()
    );
    assert_eq!(e.db.inventory()?.len(), 1);
    Ok(())
}
