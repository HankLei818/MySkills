//! A saved plan is resumable. Inputs stay in memory unless explicitly retained at review.
use super::*;
use crate::i18n::{msg, tr};
use lab_agent::{Pair, Preview};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::Instant,
};

pub(super) struct Session {
    pub(super) preview: Preview,
    pub(super) retain_inputs: bool,
    timeout: i64,
    stage: Stage,
}

enum Stage {
    Preview,
    Running(Job),
    Review(Box<Review>),
}

struct Job {
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Pair>>,
    started: Instant,
}

impl Job {
    fn start(preview: Preview, ctx: egui::Context) -> Result<Self> {
        let (sender, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        std::thread::Builder::new()
            .name("lab-pair".into())
            .spawn(move || {
                let _ = sender.send(lab_agent::run(&preview, &stop));
                ctx.request_repaint();
            })
            .context(tr("无法启动实验任务"))?;
        Ok(Self {
            cancel,
            result,
            started: Instant::now(),
        })
    }
}

// Stop the worker if the app closes or the user opens a different skill.
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self
            .result
            .recv_timeout(std::time::Duration::from_millis(400));
    }
}

struct Review {
    pair: Pair,
    pass: [Option<bool>; 2],
    evidence: [String; 2],
    discard: bool,
}

impl Session {
    pub(super) fn review_answers(&self) -> Option<report::Answers> {
        let Stage::Review(review) = &self.stage else {
            return None;
        };
        Some(report::Answers {
            uid: review.pair.uid.clone(),
            outputs: review.pair.outputs.clone(),
            manual: false,
        })
    }

    pub(super) fn page(&self) -> (&str, u8) {
        (
            &self.preview.uid,
            match self.stage {
                Stage::Preview => 0,
                Stage::Running(_) => 1,
                Stage::Review(_) => 2,
            },
        )
    }

    fn poll(&mut self) -> Result<()> {
        let Stage::Running(job) = &self.stage else {
            return Ok(());
        };
        let result = match job.result.try_recv() {
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("{}", tr("实验任务已中断"))),
            Ok(result) => result,
        };
        let cancelled = job.cancel.load(Ordering::Relaxed);
        self.stage = Stage::Preview;
        ensure!(
            !cancelled,
            "{}",
            tr("已停止实验，未保存结果。可以重新运行两组任务。")
        );
        let pair = result.map_err(|e| anyhow::anyhow!("{e:#}"))?;
        ensure!(
            pair.uid == self.preview.uid,
            "{}",
            tr("实验计划已变化，请重新预览")
        );
        self.stage = Stage::Review(Box::new(Review {
            pair,
            pass: [None; 2],
            evidence: Default::default(),
            discard: false,
        }));
        Ok(())
    }
}

pub(super) fn text_panel(ui: &mut Ui, key: (&str, usize), title: &str, body: &str) {
    ui.label(heading(ui, title, 16.));
    egui::Frame::new()
        .fill(pal().soft)
        .corner_radius(10)
        .inner_margin(14)
        .show(ui, |ui| {
            let height = (ui.ctx().screen_rect().height() * 0.32).clamp(150., 340.);
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::vertical()
                .id_salt(key)
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(body).size(14.).color(pal().text))
                            .wrap()
                            .selectable(true),
                    );
                });
        });
}

impl LabUi {
    pub(super) fn preview_local(&mut self, ctx: &Workspace, plan: &V) -> Result<()> {
        if plan["batch"] == true {
            return self.preview_batch(ctx, plan);
        }
        let name = text(&plan["agents"][0]);
        let agent = self
            .agents
            .iter()
            .find(|a| a.kind.name() == name)
            .with_context(|| msg!("未发现计划指定的 {name}，请安装并登录后重试。", name))?;
        let uid = plan["uid"]
            .as_str()
            .filter(|uid| !uid.is_empty())
            .context(tr("缺少实验编号"))?;
        let preview = lab_agent::prepare(ctx.data, ctx.skills, ctx.selected, uid, agent)?;
        self.switch(2);
        self.session = Some(Session {
            preview,
            retain_inputs: false,
            timeout: plan["timeout"].as_i64().unwrap_or(LOCAL_TIMEOUT),
            stage: Stage::Preview,
        });
        Ok(())
    }

