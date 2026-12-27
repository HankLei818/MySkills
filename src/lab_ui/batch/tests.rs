use super::*;
use crate::{
    lab_agent::tests::fixture,
    lab_ui::local::tests::{click, frame},
};
use std::time::Duration;

fn select(screen: &egui::Context, ctx: &Workspace, agent: Agent) -> Result<LabUi> {
    let mut view = LabUi::default();
    view.set_agents(&[
        agent.clone(),
        Agent {
            kind: Kind::Pi,
            path: agent.path.clone(),
        },
        Agent {
            kind: Kind::FreeHand,
            path: agent.path,
        },
    ]);
    frame(screen, &mut view, ctx, 520., vec![]);
    view.begin(ctx.item()?, None);
    Ok(view)
}

fn await_worker(screen: &egui::Context, view: &mut LabUi, ctx: &Workspace) {
    // Each slot writes and reloads the batch before the next one can start.
    while let Some(job) = &view.queue.as_ref().unwrap().job {
        assert!(
            job.started.elapsed() < Duration::from_secs(12),
            "batch slot {} stalled",
            job.index
        );
        std::thread::sleep(Duration::from_millis(5));
        frame(screen, view, ctx, 960., vec![]);
    }
}

#[test]
fn reviewed_queue_never_replays_finished_slots_on_resume() -> Result<()> {
    let (dir, skills, agent, _) = fixture(lab::SWITCH)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    for i in 2..=3 {
        let case=ctx.call("save",json!({"name":format!("核对用例 {i}"),"task":format!("第 {i} 次核对"),"rule":"先回读再验收"}))?;
        ctx.call(
            "freeze",
            json!({"uid":case["case"]["uid"],"rev":1,"reviewed":true}),
        )?;
    }
    let screen = egui::Context::default();
    let mut view = select(&screen, &ctx, agent)?;
    let press = |view: &mut LabUi, caption: &str| click(&screen, view, &ctx, caption);
    press(&mut view, "全选");
    press(&mut view, "Pi");
    let setup = view.setup.as_mut().unwrap();
    setup.repeat = 2;
    setup.timeout = 24;
    assert_eq!(setup.cases.len(), 3);
    assert_eq!(setup.selected_agents(), ["Codex", "Pi"]);
    press(&mut view, "保存并预览输入");
    let q = view.queue.as_mut().unwrap();
    q.simulate = true;
    assert_eq!(q.batch.slots.len(), 24);
    assert_eq!(q.budget, 24);
    assert_eq!(q.batch.plan["timeout"], 24);
    assert!(
        q.batch
            .inputs
            .iter()
            .all(|s| !s.contains("DO_NOT_INCLUDE") && !s.contains("先回读再验收"))
    );
    assert!(q.approval.is_none());
    frame(&screen, &mut view, &ctx, 520., vec![]);
    press(&mut view, "确认发送 24 项");
    let q = view.queue.as_mut().unwrap();
    assert!(q.job.is_none() && q.pending().count() == 24);
    q.budget = 2;
    press(&mut view, "已核对输入、执行端和请求预算");
    press(&mut view, "确认发送 2 项");
    let q = view.queue.as_mut().unwrap();
    assert_eq!(q.job.as_ref().unwrap().index, 0);
    q.pause(false);
    await_worker(&screen, &mut view, &ctx);
    assert_eq!(view.queue.as_ref().unwrap().pending().count(), 23);
    press(&mut view, "未通过");
    view.queue.as_mut().unwrap().decisions[0].evidence = "缺少回读凭据".into();
    press(&mut view, "保存本项验收");
    let q = view.queue.as_ref().unwrap();
    assert_eq!(q.batch.slots[0]["status"], "graded");
    assert!(q.answers[0].is_none());
    press(&mut view, "返回待完成");
    press(&mut view, "查看队列 / 续跑");
    let q = view.queue.as_mut().unwrap();
    q.simulate = true;
    q.budget = 2;
    assert!(q.approval.is_none() && q.selected == 1);
    press(&mut view, "已核对输入、执行端和请求预算");
    press(&mut view, "确认发送 2 项");
    await_worker(&screen, &mut view, &ctx);
    let q = view.queue.as_ref().unwrap();
    assert_eq!(q.pending().count(), 21);
    assert!(q.answers[1].is_some() && q.answers[2].is_some());
    press(&mut view, "返回待完成");
    assert!(view.queue.as_ref().unwrap().leave);
    press(&mut view, "确认放弃未验收回答");
    press(&mut view, "查看队列 / 续跑");
    let q = view.queue.as_mut().unwrap();
    assert_eq!(q.pending().next(), Some(3));
    assert!(q.answers[1].is_none());
    assert_eq!(q.batch.slots[1]["status"], "answered");
    q.decisions[1].outcome = "pass";
    q.decisions[1].evidence = "没有可核对的回答".into();
    assert!(q.grade(&ctx, &view.agents).is_err());
    for index in 1..=2 {
        q.batch.grade(index, "unknown", "离开后回答已移除")?;
    }
    q.reload(&ctx, &view.agents)?;
    q.simulate = true;
    press(&mut view, "已核对输入、执行端和请求预算");
    press(&mut view, "确认发送 21 项");
    await_worker(&screen, &mut view, &ctx);
    let q = view.queue.as_mut().unwrap();
    assert_eq!(q.pending().count(), 0);
    assert!(q.answers[3..].iter().all(Option::is_some));
    assert!(q.batch.slots.iter().all(|s| s["sent"] == true));
    for index in 3..24 {
        q.batch.grade(index, "pass", "已完成回读")?;
    }
    q.reload(&ctx, &view.agents)?;
    press(&mut view, "确认保存报告");
    assert!(view.queue.is_none());
    assert_eq!(list(&view.report["pairs"]).len(), 12);
    assert!(!view.report.to_string().contains("合成回答"));
    Ok(())
}

