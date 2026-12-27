#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use eframe::egui;
use myskills::store::{Progress, Store, default_data};
use std::{env, path::PathBuf, sync::Arc};
mod commands;
mod ui;

fn main() -> Result<()> {
    if env::args_os()
        .skip(1)
        .any(|v| v == "--check-report" || v == "--markdown")
    {
        std::process::exit(commands::check_report(
            &env::args_os().skip(1).collect::<Vec<_>>(),
        ));
    }
    let args: Vec<_> = env::args().collect();
    let option = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|p| PathBuf::from(&p[1]))
    };
    let has = |flag: &str| args.iter().any(|x| x == flag);
    if has("--version") {
        println!("MySkills {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if let Some(i) = args.iter().position(|v| v == "--help" || v == "-h") {
        println!(
            "{}",
            commands::help(args.get(i + 1).map_or("", String::as_str))
        );
        return Ok(());
    }
    for flag in [
        "--data",
        "--home",
        "--view",
        "--skill",
        "--evaluate",
        "--days",
        "--agent",
    ] {
        if let Some(index) = args.iter().position(|v| v == flag) {
            anyhow::ensure!(
                args.get(index + 1)
                    .is_some_and(|v| !v.trim().is_empty() && !v.starts_with("--"))
                    && !args[index + 1..].iter().any(|v| v == flag),
                "请为 {flag} 指定一个值，且不要重复提供参数"
            );
        }
    }
    let home = option("--home")
        .or_else(std::env::home_dir)
        .context("找不到用户目录")?;
    let data = option("--data").unwrap_or_else(|| default_data(&home));
    if let Some(report) = commands::maintenance(&args, &data)? {
        println!("{report}");
        return Ok(());
    }
    if has("--compare-packages") {
        let [left, right] = commands::package_pair(&args)?;
        let store = Store::new(home, data)?;
        println!("{}", commands::package_changes(&store, left, right)?);
        return Ok(());
    }
    let store = Store::new(home.clone(), data.clone());
    if has("--scan")
        || has("--status")
        || has("--events")
        || has("--tasks")
        || has("--capabilities")
        || has("--governance")
        || has("--health")
        || has("--evaluate")
    {
        let store = store?;
        if has("--scan") {
            store.scan(Arc::new(Progress::default()))?;
        }
        let ds = store.load()?;
        if has("--evaluate") {
            let file = option("--evaluate").context("请指定本机脱敏任务 JSON 文件")?;
            let records = myskills::evaluation::from_file(&file)?;
            println!("{}", myskills::evaluation::compare(&ds, &records)?);
            return Ok(());
        }
        if has("--health") {
            let report = myskills::health::coverage(&ds, 24, None);
            let feedback = myskills::suggestions::feedback_report(&store, &ds)?;
            println!(
                "{}",
                serde_json::json!({
                    "total":report["total"], "sampled":report["sampled"], "omitted":report["omitted"],
                    "eligible":report["eligible"], "uncertain":report["uncertain"], "retained":report["retained"],
                    "disabled":report["disabled"], "missing":report["missing"], "outcomes":report["outcomes"],
                    "reviewed":report["reviewed"], "labeled":report["labeled"], "reworked":report["reworked"],
                    "strata":report["strata"].as_array().map(Vec::len),
                    "feedback":feedback
                })
            );
            return Ok(());
        }
        if has("--governance") {
            println!("{}", myskills::recovery::impact::summary(&store, &ds)?);
            return Ok(());
        }
        if has("--capabilities") {
            let name = args
                .windows(2)
                .find(|a| a[0] == "--skill")
                .map_or("", |a| a[1].as_str());
            let agents = if ds.config["assistant"] != "" {
                myskills::advisor::discovery::discover(&store.home)
            } else {
                vec![]
            };
            let installed = agents.iter().map(|a| a.kind.name()).collect::<Vec<_>>();
            println!(
                "{}",
                myskills::capabilities::snapshot(&ds, name, &installed)
            );
            return Ok(());
        }
        if has("--tasks") {
            println!("{}", ds.tasks.metrics(&ds.sessions));
            return Ok(());
        }
        if has("--events") {
            let arg = |flag: &str| {
                args.windows(2)
                    .find(|a| a[0] == flag)
                    .map(|a| a[1].as_str())
            };
            let days: i64 = arg("--days").unwrap_or("0").parse()?;
            anyhow::ensure!(
                (0..=36600).contains(&days),
                "请指定有效的自然日数，0 表示全部历史"
            );
            let report = myskills::evidence::export(&ds, days, arg("--skill"), arg("--agent"));
            println!("{report}");
            return Ok(());
        }
        let mut sources = std::collections::BTreeMap::<String, usize>::new();
        for r in &ds.sessions {
            *sources
                .entry(r["agent"].as_str().unwrap_or("").to_string())
                .or_default() += 1
        }
        let events = ds
            .sessions
            .iter()
            .flat_map(|r| r["events"].as_array().into_iter().flatten())
            .count();
        println!(
            "{}",
            serde_json::json!({"skills":ds.skills.len(),"sessions":ds.sessions.len(),"events":events,"agents":sources,"status":ds.status})
        );
        return Ok(());
    }
    let initial = store.and_then(|db| db.load().map(|dataset| (db, dataset)));
    let value = |arg: &str| args.windows(2).find(|p| p[0] == arg).map(|p| p[1].clone());
    let view = value("--view").unwrap_or_default();
    let skill = value("--skill");
    let size = if has("--compact") {
        [960., 660.]
    } else {
        [1360., 868.]
    };
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size(size)
        .with_min_inner_size([960.0, 660.0])
        .with_icon(ui::icon());
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let scan = !has("--no-scan") && !matches!(view.as_str(), "privacy" | "snapshots");
    eframe::run_native(
        "MySkills",
        options,
        Box::new(move |cc| {
            let (store, dataset) = match initial {
                Ok(ready) => ready,
                Err(e) => return Ok(Box::new(ui::Recovery::new(&cc.egui_ctx, home, data, e))),
            };
            let mut app = ui::App::new(&cc.egui_ctx, store, dataset, scan);
            app.start_at(&view, skill.as_deref());
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
