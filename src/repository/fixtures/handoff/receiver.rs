//! The receiver persists its own receipts. Transfer no index, login, home
//! directory or local receipt to another machine.
use super::*;
use exchange::Packet;
use migration::{progress, rollback, targets};

fn draft(db: &Store, item: &Value) -> Result<PathBuf> {
    let batch = field(item, "batch");
    ensure!(
        portable::portable_id(batch) && item["slug"] == NAME,
        INVALID
    );
    let path = db.data.join("drafts").join(batch).join(NAME);
    ensure!(
        item["path"] == json!(path) && item["id"] == catalog::key(&path.to_string_lossy()),
        INVALID
    );
    Ok(path)
}
fn other(db: &Store) -> PathBuf {
    db.home.join(".pi/agent/skills").join(NAME)
}
fn selected(db: &Store) -> PathBuf {
    db.home.join(".codex/skills").join(NAME)
}
fn combined(path: &Path) -> Result<()> {
    ensure!(
        input(&path.join(ENTRY), 512)? == UPDATED && input(&path.join(SCRIPT), 512)? == LOCAL,
        INVALID
    );
    Ok(())
}

fn preflight(db: &Store, item: &Value, expected_executable: bool) -> Result<()> {
    let check = targets(db, item, "Codex", NAME)?;
    ensure!(
        check["state"] == "free"
            && check["draft"] == "verified"
            && check["scriptRisk"] == false
            && check["executable"] == u64::from(expected_executable)
            && !selected(db).try_exists()?,
        INVALID
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(draft(db, item)?.join(SCRIPT))?
            .permissions()
            .mode();
        ensure!((mode & 0o111 != 0) == expected_executable, INVALID);
    }
    Ok(())
}

fn retrieve(db: &Store, url: &str, packet: &Packet) -> Result<Value> {
    let report = handle("connect", &json!({"url":url,"mode":"pull"}), &db.data, &[])?;
    let repo = &report["repo"]["id"];
    ensure!(report["repo"]["head"] == packet.head, INVALID);
    let request = json!({"repo":repo,"oid":packet.base,"keys":[NAME]});
    let preview = handle("restorePreview", &request, &db.data, &[])?;
    let body = json!({"repo":repo,"token":preview["token"],"confirm":true});
    let restored = handle("restore", &body, &db.data, &[])?;
    let base = one(&restored["items"])?;
    let path = draft(db, base)?;
    preflight(db, base, packet.executable)?;
    ensure!(
        input(&path.join(ENTRY), 512)? == INITIAL && input(&path.join(SCRIPT), 512)? == OLD,
        INVALID
    );

    // B edits only the script, while A has edited only the instructions.
    fs::write(path.join(SCRIPT), LOCAL)?;
    let skills = db.inventory()?;
    let call = |action, body: Value| handle(action, &body, &db.data, &skills);
    let id = &base["id"];
    call(
        "configure",
        json!({"repo":repo,"mode":"pull","scope":[{"id":id}]}),
    )?;
    let diff = call("preview", json!({"repo":repo}))?;
    let row = one(&diff["rows"])?;
    let merge = call(
        "mergePreview",
        json!({"repo":repo,"id":id,"expectedHead":packet.head,"local":row["local"],"remote":row["remote"]}),
    )?;
    ensure!(
        merge["baseOid"] == packet.base
            && merge["head"] == packet.head
            && merge["complete"] == true
            && merge["permissionsKnown"] == cfg!(unix),
        INVALID
    );
    // A Windows receiver may not be able to compare executable bits. The
    // explicit choices select the same whole files on every platform.
    let choices = json!({(ENTRY):"remote",(SCRIPT):"local"});
    let merged = call(
        "mergeDraft",
        json!({"repo":repo,"token":merge["token"],"choices":choices,"confirm":true}),
    )?;
    let result = draft(db, &merged)?;
    preflight(db, &merged, cfg!(unix) && packet.executable)?;
    combined(&result)?;
    ensure!(
        result != path
            && input(&path.join(ENTRY), 512)? == INITIAL
            && input(&path.join(SCRIPT), 512)? == LOCAL,
        INVALID
    );
    ensure!(!selected(db).try_exists()?, INVALID);
    Ok(
        json!({"pin":packet.pin,"id":merged["id"],"batch":merged["batch"],
        "draft":manage::package_stamp(&result)?,"other":manage::package_stamp(&other(db))?}),
    )
}