    pub(super) fn local_session(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let session = self.session.as_mut().unwrap();
        session.poll()?;
        let p = &session.preview;
        let title = match session.stage {
            Stage::Preview => tr("预览两组输入"),
            Stage::Running(_) => tr("正在运行配对实验"),
            Stage::Review(_) => tr("按同一标准验收"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(heading(ui, title, 20.));
            ui.label(
                RichText::new(msg!("{}  ·  默认模型", p.agent.kind.name()))
                    .size(14.)
                    .color(pal().accent),
            )
            .on_hover_text(p.agent.path.display().to_string());
        });
        match &mut session.stage {
            Stage::Preview => {
                caption(
                    ui,
                    msg!(
                        "确认后，以下两份文本会分别交给该 Agent 的模型服务。每组单独运行，最多 {} 秒，可能消耗账号额度。",
                        session.timeout
                    ),
                );
                caption(ui, msg!("验收标准（不发送）　{}", p.rule));
                two_columns(ui, |ui, i| {
                    text_panel(ui, (&p.uid, i), p.labels[i], &p.inputs[i]);
                });
                let available = self.agents.contains(&p.agent);
                if !available {
                    ui.colored_label(
                        pal().bad,
                        tr("Agent 路径已变化，请返回待完成列表重新预览。"),
                    );
                }
                let (start, back) = ui
                    .horizontal_wrapped(|ui| {
                        (
                            ui.add_enabled_ui(available, |ui| {
                                primary(ui, tr("确认发送并运行两组"))
                            })
                            .inner,
                            link(ui, tr("返回待完成")),
                        )
                    })
                    .inner;
                if start {
                    session.stage = Stage::Running(Job::start(p.clone(), ui.ctx().clone())?);
                    self.error.clear();
                } else if back {
                    self.switch(2);
                }
            }
            Stage::Running(job) => {
                let stopping = job.cancel.load(Ordering::Relaxed);
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    let status = if stopping {
                        tr("正在停止")
                    } else {
                        tr("等待两组回答")
                    };
                    caption(
                        ui,
                        msg!(
                            "{status}  ·  已用 {} 秒",
                            status,
                            job.started.elapsed().as_secs()
                        ),
                    );
                    if !stopping && secondary(ui, tr("停止实验")) {
                        job.cancel.store(true, Ordering::Relaxed);
                    }
                });
                caption(
                    ui,
                    tr("停止后不评分，已发送的请求可能已计费。计划会保留在「待完成」。"),
                );
            }
            Stage::Review(review) => {
                let pair = &review.pair;
                caption(ui, msg!("验收标准　{}", pair.rule));
                two_columns(ui, |ui, i| {
                    let title = msg!(
                        "{}  ·  {:.1} 秒",
                        pair.labels[i],
                        format_args!("{:.1}", pair.elapsed_ms[i] as f64 / 1000.)
                    );
                    text_panel(ui, (&pair.uid, i + 2), &title, &pair.outputs[i]);
                    ui.horizontal_wrapped(|ui| {
                        ui.radio_value(&mut review.pass[i], Some(true), tr("通过"));
                        ui.radio_value(&mut review.pass[i], Some(false), tr("未通过"));
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut review.evidence[i])
                            .hint_text(tr("填写验收依据，最多 360 字"))
                            .char_limit(360)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(11, 9)),
                    );
                });
                caption(
                    ui,
                    tr("两组均需选择结论并写明依据。完整回答仅供本次核对和查看，离开后不保留。"),
                );
                let ready = review.pass.iter().all(Option::is_some)
                    && review.evidence.iter().all(|s| !s.trim().is_empty());
                let (next, leave) = ui
                    .horizontal_wrapped(|ui| {
                        if review.discard {
                            if secondary(ui, tr("继续验收")) {
                                review.discard = false;
                            }
                            return (false, link(ui, tr("确认放弃本次回答")));
                        }
                        let next = ui
                            .add_enabled_ui(ready, |ui| primary(ui, tr("核对报告")))
                            .inner;
                        if link(ui, tr("放弃本次回答")) {
                            review.discard = true;
                        }
                        (next, false)
                    })
                    .inner;
                if next && let [Some(a), Some(b)] = review.pass {
                    let input = pair.review([a, b], [&review.evidence[0], &review.evidence[1]])?;
                    self.report = ctx.call(
                        "import",
                        json!({"uid":pair.uid,"data":input,"localInputs":p.inputs}),
                    )?;
                    self.incoming = input;
                    self.error.clear();
                } else if leave {
                    self.switch(2);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use egui::{Event, Pos2, Rect, vec2};
    use lab_agent::tests::{fake_pair, fixture};

    // Use real egui button hitboxes, with a synthetic worker result and no CLI.
    pub(in crate::lab_ui) fn frame(
        screen: &egui::Context,
        view: &mut LabUi,
        ctx: &Workspace,
        width: f32,
        events: Vec<Event>,
    ) -> Vec<(String, Pos2)> {
        let output = screen.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 1080.))),
                events,
                ..Default::default()
            },
            |screen| {
                egui::CentralPanel::default().show(screen, |ui| {
                    view.show(ui, ctx.data, ctx.skills, ctx.selected);
                });
            },
        );
        assert!(view.error.is_empty(), "{}", view.error);
        let mut labels = Vec::new();
        for item in output.shapes {
            if let egui::Shape::Text(t) = item.shape
                && !t.galley.text().trim().is_empty()
            {
                let rect = t.visual_bounding_rect();
                assert!(
                    rect.right() <= width + 2.,
                    "{width} {rect:?} {}",
                    t.galley.text().chars().take(40).collect::<String>()
                );
                labels.push((t.galley.text().to_owned(), rect.center()));
            }
        }
        labels
    }

    pub(in crate::lab_ui) fn click(
        screen: &egui::Context,
        view: &mut LabUi,
        ctx: &Workspace,
        name: &str,
    ) {
        let labels = frame(screen, view, ctx, 960., vec![]);
        let (_, pos) = labels
            .iter()
            .find(|(label, _)| label == name)
            .unwrap_or_else(|| panic!("missing button {name}"));
        for pressed in [true, false] {
            frame(
                screen,
                view,
                ctx,
                960.,
                vec![
                    Event::PointerMoved(*pos),
                    Event::PointerButton {
                        pos: *pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }

    #[test]
    fn local_ui_requires_separate_run_review_and_save_decisions() -> Result<()> {
        let (dir, skills, agent, _) = fixture(lab::SWITCH)?;
        let ctx = Workspace {
            data: dir.path(),
            skills: &skills,
            selected: "old",
        };
        let screen = egui::Context::default();
        let mut view = LabUi::default();
        view.set_agents(&[agent]);
        frame(&screen, &mut view, &ctx, 520., vec![]);
        view.begin(ctx.item()?, None);
        frame(&screen, &mut view, &ctx, 520., vec![]);
        click(&screen, &mut view, &ctx, "保存并预览输入");
        let plan = view.status["plans"][0].clone();
        assert_eq!(plan["agents"], json!(["Codex"]));
        assert_eq!(plan["timeout"], LOCAL_TIMEOUT);
        assert_eq!(plan["repeat"], 1);
        assert_eq!(plan["count"], 1);
        assert!(lab_agent::text_plan(&plan));
        frame(&screen, &mut view, &ctx, 520., vec![]);
        click(&screen, &mut view, &ctx, "返回待完成");
        assert!(view.session.is_none());
        click(&screen, &mut view, &ctx, "预览并运行");
        let session = view.session.as_mut().unwrap();
        assert_eq!(plan["uid"], session.preview.uid);
        assert!(matches!(session.stage, Stage::Preview));
        for cancelled in [true, false] {
            let (sender, result) = mpsc::channel();
            session.stage = Stage::Running(Job {
                cancel: Arc::new(AtomicBool::new(cancelled)),
                result,
                started: Instant::now(),
            });
            sender.send(fake_pair(&session.preview)).unwrap();
            if cancelled {
                assert!(session.poll().is_err());
                assert!(matches!(session.stage, Stage::Preview));
            } else {
                session.poll()?;
            }
        }
        frame(&screen, &mut view, &ctx, 520., vec![]);
        click(&screen, &mut view, &ctx, "核对报告");
        assert!(view.incoming.is_null());
        let Stage::Review(review) = &mut view.session.as_mut().unwrap().stage else {
            panic!()
        };
        assert_eq!(review.pass, [None; 2]);
        review.pass = [Some(false), Some(true)];
        review.evidence = ["缺少一项".into(), "完整".into()];
        click(&screen, &mut view, &ctx, "核对报告");
        assert!(!view.incoming.is_null());
        frame(&screen, &mut view, &ctx, 520., vec![]);
        assert_eq!(ctx.call("status", json!({}))?["plans"][0]["done"], false);
        click(&screen, &mut view, &ctx, "返回验收");
        click(&screen, &mut view, &ctx, "核对报告");
        click(&screen, &mut view, &ctx, "确认保存报告");
        assert!(view.session.is_none());
        assert_eq!(ctx.call("status", json!({}))?["plans"][0]["done"], true);
        assert_eq!(view.report["scores"][0]["valid"], 1);
        frame(&screen, &mut view, &ctx, 520., vec![]);
        Ok(())
    }

    #[test]
    fn saved_failure_can_start_a_review_without_reusing_a_task() -> Result<()> {
        let (dir, skills, agent, uid) = fixture(lab::VERSION)?;
        let ctx = Workspace {
            data: dir.path(),
            skills: &skills,
            selected: "old",
        };
        let preview = lab_agent::prepare(ctx.data, &skills, "old", &uid, &agent)?;
        let pair = fake_pair(&preview)?;
        let results = pair.review([true, false], ["完整", "缺少一项"])?;
        ctx.call("import", json!({"uid":uid,"data":results,"confirm":true}))?;
        let screen = egui::Context::default();
        let mut view = LabUi::default();
        view.set_agents(&[agent]);
        click(&screen, &mut view, &ctx, "继续优化");
        let feedback = view.take_feedback().unwrap();
        assert!(feedback.contains("缺少一项"));
        assert!(!feedback.contains("first task"));
        assert!(view.take_feedback().is_none());
        Ok(())
    }

    #[test]
    fn feedback_from_filtered_b_agent_case_never_uses_the_first_failure() -> Result<()> {
        let (dir, skills, _, _) = fixture(lab::PROMPT)?;
        let ctx = Workspace {
            data: dir.path(),
            skills: &skills,
            selected: "old",
        };
        let screen = egui::Context::default();
        let mut report = json!({"plan":{"uid":"report","name":"two","model":"fixed","environment":"isolated",
            "skill":"test","version":skills[0]["version"],"comparison":"prompt","agents":["Codex","Pi"],
            "repeat":1,"timeout":30,"cases":[
                {"uid":"x","name":"first","task":"task A","candidateTask":"rewrite A","rule":"rule A"},
                {"uid":"y","name":"second","task":"task B","candidateTask":"rewrite B","rule":"rule B"}]},
            "scores":[{"agent":"Codex","off":1.0,"on":0.0,"cases":2,"valid":2},{"agent":"Pi","off":1.0,"on":0.5,"cases":2,"valid":2}],
            "pairs":[]});
        for agent in ["Codex", "Pi"] {
            for c in ["x", "y"] {
                let pass = agent == "Pi" && c == "x";
                report["pairs"].as_array_mut().unwrap().push(json!({"agent":agent,"case":c,"repeat":1,"issue":"",
                    "off":{"outcome":"pass","evidence":"before"},
                    "on":{"outcome":if pass{"pass"}else{"fail"},"evidence":format!("{agent} feedback {c}")}}));
            }
        }
        let mut view = LabUi {
            id: "old".into(),
            status: json!({"cases":[],"plans":[]}),
            report,
            report_agent: 1,
            report_filter: 2,
            ..Default::default()
        };
        let labels = frame(&screen, &mut view, &ctx, 960., vec![]);
        let title = &labels
            .iter()
            .find(|(name, _)| name.contains("second") && name.contains("退步"))
            .unwrap()
            .0;
        assert!(!labels.iter().any(|(name, _)| name.contains("first")));
        click(&screen, &mut view, &ctx, title);
        for _ in 0..18 {
            frame(&screen, &mut view, &ctx, 960., vec![]);
        }
        click(&screen, &mut view, &ctx, "用此例继续优化");
        let (task, alt, feedback) = view.take_prompt_feedback().unwrap();
        assert_eq!((task.as_str(), alt.as_str()), ("task B", "rewrite B"));
        assert!(
            feedback.contains("Pi feedback y") && feedback.contains("rule B"),
            "{feedback}"
        );
        assert!(!feedback.contains("Codex") && !feedback.contains("rule A"));
        Ok(())
    }

    #[test]
    fn missing_local_agent_keeps_json_setup_available() -> Result<()> {
        let (dir, skills, _, _) = fixture(lab::SWITCH)?;
        let ctx = Workspace {
            data: dir.path(),
            skills: &skills,
            selected: "old",
        };
        let screen = egui::Context::default();
        let mut view = LabUi::default();
        frame(&screen, &mut view, &ctx, 520., vec![]);
        view.begin(ctx.item()?, None);
        click(&screen, &mut view, &ctx, "保存并预览输入");
        assert_eq!(list(&view.status["plans"]).len(), 1);
        assert!(view.session.is_none());
        click(&screen, &mut view, &ctx, "外部实验 · JSON");
        let setup = view.setup.as_mut().unwrap();
        assert!(!setup.local);
        setup.first = "A".into();
        setup.second = "B".into();
        setup.model = "fixed".into();
        setup.environment = "isolated".into();
        setup.repeat = 2;
        frame(&screen, &mut view, &ctx, 520., vec![]);
        click(&screen, &mut view, &ctx, "核验并保存计划");
        let plan = &view.status["plans"][0];
        assert!(!lab_agent::text_plan(plan));
        assert_eq!(plan["agents"], json!(["A", "B"]));
        let exported = ctx.call("export", json!({"uid":plan["uid"]}))?;
        assert_eq!(list(&exported["trials"]).len(), 8);
        assert!(view.session.is_none());
        frame(&screen, &mut view, &ctx, 520., vec![]);
        Ok(())
    }
}
