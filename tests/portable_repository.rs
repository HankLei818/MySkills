use anyhow::Result;
use myskills::repository::{binding, handle, inspect_manifest, rehearsed};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn portable_repository_rehearsal_never_crosses_connections_or_platforms() -> Result<()> {
    let mut r = json!({"id":"repo", "provider":"GitLab", "host":"gitlab.com", "name":"user/backup",
                       "url":"https://gitlab.com/user/backup.git","branch":"main","path":"skills",
                       "private":true,"platformId":912,"mode":"backup","scope":[]});
    assert!(!rehearsed(&r));
    r["lastRestore"] = json!(1);
    r["restoredHead"] = json!("a".repeat(40));
    r["restoreBinding"] = json!(binding(&r));
    assert!(rehearsed(&r));
    for field in [
        "id",
        "provider",
        "host",
        "name",
        "url",
        "branch",
        "path",
        "private",
        "platformId",
    ] {
        let mut changed = r.clone();
        changed[field] = Value::Null;
        assert!(!rehearsed(&changed), "{field}");
    }
    let tmp = tempfile::tempdir()?;
    let git = tmp.path().join("git");
    fs::create_dir_all(git.join("repo"))?;
    let request = json!({"repo":"repo","expectedBinding":binding(&r)});
    for field in ["lastRestore", "metadata", "platformId", "private"] {
        let mut changed = r.clone();
        changed[field] = if field == "metadata" {
            json!(true)
        } else {
            Value::Null
        };
        fs::write(
            git.join("connections.json"),
            serde_json::to_vec(&[changed])?,
        )?;
        let error = handle("preview", &request, tmp.path(), &[]).unwrap_err();
        assert!(error.to_string().contains("演练"), "{error}");
    }
    Ok(())
}

#[test]
fn portable_repository_legacy_mapping_and_manifest_validation_are_offline() -> Result<()> {
    let entries = json!({"SKILL.md":["100644", digest(b"# Example")],
                           "scripts/run.sh":["100755",digest(b"echo ok")]});
    let legacy = json!({"format":1,"skills":{"example":entries}});
    let legacy = inspect_manifest(&serde_json::to_vec(&legacy)?)?;
    assert_eq!(legacy["packages"]["example"]["legacy"], true);
    assert_eq!(legacy["coverage"]["example"]["status"], "unknown");
    let mut v2 = json!({"format":2,"skills":{"example":entries},"packages":{"example":{
        "portableId":"a".repeat(32),"slug":"中文 示例","dependencies":["scripts/run.sh"],
        "digest":digest(&serde_json::to_vec(&entries)?),"group":"办公","tags":["周报"]}}});
    let doc = inspect_manifest(&serde_json::to_vec(&v2)?)?;
    assert_eq!(doc["packages"]["example"]["slug"], "中文 示例");
    for (key, value) in [
        ("slug", json!("../escape")),
        ("slug", json!("C:\\Users\\secret")),
        ("portableId", json!("device-user")),
        ("group", json!("/Users/test/secret")),
        ("tags", json!(["区分", "区分"])),
        ("dependencies", json!([])),
        ("digest", json!("b".repeat(64))),
    ] {
        let mut bad = v2.clone();
        bad["packages"]["example"][key] = value;
        assert!(
            inspect_manifest(&serde_json::to_vec(&bad)?).is_err(),
            "{key}"
        );
    }
    v2["skills"]["example"]["scripts/run.sh"][0] = json!("120000");
    assert!(inspect_manifest(&serde_json::to_vec(&v2)?).is_err());
    Ok(())
}
