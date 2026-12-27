use super::*;

fn apply(data: &Path, repo: &Value, skills: &[Value]) -> Result<Value> {
    let p = handle("preview", &json!({"repo":repo}), data, skills)?;
    handle(
        "apply",
        &json!({"repo":repo,"token":p["token"]}),
        data,
        skills,
    )
}

fn prepare_merge(data: &Path, repo: &Value, skills: &[Value]) -> Result<Value> {
    let p = handle("preview", &json!({"repo":repo}), data, skills)?;
    let first = &p["rows"][0];
    handle(
        "mergePreview",
        &json!({"repo":repo,"id":first["id"],"expectedHead":p["head"],
        "local":first["local"],"remote":first["remote"]}),
        data,
        skills,
    )
}

fn row<'a>(plan: &'a Value, path: &str) -> &'a Value {
    list(&plan["files"])
        .iter()
        .find(|v| v["path"] == path)
        .unwrap()
}

#[test]
fn two_devices_select_whole_files_from_a_verified_ancestor_without_publishing() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let url = fixtures::setup(tmp.path(), true)?;
    let a = root.join("alpha");
    let local = root.join("cart");
    fs::create_dir_all(local.join("scripts"))?;
    fs::write(
        local.join("SKILL.md"),
        "# Check the total [rule](scripts/check.py)",
    )?;
    fs::write(local.join("scripts/check.py"), "print(0)")?;
    let left =
        [json!({"id":"cart-on-a","slug":"cart","locations":[{"path":local,"agent":"Codex"}]})];
    let ra = handle(
        "create",
        &json!({"provider":"GitHub","name":"skills","login":"tester","confirm":true,
        "scope":[{"id":"cart-on-a"}]}),
        &a,
        &left,
    )?["repo"]["id"]
        .clone();
    let first = apply(&a, &ra, &left)?;
    fs::create_dir(root.join("home"))?;
    let db = store::Store::new(root.join("home"), root.join("beta"))?;
    let b = &db.data;
    let rb = handle(
        "connect",
        &json!({"url":url,"mode":"pull","scope":[]}),
        b,
        &[],
    )?["repo"]["id"]
        .clone();
    let preview = handle(
        "restorePreview",
        &json!({"repo":rb,"oid":first["head"],"keys":["cart"],"current":true}),
        b,
        &[],
    )?;
    let restored = handle(
        "restore",
        &json!({"repo":rb,"token":preview["token"],"confirm":true}),
        b,
        &[],
    )?;
    let item = &restored["items"][0];
    let draft = Path::new(field(item, "path"));
    let right = db.inventory()?;
    handle(
        "configure",
        &json!({"repo":rb,"mode":"pull","scope":[{"id":item["id"]}]}),
        b,
        &right,
    )?;
    assert_eq!(apply(b, &rb, &right)?["pushed"], false);
    fs::write(local.join("SKILL.md"), "# Revised [rule](scripts/check.py)")?;
    let newer = apply(&a, &ra, &left)?;
    fs::write(draft.join("scripts/check.py"), "print(1)")?;
    let ask = || prepare_merge(b, &rb, &right);
    let save = |plan: &Value, choices: Value| {
        handle(
            "mergeDraft",
            &json!({"repo":rb,"token":plan["token"],"choices":choices,"confirm":true}),
            b,
            &right,
        )
    };
    let original = fs::read(b.join("git/connections.json"))?;
    let review = ask()?;
    assert_eq!(review["head"], newer["head"]);
    assert_eq!(review["baseOid"], first["head"]);
    assert_eq!(row(&review, "SKILL.md")["default"], "remote");
    assert_eq!(row(&review, "scripts/check.py")["default"], "local");
    let saved = save(&review, json!({}))?;
    assert_eq!(saved["state"], "draft");
    let merged = Path::new(field(&saved, "path"));
    assert_ne!(draft, merged);
    assert_eq!(
        fs::read(merged.join("SKILL.md"))?,
        fs::read(local.join("SKILL.md"))?
    );
    assert_eq!(
        fs::read_to_string(merged.join("scripts/check.py"))?,
        "print(1)"
    );
    assert_eq!(
        fs::read_to_string(local.join("scripts/check.py"))?,
        "print(0)"
    );
    assert_eq!(
        fs::read_to_string(draft.join("SKILL.md"))?,
        "# Check the total [rule](scripts/check.py)"
    );
    assert_eq!(original, fs::read(b.join("git/connections.json"))?);
    assert_eq!(
        git(&root.join("remote.git"), &["rev-parse", "main"])?,
        newer["head"]
    );
    assert!(save(&review, json!({})).is_err());
    fs::write(draft.join("SKILL.md"), "# Local rewrite")?;
    let clash = ask()?;
    assert_eq!(row(&clash, "SKILL.md")["state"], "conflict");
    assert!(row(&clash, "SKILL.md")["default"].is_null());
    assert!(save(&clash, json!({})).is_err());
    assert!(save(&ask()?, json!({"SKILL.md":"local","../arbitrary":"remote"})).is_err());
    let chosen = save(&ask()?, json!({"SKILL.md":"local"}))?;
    assert_eq!(
        fs::read_to_string(Path::new(field(&chosen, "path")).join("SKILL.md"))?,
        "# Local rewrite"
    );
    let before = fs::read_dir(b.join("drafts"))?.count();
    let edited = ask()?;
    fs::write(draft.join("scripts/check.py"), "print(2)")?;
    assert!(save(&edited, json!({"SKILL.md":"remote"})).is_err());
    let stale = ask()?;
    fs::write(local.join("SKILL.md"), "# Another revision")?;
    apply(&a, &ra, &left)?;
    assert!(save(&stale, json!({"SKILL.md":"remote"})).is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = ask()?;
        fs::set_permissions(
            draft.join("scripts/check.py"),
            fs::Permissions::from_mode(0o640),
        )?;
        assert!(save(&p, json!({"SKILL.md":"remote"})).is_err());
        let p = ask()?;
        std::os::unix::fs::symlink(local.join("SKILL.md"), draft.join("linked.txt"))?;
        assert!(save(&p, json!({"SKILL.md":"remote"})).is_err());
        fs::remove_file(draft.join("linked.txt"))?;
    }
    let p = ask()?;
    let mut config = db.config()?;
    config["noDirs"] = json!(["草稿"]);
    db.finish_setup(&config, false)?;
    assert!(save(&p, json!({"SKILL.md":"remote"})).is_err());
    assert_eq!(fs::read_dir(b.join("drafts"))?.count(), before);
    Ok(())
}

#[test]
fn without_a_confirmed_base_only_a_two_way_comparison_is_available() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let url = fixtures::setup(tmp.path(), true)?;
    let mut sources = vec![];
    for name in ["one", "two"] {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        fs::write(dir.join("SKILL.md"), format!("# {name}"))?;
        sources.push(json!({"id":name,"slug":"cart","locations":[{"path":dir,"agent":"Codex"}]}));
    }
    let a = root.join("a");
    let b = root.join("b");
    let left = &sources[..1];
    let right = &sources[1..];
    let ra = handle(
        "create",
        &json!({"provider":"GitHub","name":"skills","login":"tester","confirm":true,
        "scope":[{"id":"one"}]}),
        &a,
        left,
    )?["repo"]["id"]
        .clone();
    apply(&a, &ra, left)?;
    let rb = handle(
        "connect",
        &json!({"url":url,"scope":[{"id":"two"}]}),
        &b,
        right,
    )?["repo"]["id"]
        .clone();
    let plan = prepare_merge(&b, &rb, right)?;
    assert!(plan["baseOid"].is_null());
    assert!(plan["token"].is_null());
    assert_eq!(row(&plan, "SKILL.md")["state"], "unknown");
    assert!(!b.join("drafts").exists());
    Ok(())
}
