//! The workbench uses only the current snapshot. Opening it must never probe
//! another directory, expand the selected dates or fetch a transcript.
use super::*;
use myskills::{access::enabled, logreaders::READERS, replay_ui::SessionLabels};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Empty {
    #[default]
    Disconnected,
    Paths,
    Dates,
    NoEvents(usize),
    DirectoryOnly(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    session: usize,
    turn: usize,
    event: Option<usize>,
}

#[derive(Default)]
pub(super) struct Priorities {
    recent: Option<Target>,
    failure: Option<Target>,
    counts: BTreeMap<usize, usize>,
    empty: Empty,
}

fn available(ds: &Dataset, i: usize) -> bool {
    ds.sessions.get(i).is_some_and(|row| {
        !ds.retained.contains(text(&row["id"]))
            && enabled(&ds.config, &format!("logs|{}", text(&row["agent"])))
    })
}

fn empty_reason(ds: &Dataset) -> Empty {
    let readable = |id: &str| !list(&ds.status["readable"][id]).is_empty();
    let selected = |agent: &str| enabled(&ds.config, &format!("logs|{agent}"));
    let configured = READERS.iter().any(|a| selected(a));
    let has_logs = READERS
        .iter()
        .any(|a| selected(a) && readable(&format!("logs|{a}")));
    if !has_logs && ds.sessions.is_empty() {
        // Only a real, selected catalog root identifies a directory-only
        // client. Shared and custom folders cannot establish which client ran.
        let mut directory = None;
        for &(agent, _) in catalog::ROOTS {
            let id = format!("skills|{agent}");
            if enabled(&ds.config, &id) && readable(&id) {
                if READERS.contains(&agent) {
                    directory = None;
                    break;
                }
                directory.get_or_insert(agent);
            }
        }
        if let Some(agent) = directory
            && (!configured || list(&ds.config["noLogs"]).is_empty())
        {
            return Empty::DirectoryOnly(agent);
        }
    }
    if !configured || !ds.status["finished"].is_number() {
        Empty::Disconnected
    } else if !has_logs
        || !ds.sessions.is_empty()
        || READERS
            .iter()
            .any(|a| selected(a) && ds.status["failures"][*a].as_u64().unwrap_or(0) > 0)
    {
        Empty::Paths
    } else {
        Empty::Dates
    }
}

impl Priorities {
    pub(super) fn new(ds: &Dataset, failed: &[EventRef]) -> Self {
        let Some(first) = (0..ds.sessions.len()).find(|&i| available(ds, i)) else {
            return Self {
                empty: empty_reason(ds),
                ..Default::default()
            };
        };
        if !ds
            .sessions
            .iter()
            .enumerate()
            .any(|(i, r)| !list(&r["events"]).is_empty() && available(ds, i))
        {
            return Self {
                empty: Empty::NoEvents(first),
                ..Default::default()
            };
        }
        // Tasks are ordered by latest activity. A split task starts at its
        // own first turn, even if the parent conversation began much earlier.
        let recent = ds
            .tasks
            .items
            .iter()
            .flat_map(|task| &task.parts)
            .find(|part| available(ds, part.session))
            .map_or(
                Target {
                    session: first,
                    turn: 1,
                    event: None,
                },
                |part| Target {
                    session: part.session,
                    turn: part.start.max(1) as usize,
                    event: None,
                },
            );
        let mut counts = BTreeMap::new();
        let mut newest = None;
        let mut failure = None;
        for &(i, j) in failed {
            if !available(ds, i) {
                continue;
            }
            let row = &ds.sessions[i];
            let event = &row["events"][j];
            *counts.entry(i).or_default() += 1;
            let time = event["time"].as_f64().or_else(|| row["time"].as_f64());
            if failure.is_none() || time > newest {
                newest = time;
                failure = Some(Target {
                    session: i,
                    turn: event["turn"].as_u64().unwrap_or(1).max(1) as usize,
                    event: Some(j),
                });
            }
        }
        Self {
            recent: Some(recent),
            failure,
            counts,
            ..Default::default()
        }
    }
}

impl App {
    pub(super) fn replay_priorities(&mut self, ui: &mut Ui, pad: f32) {
        let Some(recent) = self.home.priorities.recent else {
            self.empty_replay(ui, pad);
            return;
        };
        let resume = self.last_replay().and_then(|(sid, turn)| {
            Some(Target {
                session: self.threads.get(&sid)?,
                turn,
                event: None,
            })
        });
        let mut jobs = Vec::with_capacity(2);
        if let Some(target) = resume {
            jobs.push((target, tr("继续上次复盘"), Glyph::Rewind, pal().accent));
        }
        if let Some(target) = self.home.priorities.failure {
            jobs.push((target, tr("有失败待核对"), Glyph::Wave, pal().coral));
        }
        if jobs.len() < 2
            && jobs
                .iter()
                .all(|(target, ..)| (target.session, target.turn) != (recent.session, recent.turn))
        {
            jobs.push((recent, tr("最近任务"), Glyph::Chat, pal().sky));
        }
        if jobs.len() < 2
            && self.home.failed.is_empty()
            && let Some((session, index)) = self.home.health.retry
        {
            let turn = self.data.sessions[session]["events"][index]["turn"]
                .as_u64()
                .unwrap_or(1)
                .max(1) as usize;
            if jobs
                .iter()
                .all(|(t, ..)| (t.session, t.turn) != (session, turn))
            {
                jobs.push((
                    Target {
                        session,
                        turn,
                        event: Some(index),
                    },
                    tr("查看已恢复的请求"),
                    Glyph::Rewind,
                    pal().accent,
                ));
            }
        }
        let space = ui.available_width();
        let width = (space - 2. * pad).max(1.);
        let split = jobs.len() > 1 && width >= 560.;
        let slot = if split { (width - 12.) / 2. } else { width };
        let rows = if split { 1 } else { jobs.len() };
        let (area, _) = ui.allocate_exact_size(vec2(space, 88. * rows as f32), Sense::hover());
        let ds = self.data.clone();
        for (n, (target, label, icon, tint)) in jobs.into_iter().enumerate() {
            let col = if split { n as f32 } else { 0. };
            let line = if split { 0. } else { n as f32 };
            let r = rect(
                area.left() + pad + col * (slot + 12.),
                area.top() + line * 88.,
                slot,
                78.,
            );
            if self.replay_entry(ui, r, target, label, icon, tint) {
                let sid = text(&ds.sessions[target.session]["id"]);
                self.open_replay_turn(sid, target.turn);
                if let Some(j) = target.event {
                    self.replay.focus_index(sid, j);
                }
                return;
            }
        }
    }

    fn replay_entry(
        &self,
        ui: &mut Ui,
        r: Rect,
        target: Target,
        reason: &str,
        icon: Glyph,
        color: C,
    ) -> bool {
        let row = &self.data.sessions[target.session];
        let event = target.event.map(|j| &row["events"][j]);
        let labels = SessionLabels {
            titles: &self.names.titles,
            widths: &self.threads.widths,
            skill: event.map(|e| text(&e["skill"])),
        };
        let mut title = labels.with_skill(row, labels.skill);
        // Generic folders carry no context. Keep the client next to the
        // skill so the shortcut is distinguishable from a skill-list entry.
        let context = match text(&row["project"]) {
            "" | "new-chat" | "本地" | "本机会话" => text(&row["agent"]),
            project => project,
        };
        if !title.starts_with(context) {
            title = format!("{context} · {title}");
        }
        let time = event
            .map(|e| &e["time"])
            .filter(|t| t.is_number())
            .unwrap_or(&row["time"]);
        let stamp = details::date(time);
        let turn = msg!("第 {} 轮", target.turn);
        let tail = match self.home.priorities.counts.get(&target.session) {
            None => labels.reference(row),
            Some(1) => tr("1 次请求失败").to_owned(),
            Some(n) => msg!("{} 次请求失败", n),
        };
        let description = format!("{stamp} · {turn} · {tail}");
        let hint = format!(
            "{reason}\n{title}\n{description}\n{} · {}",
            text(&row["agent"]),
            labels.reference(row)
        );
        let response = hit(ui, r, ("replay-entry", reason));
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &hint));
        let p = ui.painter();
        let t = pal();
        let hovered = response.hovered() || response.has_focus();
        p.rect(
            r,
            12,
            t.blend(color, if hovered { 0.13 } else { 0.06 }),
            Stroke::new(1., if hovered { color } else { t.stroke }),
            StrokeKind::Inside,
        );
        glyph(p, r.left_top() + vec2(22., 18.), icon, color);
        glyph(p, r.right_top() + vec2(-18., 18.), Glyph::Next, color);
        for (left, top, text, font, ink) in [
            (39., 18., reason, FontId::new(13., medium()), color),
            (14., 40., title.as_str(), FontId::new(15., medium()), t.text),
            (
                14.,
                61.,
                description.as_str(),
                FontId::proportional(12.),
                t.muted,
            ),
        ] {
            let right = if left > 14. { 34. } else { 12. };
            let line = clipped(p, text, font, ink, (r.width() - left - right).max(1.));
            p.galley(
                r.left_top() + vec2(left, top - line.size().y / 2.),
                line,
                ink,
            );
        }
        response.on_hover_text(hint).clicked()
    }

    fn empty_replay(&mut self, ui: &mut Ui, pad: f32) {
        let state = self.home.priorities.empty;
        let (title, action) = match state {
            Empty::Disconnected => (tr("还未连接会话来源").to_owned(), tr("复盘我的会话")),
            Empty::Paths => (tr("没有可读取的会话目录").into(), tr("检查路径")),
            Empty::Dates => (tr("所选时间内没有会话").into(), tr("调整时间范围")),
            Empty::NoEvents(_) => (tr("这批会话没有技能记录").into(), tr("查看全部轮次")),
            Empty::DirectoryOnly(agent) => (msg!("{} 仅支持技能目录", agent), tr("查看支持范围")),
        };
        Frame::new()
            .outer_margin(Margin::symmetric(pad as i8, 0))
            .inner_margin(18)
            .corner_radius(12)
            .fill(pal().panel)
            .stroke(Stroke::new(1., pal().stroke))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(em(title, 18.));
                if let Empty::NoEvents(i) = state {
                    let row = &self.data.sessions[i];
                    let title = SessionLabels {
                        titles: &self.names.titles,
                        widths: &self.threads.widths,
                        skill: None,
                    }
                    .name(row);
                    let line = format!(
                        "{} · {} · {title}",
                        text(&row["agent"]),
                        details::date(&row["time"])
                    );
                    ui.add(
                        Label::new(RichText::new(&line).size(13.).color(pal().muted)).truncate(),
                    )
                    .on_hover_text(line);
                }
                if let Empty::Dates = state
                    && let Some(days) = self.data.config["days"].as_i64().filter(|d| *d > 0)
                {
                    muted(ui, msg!("近 {days} 天修改的日志", days));
                }
                ui.add_space(7.);
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, action) {
                        match state {
                            Empty::Disconnected => self.connect_session_source(),
                            Empty::Paths | Empty::Dates => {
                                self.go(Page::Settings);
                                self.nav.tab = 0;
                            }
                            Empty::DirectoryOnly(_) => {
                                self.home.show_support = !self.home.show_support
                            }
                            Empty::NoEvents(i) => {
                                let ds = self.data.clone();
                                self.open_replay_turn(text(&ds.sessions[i]["id"]), 1);
                            }
                        }
                    }
                    if matches!(state, Empty::NoEvents(_)) {
                        if outline(ui, tr("全部会话")) {
                            self.go(Page::Replay);
                            self.nav.filter.clear();
                        }
                    } else {
                        if matches!(state, Empty::DirectoryOnly(_))
                            && outline(ui, tr("复盘我的会话"))
                        {
                            self.connect_session_source();
                        }
                        if outline(ui, tr("先体验示例")) {
                            self.open_sample();
                        }
                    }
                });
                if self.home.show_support && matches!(state, Empty::DirectoryOnly(_)) {
                    ui.add_space(8.);
                    ui.label(em(tr("支持会话复盘的客户端"), 14.));
                    muted(ui, READERS.join(" · "));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_empty_states_follow_saved_permissions_without_probing_other_sources() {
        let mut ds = Dataset {
            config: json!({"days":0, "skills":false}),
            status: json!({"finished":123, "readable":{}}),
            ..Default::default()
        };
        let empty = |ds: &Dataset| Priorities::new(ds, &[]).empty;
        assert_eq!(empty(&ds), Empty::Disconnected);
        ds.config = json!({"days":7, "skills":true});
        assert_eq!(empty(&ds), Empty::Paths);
        ds.status["readable"] = json!({"skills|Cursor":["root"]});
        assert_eq!(empty(&ds), Empty::DirectoryOnly("Cursor"));
        ds.status["readable"]["logs|Codex"] = json!(["root"]);
        assert_eq!(empty(&ds), Empty::Dates);
        ds.sessions
            .push(json!({"id":"a","agent":"Codex","events":[]}));
        assert_eq!(empty(&ds), Empty::NoEvents(0));
        ds.retained.insert("a".into());
        assert_eq!(empty(&ds), Empty::Paths);
        ds.config["noLogs"] = json!(READERS);
        assert_eq!(empty(&ds), Empty::Disconnected);
    }

    #[test]
    fn next_failure_uses_event_time_and_excludes_reviewed_retained_and_disabled_rows() {
        let mut ds = Dataset {
            config: json!({"days":7, "noLogs":["Pi"]}),
            status: json!({"finished":1_700_000_000}),
            sessions: vec![
                json!({"id":"a","agent":"Codex","time":100,"events":[
                    {"skill":"one","turn":1,"failed":true,"time":1},
                    {"skill":"two","turn":3,"failed":true,"time":20},
                    {"skill":"three","turn":4,"failed":true,"time":100}
                ],"reviews":{"three":{"result":"pass"}}}),
                json!({"id":"b","agent":"Claude Code","time":80,"events":[
                    {"skill":"one","turn":1,"failed":true,"time":10}
                ]}),
                json!({"id":"c","agent":"Codex","time":90,"events":[
                    {"skill":"one","turn":1,"failed":true,"time":90}
                ]}),
                json!({"id":"d","agent":"Pi","time":85,"events":[
                    {"skill":"one","turn":1,"failed":true,"time":85}
                ]}),
            ],
            ..Default::default()
        };
        ds.retained.insert("c".into());
        let failures = myskills::organize::workbench::inspect(&ds)
            .iter()
            .filter(|r| r.kind == Kind::Failure)
            .filter_map(|r| r.event)
            .collect::<Vec<_>>();
        let priority = Priorities::new(&ds, &failures);
        assert_eq!(
            priority.failure,
            Some(Target {
                session: 0,
                turn: 3,
                event: Some(1)
            })
        );
        assert_eq!(priority.counts, BTreeMap::from([(0, 2), (1, 1)]));
        let clean = Priorities::new(&ds, &[]);
        assert!(clean.failure.is_none());
        assert_eq!(clean.recent.unwrap().session, 0);
    }
}
