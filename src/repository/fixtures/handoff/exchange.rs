//! Validate the entire allowlisted tree and its history, not just the outer
//! checksums. The receiving job obtains the manifest digest independently.
use super::*;

const BUNDLE: &str = "../validated.bundle";
const LIMIT_BYTES: u64 = 128 * 1024;
const BRANCH: &str = "refs/heads/main";

pub(super) struct Packet {
    pub base: String,
    pub head: String,
    pub pin: String,
    pub executable: bool,
    bytes: Vec<u8>,
}
fn valid_oid(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn manifest(base: &str, head: &str, executable: bool, bundle: &[u8]) -> Result<Vec<u8>> {
    ensure!(valid_oid(base) && valid_oid(head) && base != head, INVALID);
    Ok(serde_json::to_vec(
        &json!({"format":1,"base":base,"head":head,
        "executable":executable,"sha256":sha(bundle)}),
    )?)
}

pub(super) fn read(root: &Path, pin: &str) -> Result<Packet> {
    let dir = root.join("exchange");
    ensure!(fs::read_dir(&dir)?.count() == 2, INVALID);
    let raw = input(&dir.join("manifest.json"), 512)?;
    ensure!(sha(&raw) == pin, INVALID);
    let doc: Value = serde_json::from_slice(&raw)?;
    let (base, head) = (field(&doc, "base"), field(&doc, "head"));
    let executable = doc["executable"].as_bool().context(INVALID)?;
    let bytes = input(&dir.join("skills.bundle"), LIMIT_BYTES)?;
    ensure!(raw == manifest(base, head, executable, &bytes)?, INVALID);
    ensure!(
        bytes.starts_with(format!("# v2 git bundle\n{head} {BRANCH}\n\nPACK").as_bytes()),
        INVALID
    );
    Ok(Packet {
        base: base.into(),
        head: head.into(),
        pin: pin.into(),
        executable,
        bytes,
    })
}

fn publish(db: &Store, id: &Value) -> Result<String> {
    let skills = db.inventory()?;
    let review = handle("preview", &json!({"repo":id}), &db.data, &skills)?;
    let row = one(&review["rows"])?;
    ensure!(
        row["ready"] == true && row["coverage"]["status"] == "complete",
        INVALID
    );
    let receipt = handle(
        "apply",
        &json!({"repo":id,"token":review["token"]}),
        &db.data,
        &skills,
    )?;
    ensure!(receipt["pushed"] == true, INVALID);
    Ok(field(&receipt, "head").into())
}

pub(super) fn export(root: &Path) -> Result<String> {
    let source = root.join("source");
    let receipt = source.join("origin.json");
    if receipt.try_exists()? {
        let info: Value = serde_json::from_slice(&input(&receipt, 512)?)?;
        let pin = field(&info, "pin");
        read(root, pin)?;
        return Ok(pin.into());
    }
    ensure!(fs::read_dir(root)?.next().is_none(), INVALID);
    fs::create_dir(&source)?;
    setup(&source, true)?;
    let db = workspace(&source)?;
    let path = db.home.join(".codex/skills").join(NAME);
    fs::create_dir_all(path.join("scripts"))?;
    write(&path.join(ENTRY), INITIAL)?;
    write(&path.join(SCRIPT), OLD)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path.join(SCRIPT), fs::Permissions::from_mode(0o700))?;
    }
    let skills = db.inventory()?;
    let [skill] = skills.as_slice() else {
        bail!(INVALID)
    };
    ensure!(skill["slug"] == NAME, INVALID);
    let body = json!({"provider":"GitHub","name":"skills","confirm":true,"login":"tester","scope":[{"id":skill["id"]}]});
    let repo = handle("create", &body, &db.data, &skills)?;
    let id = &repo["repo"]["id"];
    let base = publish(&db, id)?;
    fs::write(path.join(ENTRY), UPDATED)?;
    let head = publish(&db, id)?;
    let bare = source.join("remote.git");
    let temp = source.join("packet");
    fs::create_dir(&temp)?;
    git(
        &bare,
        &[
            "bundle",
            "create",
            "--version=2",
            "../packet/skills.bundle",
            BRANCH,
        ],
    )?;
    let bundle = input(&temp.join("skills.bundle"), LIMIT_BYTES)?;
    let raw = manifest(&base, &head, cfg!(unix), &bundle)?;
    let pin = sha(&raw);
    write(&temp.join("manifest.json"), &raw)?;
    let packet = Packet {
        base,
        head,
        pin: pin.clone(),
        executable: cfg!(unix),
        bytes: bundle,
    };
    validate(&bare, &packet)?;
    write(
        &receipt,
        &serde_json::to_vec(&json!({"pin":pin,"stamp":manage::package_stamp(&path)?}))?,
    )?;
    crate::recovery::move_new(&temp, &root.join("exchange"))?;
    Ok(pin)
}

