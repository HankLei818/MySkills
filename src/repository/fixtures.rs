//! Test-only hosting adapters. Platform CLIs are never started, and Git is
//! restricted to the file protocol even if these assertions regress.
use super::*;
use std::cell::RefCell;

mod handoff;

struct Host {
    github: bool,
    local: String,
    url: String,
    id: u64,
    created: bool,
    interrupt: bool,
}
thread_local! {static HOST:RefCell<Option<Host>> = const {RefCell::new(None)};}
fn with_host<T>(f: impl FnOnce(&mut Host) -> T) -> T {
    HOST.with_borrow_mut(|v| f(v.as_mut().expect("no test host")))
}
pub(super) fn api(program: &str, args: &[&str]) -> Result<Vec<u8>> {
    HOST.with_borrow_mut(|host|{
        let host=host.as_mut().context("离线测试禁止访问平台 CLI")?;
        let (program_expected,domain,create,metadata)=if host.github {
            ("gh","github.com","user/repos","repos/tester/skills")
        } else {
            ("glab","gitlab.com","projects","projects/tester%2Fskills")
        };
        ensure!(program==program_expected && args.starts_with(&["api","--hostname",domain]),"非预期平台请求");
        let response=match args[3]{
            "user" if args.len()==4=>if host.github {json!({"login":"tester"})}else{json!({"username":"tester"})},
            cmd if cmd==create=>{
                let expected = if host.github {
                    &["-X","POST","-f","name=skills","-F","private=true"][..]
                } else {
                    &["-X","POST","-f","name=skills","-f","path=skills","-f","visibility=private"][..]
                };
                ensure!(!host.created && &args[4..]==expected,"建仓参数不符或重复创建");
                host.created=true;
                json!({"id":host.id})
            }
            cmd if cmd==metadata && args.len()==4 && host.created=>if host.github{
                json!({"id":host.id,"full_name":"tester/skills","private":true})
            }else{
                json!({"id":host.id,"path_with_namespace":"tester/skills","visibility":"private"})
            },
            _=>bail!("非预期平台接口"),
        };
        Ok(serde_json::to_vec(&response)?)
    })
}
pub(super) fn route(args: &[&str]) -> Result<Option<(String, String)>> {
    HOST.with_borrow(|host| {
        if let Some(host) = host
            && args
                .iter()
                .any(|v| matches!(*v, "ls-remote" | "fetch" | "push"))
            && args.contains(&host.url.as_str())
        {
            ensure!(!host.interrupt, "模拟网络中断");
            return Ok(Some((host.url.clone(), host.local.clone())));
        }
        Ok(None)
    })
}
pub(crate) fn setup(tmp: &Path, github: bool) -> Result<String> {
    git(
        tmp,
        &["init", "--template=", "--bare", "-b", "main", "remote.git"],
    )?;
    let domain = if github { "github.com" } else { "gitlab.com" };
    let url = format!("https://{domain}/tester/skills.git");
    let local = tmp.join("remote.git").to_string_lossy().replace('\\', "/");
    HOST.with_borrow_mut(|host| {
        *host = Some(Host {
            github,
            local,
            url: url.clone(),
            id: 583,
            created: false,
            interrupt: false,
        })
    });
    Ok(url)
}