fn status(db: &Store, saved: &Value) -> Result<Value> {
    let report = progress(db)?;
    let mut rows = list(&report["receipts"])
        .iter()
        .filter(|r| r["draftId"] == saved["id"]);
    let row = rows.next().context(INVALID)?;
    ensure!(
        rows.next().is_none() && row["merged"] == true && row["op"] == saved["batch"],
        INVALID
    );
    let path = draft(db, &row["item"])?;
    combined(&path)?;
    ensure!(saved["draft"] == manage::package_stamp(&path)?, INVALID);
    ensure!(
        saved["other"] == manage::package_stamp(&other(db))?
            && input(&other(db).join(ENTRY), 512)? == OTHER,
        INVALID
    );
    Ok(row.clone())
}

fn open(root: &Path, packet: &Packet) -> Result<(Store, Value)> {
    let dir = root.join("receiver");
    let state: Value = serde_json::from_slice(&input(&dir.join("prepared.json"), 1024)?)?;
    ensure!(
        state["pin"] == packet.pin && dir.join("data/index.sqlite3").is_file(),
        INVALID
    );
    Ok((workspace(&dir)?, state))
}

fn verify_install(db: &Store, saved: &Value, reverted: bool) -> Result<()> {
    let row = status(db, saved)?;
    let expected = if reverted { "reverted" } else { "deployed" };
    ensure!(row["stage"] == expected && row["agent"] == "Codex", INVALID);
    let receipt = db.home.parent().context(INVALID)?.join("deployed.json");
    let deployed: Value = serde_json::from_slice(&input(&receipt, 512)?)?;
    let records = db.load()?;
    let mut installs = records
        .changes
        .iter()
        .filter(|op| op["migration"] == row["op"]);
    let op = installs.next().context(INVALID)?;
    ensure!(
        installs.next().is_none() && op["op"] == deployed["undo"] && op["undone"] == reverted,
        INVALID
    );
    ensure!(manage::interrupted(db)?.is_empty(), INVALID);
    let target = selected(db);
    if reverted {
        ensure!(!target.try_exists()? && row["undoOp"].is_null(), INVALID);
    } else {
        combined(&target)?;
        let check = targets(db, &row["item"], "Codex", NAME)?;
        ensure!(
            check["state"] == "occupied"
                && check["content"] == "same"
                && check["permissions"] == if cfg!(unix) { "same" } else { "unknown" },
            INVALID
        );
        ensure!(
            row["undoOp"] == op["op"] && deployed["stamp"] == manage::package_stamp(&target)?,
            INVALID
        );
    }
    Ok(())
}

pub(super) fn receive(root: &Path, packet: &Packet) -> Result<()> {
    let dir = root.join("receiver");
    if !dir.try_exists()? {
        fs::create_dir(&dir)?;
        let url = exchange::import(&dir, packet)?;
        let db = workspace(&dir)?;
        fs::create_dir_all(other(&db))?;
        write(&other(&db).join(ENTRY), OTHER)?;
        let state = retrieve(&db, &url, packet)?;
        write(&dir.join("prepared.json"), &serde_json::to_vec(&state)?)?;
    }
    let (db, saved) = open(root, packet)?;
    let before = status(&db, &saved)?;
    if before["stage"] == "reverted" {
        return verify_install(&db, &saved, true);
    }
    if before["stage"] == "retrieved" {
        ensure!(
            !selected(&db).try_exists()? && !dir.join("deployed.json").try_exists()?,
            INVALID
        );
        let skills = db.inventory()?;
        let source = skills
            .iter()
            .find(|s| s["id"] == saved["id"])
            .context(INVALID)?;
        manage::install(&db, source, "Codex")?;
    }
    let received = status(&db, &saved)?;
    ensure!(
        received["stage"] == "deployed" && received["undoOp"].is_string(),
        INVALID
    );
    let receipt = dir.join("deployed.json");
    if !receipt.try_exists()? {
        let installed =
            json!({"stamp":manage::package_stamp(&selected(&db))?,"undo":received["undoOp"]});
        write(&receipt, &serde_json::to_vec(&installed)?)?;
    }
    verify_install(&db, &saved, false)
}

pub(super) fn revert(root: &Path, packet: &Packet) -> Result<()> {
    let (db, saved) = open(root, packet)?;
    let current = status(&db, &saved)?;
    if current["stage"] != "reverted" {
        verify_install(&db, &saved, false)?;
        rollback(&db, field(&current, "op"), field(&current, "undoOp"))?;
    }
    verify_install(&db, &saved, true)
}
pub(super) fn verify(root: &Path, packet: &Packet) -> Result<()> {
    let (db, saved) = open(root, packet)?;
    verify_install(&db, &saved, true)
}
