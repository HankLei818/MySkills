use super::*;
use crate::{
    i18n::{Locale, in_locale},
    lab_agent::tests::fixture,
    lab_ui::local::tests::{click, frame},
};

fn setup(screen: &egui::Context, ctx: &Workspace, agent: Agent) -> Result<LabUi> {
    let mut view = LabUi::default();
    view.set_agents(&[agent]);
    frame(screen, &mut view, ctx, 960., vec![]);
    view.compare_version("old", "draft");
    frame(screen, &mut view, ctx, 960., vec![]);
    view.begin(ctx.item()?, None);
    let setup = view.setup.as_mut().unwrap();
    setup.name = "independent-checks".to_owned();
    assert_eq!(setup.comparison, lab::VERSION);
    assert!(setup.grouping.roles.is_empty());
    Ok(view)
}

#[test]
fn adding_an_empty_table_guard_returns_to_the_same_plan_and_never_launches_a_client() -> Result<()>
{
    let (dir, skills, agent, _) = fixture(lab::VERSION)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    let screen = egui::Context::default();
    let mut view = setup(&screen, &ctx, agent)?;
    let press = |v: &mut LabUi, label: &str| click(&screen, v, &ctx, label);
    press(&mut view, "修复题");
    press(&mut view, "保存并预览输入");
    assert_eq!(list(&ctx.call("status", json!({}))?["plans"]).len(), 1);
    press(&mut view, "新建保护题");
    let editor = view.editor.as_mut().unwrap();
    assert!(editor.task.is_empty() && editor.rule.is_empty() && editor.name.is_empty());
    assert!(editor.base["sid"].is_null());
    editor.name = "empty input".into();
    editor.task = "first task".into();
    editor.rule = "DO_NOT_INCLUDE".into();
    let frame1 = frame(&screen, &mut view, &ctx, 960., vec![]);
    assert!(
        frame1
            .iter()
            .any(|(label, _)| label.contains("与「case」的任务和验收条件相同"))
    );
    press(&mut view, "保存草稿");
    press(&mut view, "编辑草稿");
    let editor = view.editor.as_mut().unwrap();
    editor.task = "Return an empty table for empty input".into();
    editor.rule = "Preserve the column names".into();
    press(&mut view, "保存草稿");
    press(&mut view, "已确认输入脱敏，条件可独立验证");
    press(&mut view, "确认冻结");
    let plan = view.setup.as_ref().unwrap();
    assert_eq!(plan.name, "independent-checks");
    assert_eq!(plan.candidate, "draft");
    assert_eq!(plan.cases.len(), 2);
    assert_eq!(plan.grouping.roles[&plan.cases[0]], "fix");
    assert_eq!(plan.grouping.roles[&plan.cases[1]], "guard");
    press(&mut view, "保存并预览输入");
    let status = ctx.call("status", json!({}))?;
    assert_eq!(list(&status["plans"]).len(), 2);
    let exported = ctx.call("export", json!({"uid":status["plans"][0]["uid"]}))?;
    let saved = &exported["plan"];
    assert_eq!(saved["cases"][0]["role"], "fix");
    assert_eq!(saved["cases"][1]["role"], "guard");
    assert!(saved["cases"][1]["sid"].is_null());
    assert_eq!(Grouping::from_plan(saved).roles.len(), 2);
    assert!(view.queue.is_some());
    assert!(
        list(&status["plans"])
            .iter()
            .all(|plan| plan["done"] == false)
    );
    Ok(())
}

#[test]
fn one_case_exploration_and_canceling_a_new_guard_do_not_assign_roles() -> Result<()> {
    let (dir, skills, agent, _) = fixture(lab::VERSION)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    let screen = egui::Context::default();
    let mut view = setup(&screen, &ctx, agent)?;
    let press = |v: &mut LabUi, label: &str| click(&screen, v, &ctx, label);
    press(&mut view, "新建保护题");
    press(&mut view, "取消");
    assert!(view.setup.as_ref().unwrap().grouping.roles.is_empty());
    assert_eq!(list(&ctx.call("status", json!({}))?["cases"]).len(), 1);
    press(&mut view, "探索实验");
    press(&mut view, "保存并预览输入");
    let status = ctx.call("status", json!({}))?;
    assert_eq!(list(&status["plans"]).len(), 2);
    let exported = ctx.call("export", json!({"uid":status["plans"][0]["uid"]}))?;
    assert!(exported["plan"]["cases"][0].get("role").is_none());
    assert!(Grouping::from_plan(&exported["plan"]).explore);
    Ok(())
}

#[test]
fn duplicate_uids_and_rules_cannot_fill_a_missing_role_even_with_repeats() -> Result<()> {
    let (dir, skills, agent, _) = fixture(lab::VERSION)?;
    let ctx = Workspace {
        data: dir.path(),
        skills: &skills,
        selected: "old",
    };
    let screen = egui::Context::default();
    let second = ctx.call(
        "save",
        json!({"name":"copy","task":"first task","rule":"DO_NOT_INCLUDE"}),
    )?;
    ctx.call(
        "freeze",
        json!({"uid":second["case"]["uid"],"rev":1,"reviewed":true}),
    )?;
    let mut view = setup(&screen, &ctx, agent)?;
    click(&screen, &mut view, &ctx, "全选");
    let setup = view.setup.as_mut().unwrap();
    setup.repeat = 5;
    assert_eq!(setup.cases.len(), 2);
    setup
        .grouping
        .roles
        .insert(setup.cases[0].clone(), "fix".into());
    setup
        .grouping
        .roles
        .insert(setup.cases[1].clone(), "guard".into());
    let labels = frame(&screen, &mut view, &ctx, 960., vec![]);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s.contains("的任务与验收条件相同。"))
    );
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == "修复题和保护题各需一题，内容不能重复。")
    );
    click(&screen, &mut view, &ctx, "保存并预览输入");
    assert_eq!(list(&ctx.call("status", json!({}))?["plans"]).len(), 1);
    for locale in Locale::ALL {
        in_locale(locale, || {
            for width in [480., 960.] {
                frame(&screen, &mut view, &ctx, width, vec![]);
            }
        });
    }
    Ok(())
}