#[test]
fn github_and_gitlab_create_connect_restore_two_devices() -> Result<()> {
    for github in [true, false] {
        let tmp = tempfile::tempdir()?;
        let url = setup(tmp.path(), github)?;
        let provider = if github { "GitHub" } else { "GitLab" };
        let root = tmp.path().canonicalize()?;
        let a = root.join("device-a");
        let b = root.join("设备乙 数据");
        let mut skills = Vec::new();
        for (i, rev) in ["one", "two"].iter().enumerate() {
            let dir = root.join(rev).join("同名示例");
            fs::create_dir_all(dir.join("scripts"))?;
            fs::create_dir_all(dir.join("assets"))?;
            fs::write(
                dir.join("SKILL.md"),
                format!("# {rev} [run](scripts/run.sh)"),
            )?;
            fs::write(dir.join("scripts/run.sh"), format!("echo {rev}"))?;
            fs::write(dir.join("assets/示例 模版.txt"), rev)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(
                    dir.join("scripts/run.sh"),
                    fs::Permissions::from_mode(0o755),
                )?;
            }
            if i == 1 {
                fs::write(
                    dir.join("assets/private.txt"),
                    "/Users/fixture/private/hidden",
                )?;
                fs::write(dir.join("assets/raw.bin"), [0, 1, 2])?;
                fs::write(dir.join("history.jsonl"), "user message")?;
            }
            skills.push(json!({"id":format!("device-private-{i}"),"slug":"同名示例","alias":"别名不外传","group":"办公",
                "tags":["月度","报告"],"locations":[{"path":dir,"agent":"Codex"}]}));
        }
        let scope = json!([{"id":skills[0]["id"]},{"id":skills[1]["id"]}]);
        let r=handle("create",&json!({"provider":provider,"name":"skills","confirm":true,"login":"tester","scope":scope}),&a,&skills)?["repo"].clone();
        assert!(with_host(|h| h.created));
        assert_eq!(r["url"], url);
        let id = &r["id"];
        let preview = handle("preview", &json!({"repo":id}), &a, &skills)?;
        assert!(preview["rows"][0]["package"]["group"].is_null());
        assert!(preview["rows"][0]["package"]["tags"].is_null());
        handle(
            "configure",
            &json!({"repo":id,"scope":scope,"metadata":true}),
            &a,
            &skills,
        )?;
        let preview = handle("preview", &json!({"repo":id}), &a, &skills)?;
        let receipt = handle(
            "apply",
            &json!({"repo":id,"token":preview["token"]}),
            &a,
            &skills,
        )?;
        let bare = root.join("remote.git");
        let raw = git(&bare, &["show", "main:myskills/.myskills/manifest.json"])?;
        for forbidden in [
            "/Users/",
            "private.txt",
            "raw.bin",
            "history.jsonl",
            "别名不外传",
            "device-private-",
        ] {
            assert!(!raw.contains(forbidden), "{forbidden}");
        }
        let doc = inspect_manifest(raw.as_bytes())?;
        assert_eq!(doc["format"], 2);
        let mut ids = HashSet::new();
        for row in list(&preview["rows"]) {
            let key = field(row, "key");
            let p = &doc["packages"][key];
            assert!(ids.insert(field(p, "portableId")));
            assert_eq!(p["slug"], "同名示例");
            assert_eq!(p["tags"], json!(["月度", "报告"]));
            assert_eq!(
                p["dependencies"],
                json!(["assets/示例 模版.txt", "scripts/run.sh"])
            );
            assert_eq!(p["digest"], row["local"]);
        }
        assert_eq!(ids.len(), 2);
        let second = handle(
            "connect",
            &json!({"provider":provider,"url":url,"mode":"pull"}),
            &b,
            &[],
        )?["repo"]
            .clone();
        assert_eq!(second["platformId"], 583);
        let repo = &second["id"];
        let call = |action: &str, body: &Value| handle(action, body, &b, &[]);
        let history = call("history", &json!({"repo":repo}))?;
        let entry = &history["history"][0];
        assert_eq!(entry["oid"], receipt["head"]);
        let selection = json!({"repo":repo,"oid":entry["oid"],"keys":entry["keys"]});
        let restore = |review: &Value| {
            call(
                "restore",
                &json!({"repo":repo,"token":review["token"],"confirm":true,"metadata":true}),
            )
        };
        let first = call("restorePreview", &selection)?;
        let occupied = b.join("drafts").join(field(&first["rows"][1], "batch"));
        fs::create_dir_all(&occupied)?;
        fs::write(occupied.join("original"), "untouched")?;
        assert!(restore(&first).is_err());
        assert_eq!(fs::read_to_string(occupied.join("original"))?, "untouched");
        assert_eq!(fs::read_dir(b.join("drafts"))?.count(), 1);
        assert!(!rehearsed(&call("status", &json!({}))?["repos"][0]));
        with_host(|h| h.id += 1);
        assert!(call("restorePreview", &selection).is_err());
        with_host(|h| {
            h.id -= 1;
            h.interrupt = true;
        });
        assert!(call("restorePreview", &selection).is_err());
        with_host(|h| h.interrupt = false);
        let plan = call("restorePreview", &selection)?;
        let copy = restore(&plan)?;
        assert!(restore(&plan).is_err());
        assert_eq!(copy["count"], 2);
        assert_eq!(copy["labels"], 2);
        assert_ne!(copy["items"][0]["batch"], copy["items"][1]["batch"]);
        let local = call("status", &json!({}))?["repos"][0].clone();
        assert!(rehearsed(&local));
        assert_eq!(local["restoredHead"], receipt["head"]);
        let db = rusqlite::Connection::open(b.join("index.sqlite3"))?;
        let labels = crate::store::meta(&db, "labels", Value::Null)?;
        let mut restored = Vec::new();
        let mut picks = Vec::new();
        for item in list(&copy["items"]) {
            let path = Path::new(field(item, "path"));
            let key = field(item, "key");
            assert_eq!(path.file_name().unwrap(), "同名示例");
            let id = crate::catalog::key(&path.canonicalize()?.to_string_lossy());
            assert_eq!(labels[&id]["group"], "办公");
            assert_eq!(labels[&id]["tags"], json!(["月度", "报告"]));
            let (files, skipped) = snapshot(&path.canonicalize()?)?;
            assert!(skipped.paths.is_empty());
            assert_eq!(files.len(), 3);
            for (name, (mode, content)) in files {
                let saved = &doc["skills"][key][&name];
                assert_eq!(saved[0], mode);
                assert_eq!(saved[1], sha(&content));
            }
            restored.push(
                json!({"id":id,"slug":"同名示例","locations":[{"path":path,"agent":"草稿"}]}),
            );
            picks.push(json!({"id":id}));
        }
        let updated = handle(
            "configure",
            &json!({"repo":repo,"scope":picks}),
            &b,
            &restored,
        )?;
        for (scope, item) in list(&updated["repo"]["scope"])
            .iter()
            .zip(list(&copy["items"]))
        {
            assert_eq!(scope["portableId"], item["portableId"]);
            assert_eq!(scope["key"], item["key"]);
        }
        HOST.with_borrow_mut(|h| *h = None);
    }
    Ok(())
}