#[test]
fn workflow_demands_separate_consent_and_never_draws_controlled_rates() -> Result<()> {
    let (dir, skills, agent, _) = fixture(lab::SWITCH)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    let screen = egui::Context::default();
    let mut view = select(&screen, &ctx, agent)?;
    click(&screen, &mut view, &ctx, "FreeHand 普通模式");
    click(&screen, &mut view, &ctx, "保存并预览输入");
    let q = view.queue.as_mut().unwrap();
    assert_eq!(q.batch.plan["agents"], json!(["FreeHand"]));
    assert_eq!(q.batch.plan["workflow"], true);
    q.approval = Some(q.batch.approval(q.budget)?);
    assert!(q.approved_order(&view.agents).is_err());
    q.accept_tools = true;
    assert_eq!(q.approved_order(&view.agents)?, VecDeque::from([0, 1]));
    assert!(q.approved_order(&view.agents[..2]).is_err());
    let plan = q.batch.plan.clone();
    let case = &plan["cases"][0]["uid"];
    let report = json!({"plan":plan,"pairs":[{"case":case,"agent":"FreeHand","repeat":1,"off":{"outcome":"fail","evidence":"仅有写入"},"on":{"outcome":"pass","evidence":"提供回读"}}]});
    let output = screen.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            workflow_report(ui, &report);
        });
    });
    let labels = output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");
    assert!(labels.contains("真实工作流") && labels.contains("提供回读"));
    assert!(!labels.contains("通过率"));
    Ok(())
}

#[test]
fn external_switch_freezes_the_actual_question() -> Result<()> {
    let (dir, skills, agent, _) = fixture(lab::SWITCH)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    for (label, question) in [("自然选择", "selection"), ("完整技能包", "package")] {
        let screen = egui::Context::default();
        let mut view = select(&screen, &ctx, agent.clone())?;
        click(&screen, &mut view, &ctx, "外部实验 · JSON");
        click(&screen, &mut view, &ctx, label);
        let setup = view.setup.as_mut().unwrap();
        setup.first = "Manual".into();
        setup.model = "fixed".into();
        setup.environment = "sandbox".into();
        click(&screen, &mut view, &ctx, "核验并保存计划");
        let plan = &view.status["plans"][0];
        assert_eq!(plan["question"], question);
        assert!(view.queue.is_none() && view.session.is_none());
    }
    Ok(())
}