fn commit(bare: &Path, oid: &str, parent: Option<&str>) -> Result<()> {
    let raw = git(bare, &["cat-file", "commit", oid])?;
    let mut lines = raw.lines();
    ensure!(
        lines
            .next()
            .and_then(|s| s.strip_prefix("tree "))
            .is_some_and(valid_oid),
        INVALID
    );
    if let Some(previous) = parent {
        ensure!(
            lines.next().and_then(|s| s.strip_prefix("parent ")) == Some(previous),
            INVALID
        );
    }
    for role in ["author", "committer"] {
        let prefix = format!("{role} MySkills <myskills@localhost> ");
        let date = lines
            .next()
            .and_then(|s| s.strip_prefix(&prefix))
            .context(INVALID)?;
        let (time, zone) = date.split_once(' ').context(INVALID)?;
        ensure!(
            time.parse::<u64>().is_ok() && zone.len() == 5 && zone.parse::<i32>().is_ok(),
            INVALID
        );
    }
    ensure!(
        lines.eq(["", "Back up selected skills with MySkills"]),
        INVALID
    );
    Ok(())
}

fn tree(bare: &Path, oid: &str, rule: &[u8], executable: bool) -> Result<String> {
    let paths = git(bare, &["ls-tree", "-r", "--name-only", oid])?;
    ensure!(paths.lines().count() == 3, INVALID);
    let (_, objects, _, packages) = remote(bare, &json!({"path":"myskills"}), oid)?;
    let id = field(&packages[NAME], "portableId");
    ensure!(portable::portable_id(id), INVALID);
    let mode = if executable { "100755" } else { "100644" };
    let files = Files::from([
        (ENTRY.into(), ("100644".into(), rule.to_vec())),
        (SCRIPT.into(), (mode.into(), OLD.to_vec())),
    ]);
    let entries: Entries = files
        .iter()
        .map(|(p, (mode, b))| (p.clone(), (mode.clone(), sha(b))))
        .collect();
    ensure!(read_pack(bare, &objects, NAME, &entries)? == files, INVALID);
    let digest = sha(&serde_json::to_vec(&entries)?);
    let labels = portable::package(&json!({"slug":NAME}), id, &digest, &entries, false)?;
    let coverage = coverage::Exclusions::default().report(&digest, true);
    let exact = json!({"format":2,"skills":{(NAME):entries},"coverage":{(NAME):coverage},"packages":{(NAME):labels}});
    let (_, manifest) = objects.get(MANIFEST).context(INVALID)?;
    ensure!(
        blob(bare, manifest)? == serde_json::to_vec(&exact)?,
        INVALID
    );
    Ok(id.to_owned())
}

fn validate(bare: &Path, packet: &Packet) -> Result<()> {
    let history = git(bare, &["rev-list", "--parents", BRANCH])?;
    ensure!(
        history == format!("{} {}\n{}", packet.head, packet.base, packet.base),
        INVALID
    );
    commit(bare, &packet.base, None)?;
    commit(bare, &packet.head, Some(&packet.base))?;
    ensure!(
        tree(bare, &packet.base, INITIAL, packet.executable)?
            == tree(bare, &packet.head, UPDATED, packet.executable)?,
        INVALID
    );
    ensure!(
        git(bare, &["fsck", "--strict", "--no-reflogs", "--unreachable"])?.is_empty(),
        INVALID
    );
    Ok(())
}

pub(super) fn import(dir: &Path, packet: &Packet) -> Result<String> {
    // Pass Git our verified bytes, even if the exchange has been replaced.
    write(&dir.join("validated.bundle"), &packet.bytes)?;
    let url = setup(dir, true)?;
    with_host(|host| host.created = true);
    let bare = dir.join("remote.git");
    git(&bare, &["bundle", "verify", BUNDLE])?;
    git(
        &bare,
        &[
            "fetch",
            "--no-tags",
            BUNDLE,
            "refs/heads/main:refs/heads/main",
        ],
    )?;
    validate(&bare, packet)?;
    Ok(url)
}

pub(super) fn verify(root: &Path, packet: &Packet) -> Result<()> {
    let scratch = tempfile::tempdir_in(root)?;
    import(scratch.path(), packet)?;
    let source = root.join("source");
    if source.try_exists()? {
        let info: Value = serde_json::from_slice(&input(&source.join("origin.json"), 512)?)?;
        let path = source.join("home/.codex/skills").join(NAME);
        ensure!(
            info["pin"] == packet.pin && info["stamp"] == manage::package_stamp(&path)?,
            INVALID
        );
        ensure!(
            input(&path.join(ENTRY), 512)? == UPDATED && input(&path.join(SCRIPT), 512)? == OLD,
            INVALID
        );
    }
    Ok(())
}