#[test]
fn legacy_mapping_is_explicit_and_remote_tampering_invalidates_review() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let remote = root.join("old.git");
    git(
        &root,
        &["init", "--template=", "--bare", "-b", "main", "old.git"],
    )?;
    git(&root, &["clone", "old.git", "work"])?;
    let work = root.join("work");
    fs::create_dir_all(work.join("myskills/skills/legacy"))?;
    fs::create_dir_all(work.join("myskills/.myskills"))?;
    let doc = json!({"format":1,"skills":{"legacy":{"SKILL.md":["100644",sha(b"# old")]}}});
    fs::write(
        work.join("myskills/.myskills/manifest.json"),
        serde_json::to_vec(&doc)?,
    )?;
    fs::write(work.join("myskills/skills/legacy/SKILL.md"), "# old")?;
    let publish = || -> Result<()> {
        git(&work, &["add", "."])?;
        git(&work, &["commit", "--no-gpg-sign", "-m", "update"])?;
        git(&work, &["push", "origin", "main"])?;
        Ok(())
    };
    publish()?;
    let data = root.join("other");
    let url = tmp
        .path()
        .join("old.git")
        .to_string_lossy()
        .replace('\\', "/");
    let repo = handle("connect", &json!({"url":url}), &data, &[])?["repo"]["id"].clone();
    let oid = git(&remote, &["rev-parse", "main"])?;
    let call = |action: &str, b: &Value| handle(action, b, &data, &[]);
    let selected = json!({"repo":repo,"oid":oid,"keys":["legacy"]});
    assert!(call("restore", &selected).is_err());
    let review = call("restorePreview", &selected)?;
    assert_eq!(review["rows"][0]["legacy"], true);
    assert_eq!(review["rows"][0]["coverage"]["status"], "unknown");
    assert!(call("restore",&json!({"repo":repo,"token":review["token"],"confirm":true,"mapping":{"legacy":"../../outside"}})).is_err());
    assert!(!data.join("drafts").exists());
    let confirm = |review: &Value| {
        call(
            "restore",
            &json!({"repo":repo,"token":review["token"],"confirm":true,"mapping":{"legacy":"文档处理"}}),
        )
    };
    let review = call("restorePreview", &selected)?;
    fs::write(
        work.join("myskills/skills/legacy/SKILL.md"),
        "# edited outside the manifest",
    )?;
    publish()?;
    assert!(confirm(&review).is_err());
    let current = git(&remote, &["rev-parse", "main"])?;
    assert!(
        call(
            "restorePreview",
            &json!({"repo":repo,"current":true,"oid":current,"keys":["legacy"]})
        )
        .is_err()
    );
    let historical = call("restorePreview", &selected)?;
    let result = confirm(&historical)?;
    assert_eq!(result["items"][0]["slug"], "文档处理");
    assert_eq!(
        fs::read_to_string(Path::new(field(&result, "path")).join("文档处理/SKILL.md"))?,
        "# old"
    );
    Ok(())
}