#[test]
fn a_smaller_batch_requires_new_consent_and_leaves_the_other_five_pending() -> Result<()> {
    let (dir, skills, agent, _) = fixture(lab::SWITCH)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    let extra=ctx.call("save",json!({"name":"empty table","task":"return the columns","rule":"preserve all column names"}))?;
    ctx.call(
        "freeze",
        json!({"uid":extra["case"]["uid"],"rev":1,"reviewed":true}),
    )?;
    let screen = egui::Context::default();
    let mut view = select(&screen, &ctx, agent)?;
    let press = |view: &mut LabUi, caption: &str| click(&screen, view, &ctx, caption);
    let preview = |view: &mut LabUi, agents: usize, repeat: usize, pending: usize| {
        let labels = frame(&screen, view, &ctx, 520., vec![]);
        for expected in [
            msg!(
                "{} 个用例 × {} 个 Agent × 2 组 × {} 次　共 {requests} 次运行",
                2,
                agents,
                repeat,
                pending
            ),
            msg!("本批 {} 次 · 批后剩余 {} 次", 3, pending - 3),
        ] {
            assert!(
                labels.iter().any(|(label, _)| label == &expected),
                "{expected}"
            );
        }
    };
    press(&mut view, "全选");
    view.setup.as_mut().unwrap().batch_limit = Some(3);
    preview(&mut view, 1, 1, 4);
    view.setup.as_mut().unwrap().repeat = 2;
    preview(&mut view, 1, 2, 8);
    press(&mut view, "Pi");
    preview(&mut view, 2, 2, 16);
    press(&mut view, "Pi");
    preview(&mut view, 1, 2, 8);
    press(&mut view, "保存并预览输入");
    let q = view.queue.as_mut().unwrap();
    q.simulate = true;
    assert_eq!(q.batch.plan["batchLimit"], 3);
    assert_eq!(q.budget, 3);
    assert_eq!(q.batch.budget(q.budget), lab::budget(2, 1, 2, 3));
    for locale in crate::i18n::Locale::ALL {
        crate::i18n::in_locale(locale, || {
            frame(&screen, &mut view, &ctx, 480., vec![]);
        });
    }

    let consent = "已核对输入、执行端和请求预算";
    press(&mut view, consent);
    press(&mut view, "取消本批");
    press(&mut view, "确认发送 3 项");
    let q = view.queue.as_ref().unwrap();
    assert!(q.job.is_none() && q.approval.is_none());
    assert_eq!(q.batch.budget(3).processed, 0);
    press(&mut view, consent);
    press(&mut view, "刷新进度");
    assert!(view.queue.as_ref().unwrap().approval.is_none());
    press(&mut view, consent);
    press(&mut view, "全部");
    let q = view.queue.as_mut().unwrap();
    assert_eq!(q.budget, 8);
    assert!(q.approval.is_none());
    assert_eq!(q.batch.budget(8).processed, 0);
    q.budget = 3;
    press(&mut view, consent);
    let q = view.queue.as_mut().unwrap();
    assert_eq!(q.approved_order(&view.agents)?, VecDeque::from([0, 1, 2]));
    let original = q.batch.clone();
    for key in ["model", "candidateVersion", "workflow", "environment"] {
        Arc::make_mut(&mut q.batch).plan[key] = json!("changed");
        assert!(q.approved_order(&view.agents).is_err(), "{key}");
        q.batch = original.clone();
    }
    Arc::make_mut(&mut q.batch).inputs[0].push('!');
    assert!(q.approved_order(&view.agents).is_err());
    q.batch = original;
    q.budget = 4;
    assert!(q.approved_order(&view.agents).is_err());
    q.pause(false);
    assert!(q.approval.is_none() && q.job.is_none());
    assert_eq!(q.batch.budget(4).processed, 0);
    q.budget = 3;
    press(&mut view, consent);
    press(&mut view, "确认发送 3 项");
    await_worker(&screen, &mut view, &ctx);
    let q = view.queue.as_ref().unwrap();
    let done = q.batch.budget(q.budget);
    assert_eq!((done.sent, done.pending, done.uncertain), (3, 5, 0));
    assert!(q.approval.is_none() && q.remaining.is_empty());
    assert!(q.approved_order(&view.agents).is_err());
    Ok(())
}
