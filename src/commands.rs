//! Maintenance commands run before initializing a Store. Inspecting a broken
//! directory or validating an archive must not create or upgrade a database.
use anyhow::{Context, Result, ensure};
use myskills::{migration, privacy};
use std::path::Path;

/// This command cannot initialize a workspace, launch clients or run maintenance.
/// Accept OS paths directly. Decoder and file errors must never echo untrusted text.
pub(super) fn check_report(args: &[std::ffi::OsString]) -> i32 {
    use myskills::share;
    use std::io::{self, Write};
    let (args, markdown) = match args {
        [rest @ .., option] if option == "--markdown" => (rest, true),
        _ => (args, false),
    };
    let bytes = match args {
        [flag, path] if flag == "--check-report" && path == "-" => {
            share::read_bounded(io::stdin().lock())
        }
        [flag, path]
            if flag == "--check-report"
                && !path.is_empty()
                && !path.as_encoded_bytes().starts_with(b"--") =>
        {
            share::read_file(Path::new(path))
        }
        _ => Err(share::Problem::Usage),
    };
    let review = bytes
        .map(|b| share::inspect(&b))
        .unwrap_or_else(share::Review::rejected);
    let mut out = io::stdout().lock();
    let written = if markdown {
        out.write_all(review.markdown().as_bytes())
    } else {
        writeln!(out, "{}", review.summary())
    };
    if written.and_then(|_| out.flush()).is_err() {
        return 3;
    }
    i32::from(review.exit_code())
}

/// Help must also work when the index is missing or damaged.
pub(super) fn help(code: &str) -> String {
    use myskills::i18n::{Locale, in_locale, tr};
    use std::fmt::Write;

    in_locale(Locale::from_code(code), || {
        let mut help = tr("MySkills · 原生技能工作台").to_owned();
        for (flags, explanation) in [
            ("--data <dir>", "指定本机数据目录"),
            ("--home <dir>", "指定 Agent 根目录"),
            ("--view <name>", "打开指定页面"),
            ("--no-scan", "跳过启动扫描与计划任务"),
            ("--scan", "扫描已保存的来源"),
            ("--evaluate <task.json>", "在本机对照推荐"),
            ("--check-report <path|->", "离线核对用例包，输出 JSON 摘要"),
            (
                "--check-report <path|-> --markdown",
                "离线核对并输出 Markdown 摘要",
            ),
            (
                "--compare-packages <left-id> <right-id>",
                "只读对比索引中的同名技能包",
            ),
            ("--diagnostics", "输出脱敏诊断，不更改索引"),
            ("--snapshot <new-dir>", "创建本机数据快照"),
            ("--verify-snapshot <dir>", "核验完整性并预演恢复"),
            (
                "--restore-snapshot <dir> --data <new-dir>",
                "恢复到新目录，保留原数据",
            ),
            ("--version", "查看版本"),
            ("--help [en|zh-CN|pt-BR|fr|ko|ja]", "查看命令行帮助"),
        ] {
            write!(help, "\n  {flags:<44}{}", tr(explanation)).unwrap();
        }
        help.push_str(
            "\n  --status | --events | --tasks | --capabilities | --governance | --health",
        );
        help
    })
}

/// Use the same indexed locations as the picker. Neither operand is a path.
pub(super) fn package_pair(args: &[String]) -> Result<[&str; 2]> {
    let mut parts = args.iter().skip(1);
    let mut pair = None;
    let want =
        "Use --compare-packages with two installation IDs from --capabilities --skill <name>.";
    while let Some(flag) = parts.next() {
        match flag.as_str() {
            "--home" | "--data" => {
                path_value(parts.next())?;
            }
            "--compare-packages" if pair.is_none() => {
                let ids = [
                    parts.next().context(want)?.as_str(),
                    parts.next().context(want)?.as_str(),
                ];
                ensure!(
                    ids.iter()
                        .all(|s| s.len() == 20 && s.bytes().all(|c| c.is_ascii_hexdigit())),
                    want
                );
                pair = Some(ids);
            }
            _ => anyhow::bail!(want),
        }
    }
    pair.context(want)
}

pub(super) fn package_changes(
    store: &myskills::store::Store,
    left: &str,
    right: &str,
) -> Result<serde_json::Value> {
    use myskills::organize::diff::{Relation, compare};
    use serde_json::json;
    let data = store.load()?;
    let report = compare(store, &data, left, right)?;
    let relation = match report.relation {
        Relation::SameTarget => "same-target",
        Relation::Identical => "identical",
        Relation::Different => "different",
    };
    let files = report.diff.files.iter().map(|file| {
        let signature = |sig:&myskills::manage::FileSignature| json!({"bytes":sig.bytes,"executable":sig.executable});
        json!({"path":myskills::catalog::redact(&file.path), "before":file.before.as_ref().map(signature),
            "after":file.after.as_ref().map(signature), "contentChanged":file.content_changed(),
            "permissionChanged":file.permission_changed()})
    }).collect::<Vec<_>>();
    Ok(
        json!({"relation":relation, "locations":[report.left_locations,report.right_locations],
        "unchanged":report.diff.unchanged, "changes":files}),
    )
}

const OPERATIONS: [&str; 4] = [
    "--snapshot",
    "--verify-snapshot",
    "--restore-snapshot",
    "--diagnostics",
];

fn path_value(s: Option<&String>) -> Result<&Path> {
    s.filter(|v| !v.trim().is_empty() && !v.starts_with("--"))
        .map(Path::new)
        .context("请指定有效的目录路径")
}
pub(super) fn maintenance(args: &[String], data: &Path) -> Result<Option<serde_json::Value>> {
    let Some(op) = args.iter().find(|s| OPERATIONS.contains(&s.as_str())) else {
        return Ok(None);
    };
    let mut path = None;
    let mut data_set = false;
    let mut operation_set = false;
    let mut parts = args.iter().skip(1);
    while let Some(flag) = parts.next() {
        match flag.as_str() {
            "--data" if !data_set && op != "--verify-snapshot" => {
                path_value(parts.next())?;
                data_set = true;
            }
            _ if flag == op && !operation_set => {
                operation_set = true;
                if flag != "--diagnostics" {
                    path = Some(path_value(parts.next())?);
                }
            }
            _ => anyhow::bail!("请单独执行一次诊断或快照操作，不要同时扫描或打开工作台"),
        }
    }
    if op == "--diagnostics" {
        return Ok(Some(privacy::diagnostics_at(data)?));
    }
    let path = path.context("请指定快照目录")?;
    let report = match op.as_str() {
        "--snapshot" => migration::snapshot(data, path)?,
        "--verify-snapshot" => migration::verify(path)?,
        "--restore-snapshot" => {
            ensure!(data_set, "请用 --data 指定一个尚不存在的恢复目录");
            migration::restore(path, data)?
        }
        _ => unreachable!(),
    };
    Ok(Some(report))
}

#[test]
fn help_uses_english_without_a_workspace_and_keeps_flags_in_all_languages() {
    use myskills::i18n::Locale;
    assert!(help("").starts_with("MySkills · Desktop workspace"));
    assert_eq!(help("unknown"), help("en"));
    for locale in Locale::ALL {
        let message = help(locale.code());
        for flag in OPERATIONS {
            assert!(message.contains(flag));
        }
        assert_eq!(message.contains("指定本机数据目录"), locale == Locale::Zh);
    }
}
