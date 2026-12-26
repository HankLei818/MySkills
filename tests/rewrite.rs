use anyhow::Result;
use myskills::{
    advisor::{
        self, Request, Scope,
        rewrite::{Document, Prompt},
    },
    store::Store,
};
use serde_json::{Value, json};
use std::fs;

const BODY: &str = "\u{feff}---\r\nname: alpha\r\ndescription: 默认规则\r\n---\r\n# 交付\r\n第一段\r\n\r\n第二段\r\n继续\r\n\r\n```text\r\n\r\n# 示例\r\n```\r\n\r\n第一段\r\n";

fn fixture() -> Result<(tempfile::TempDir, Store, Value)> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("home");
    let dir = home.join(".agents/skills/alpha");
    fs::create_dir_all(dir.join("bin"))?;
    fs::write(dir.join("SKILL.md"), BODY)?;
    fs::write(dir.join("bin/check"), b"not executable content")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join("bin/check"), fs::Permissions::from_mode(0o751))?;
    }
    let db = Store::new(home, temp.path().join("data"))?;
    db.inventory()?;
    let s = db.load()?.skills[0].clone();
    Ok((temp, db, s))
}

#[test]
fn replacing_only_selected_paragraphs_preserves_frontmatter_code_and_permissions() -> Result<()> {
    let (_dir, db, skill) = fixture()?;
    let doc = Document::read(&skill)?;
    assert_eq!(
        doc.paragraphs().collect::<Vec<_>>(),
        vec!["# 交付", "第一段", "第二段\r\n继续", "第一段"]
    );
    let edits = [(3, "最后一段"), (2, "先核对\n再回读")];
    let diff = doc.preview(&edits)?;
    let expected = BODY.replace("第二段\r\n继续", "先核对\r\n再回读");
    let expected = format!(
        "{}最后一段\r\n",
        expected.strip_suffix("第一段\r\n").unwrap()
    );
    assert_eq!(diff.body, expected);
    assert!(
        diff.lines
            .iter()
            .any(|(sign, line)| *sign == '-' && line == "第二段")
    );
    assert!(
        diff.lines
            .iter()
            .any(|(sign, line)| *sign == '+' && line == "先核对")
    );
    assert!(
        diff.lines
            .iter()
            .any(|(sign, line)| *sign == ' ' && line == "# 示例")
    );
    let id = doc.save(&db, &skill, &edits)?;
    db.inventory()?;
    let ds = db.load()?;
    let draft = ds.skills.iter().find(|s| s["id"] == id).unwrap();
    let target = myskills::catalog::source(draft)?;
    assert_eq!(fs::read_to_string(target.join("SKILL.md"))?, expected);
    assert_eq!(
        fs::read(target.join("bin/check"))?,
        b"not executable content"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(target.join("bin/check"))?.permissions().mode() & 0o777,
            0o751
        );
    }
    assert_eq!(
        fs::read_to_string(myskills::catalog::source(&skill)?.join("SKILL.md"))?,
        BODY
    );
    Ok(())
}

#[test]
fn invalid_or_stale_edits_never_publish_a_draft() -> Result<()> {
    let (_dir, db, skill) = fixture()?;
    let doc = Document::read(&skill)?;
    for edits in [
        &[][..],
        &[(1, "")],
        &[(1, "第一段")],
        &[(1, "重复"), (1, "又改")],
        &[(9, "越界")],
        &[(1, "password: sensitive")],
        &[(1, "[已遮蔽]")],
    ] {
        assert!(doc.preview(edits).is_err());
    }
    let root = myskills::catalog::source(&skill)?;
    fs::write(root.join("bin/check"), "changed")?;
    assert!(doc.save(&db, &skill, &[(1, "候选")]).is_err());
    assert!(Document::read(&skill).is_err());
    let drafts = db.data.join("drafts");
    assert!(!drafts.exists() || fs::read_dir(drafts)?.next().is_none());
    Ok(())
}

#[test]
fn revision_packet_pins_only_selected_context_and_rejects_unbound_changes() -> Result<()> {
    let (_dir, db, skill) = fixture()?;
    let doc = Document::read(&skill)?;
    let ds = db.load()?;
    let mut packet = advisor::prepare(
        &ds,
        Request {
            scope: Scope::Revise,
            category: None,
            skill: skill["id"].as_str().unwrap(),
            session: "",
            task: "核对 a@example.com",
            agent: "",
            descriptions: false,
        },
    )?;
    let finding = json!({"observation":"第一步","gap":"回读","action":"比对","draft":"增加回读","section":"P2","refs":["E1"]});
    let mut body = json!({"findings":[finding]});
    assert!(advisor::parse(&packet, &body.to_string()).is_err());
    doc.attach(&mut packet, &[1, 2])?;
    let request = packet.manual_request();
    assert!(request.contains("第一段") && request.contains("第二段"));
    for s in ["默认规则", "# 交付", "# 示例", "a@example.com"] {
        assert!(!request.contains(s));
    }
    let proposals = advisor::parse(&packet, &body.to_string())?;
    assert_eq!(proposals[0].section, Some(1));
    body["findings"][0]["section"] = json!("P4");
    assert!(advisor::parse(&packet, &body.to_string()).is_err());
    body["findings"][0]["section"] = json!("P2");
    let duplicate = body["findings"][0].clone();
    body["findings"].as_array_mut().unwrap().push(duplicate);
    assert!(advisor::parse(&packet, &body.to_string()).is_err());
    Ok(())
}

#[test]
fn only_explicit_prompt_versions_survive_restart_and_can_be_discarded() -> Result<()> {
    let (_dir, db, skill) = fixture()?;
    let id = skill["id"].as_str().unwrap();
    assert!(Prompt::list(&db, id)?.is_empty());
    for (task, original, candidate) in [
        ("", "A", "B"),
        ("表格", "", "B"),
        ("表格", "A", " A "),
        ("表格", "A", "password: secret"),
    ] {
        assert!(Prompt::save(&db, id, task, original, candidate).is_err());
    }
    let first = Prompt::save(&db, id, "校验交付", "核对", "核对并回读")?;
    let second = Prompt::save(&db, id, "校验交付", "核对", "核对并回读结果")?;
    let db = Store::new(db.home.clone(), db.data.clone())?;
    let list = Prompt::list(&db, id)?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, second);
    assert_eq!(
        (&*list[1].purpose, &*list[1].original, &*list[1].candidate),
        ("校验交付", "核对", "核对并回读")
    );
    assert!(Prompt::list(&db, "unrelated")?.is_empty());
    assert!(Prompt::discard(&db, "unrelated", first).is_err());
    Prompt::discard(&db, id, first)?;
    assert!(Prompt::discard(&db, id, first).is_err());
    assert_eq!(Prompt::list(&db, id)?.len(), 1);
    Ok(())
}