#[test]
fn conflict_review_forks_full_package_and_keeps_remote_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let url = setup(tmp.path(), true)?;
    let a = root.join("a");
    let b = root.join("b");
    let make = |dir: &Path, rev: &str| -> Result<Value> {
        fs::create_dir_all(dir)?;
        fs::write(dir.join("SKILL.md"), format!("# shared\n{rev}"))?;
        fs::write(dir.join("exec.sh"), "echo hello")?;
        fs::write(dir.join(format!("{rev}.txt")), rev)?;
        Ok(json!({"id":"s","slug":"shared","locations":[{"path":dir,"agent":"Codex"}]}))
    };
    let sa = [make(&root.join("source-a"), "upstream")?];
    let sb = [make(&root.join("source-b"), "local")?];
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            root.join("source-b/exec.sh"),
            fs::Permissions::from_mode(0o755),
        )?;
    }
    let ra=handle("create",&json!({"name":"skills","provider":"GitHub","confirm":true,"login":"tester","scope":[{"id":"s"}]}),&a,&sa)?["repo"]["id"].clone();
    let p = handle("preview", &json!({"repo":ra}), &a, &sa)?;
    let receipt = handle("apply", &json!({"repo":ra,"token":p["token"]}), &a, &sa)?;
    let rb =
        handle("connect", &json!({"url":url,"scope":[{"id":"s"}]}), &b, &sb)?["repo"]["id"].clone();
    let call = |action: &str, bdy: &Value| handle(action, bdy, &b, &sb);
    let p = call("preview", &json!({"repo":rb}))?;
    let row = &p["rows"][0];
    assert_eq!(row["state"], "双方差异");
    let changes: HashSet<_> = list(&row["differences"])
        .iter()
        .map(|d| field(d, "kind"))
        .collect();
    for kind in ["added", "removed", "changed"] {
        assert!(changes.contains(kind));
    }
    #[cfg(unix)]
    assert!(changes.contains("chmod"));
    let fork =
        json!({"repo":rb,"expectedHead":p["head"],"keepBoth":{"s":[row["local"],row["remote"]]}});
    let chosen = call("preview", &fork)?;
    let forked = &chosen["rows"][0];
    assert_eq!(forked["state"], "已选保留两份");
    assert_ne!(forked["publishKey"], row["key"]);
    let apply = |review: &Value| call("apply", &json!({"repo":rb,"token":review["token"]}));
    with_host(|h| h.interrupt = true);
    assert!(apply(&chosen).is_err());
    with_host(|h| h.interrupt = false);
    let remote = root.join("remote.git");
    assert_eq!(git(&remote, &["rev-parse", "main"])?, receipt["head"]);
    let chosen = call("preview", &fork)?;
    fs::write(root.join("source-b/SKILL.md"), "edited again")?;
    assert!(apply(&chosen).is_err());
    fs::write(root.join("source-b/SKILL.md"), "# shared\nlocal")?;
    let receipt = apply(&call("preview", &fork)?)?;
    assert_eq!(receipt["pushed"], true);
    assert!(call("preview", &fork).is_err());
    let status = call("status", &json!({}))?;
    assert_eq!(status["repos"][0]["scope"][0]["key"], forked["publishKey"]);
    let raw = git(&remote, &["show", "main:myskills/.myskills/manifest.json"])?;
    let doc = inspect_manifest(raw.as_bytes())?;
    let packages = &doc["packages"];
    assert_eq!(packages.as_object().unwrap().len(), 2);
    assert_eq!(packages["shared"]["digest"], row["remote"]);
    assert_eq!(
        packages[field(forked, "publishKey")]["digest"],
        row["local"]
    );
    assert_eq!(
        git(
            &remote,
            &["show", "main:myskills/skills/shared/upstream.txt"]
        )?,
        "upstream"
    );
    assert_eq!(
        call("preview", &json!({"repo":rb}))?["rows"][0]["state"],
        "已一致"
    );
    HOST.with_borrow_mut(|h| *h = None);
    Ok(())
}
