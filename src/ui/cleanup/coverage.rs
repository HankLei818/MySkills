//! Missing evidence is separately browsable. It never creates a Group or
//! acquires the archive, bulk-select or cleanup actions of an idle suggestion.
use super::*;
use chrono::NaiveDate;
use myskills::organize::idle::Reason;

fn day(value: i64) -> String {
    chrono::DateTime::from_timestamp(value, 0)
        .map(|t| t.with_timezone(&chrono::Local).date_naive().to_string())
        .unwrap_or_else(|| tr("时间未知").to_owned())
}

fn range(label: &str, dates: (NaiveDate, NaiveDate)) -> String {
    format!("{label}  {} – {}", dates.0, dates.1)
}

fn unknown_rows(items: &[Assessment]) -> impl Iterator<Item = &Assessment> {
    items.iter().filter(|a| a.decision == Decision::Unknown)
}

fn summary_gap(items: &[Assessment]) -> Option<(NaiveDate, NaiveDate)> {
    let mut clients = unknown_rows(items).flat_map(|a| &a.clients);
    let gap = clients.next()?.missing?;
    clients.all(|c| c.missing == Some(gap)).then_some(gap)
}

fn matches_reason(reason: &Reason, query: &str) -> bool {
    let label = reason.label();
    tr(label).to_lowercase().contains(query) || label.to_lowercase().contains(query)
}

fn description(a: &Assessment, query: &str) -> String {
    let selected = a.clients.iter().find(|c| {
        !query.is_empty()
            && (c.agent.to_lowercase().contains(query)
                || c.reasons.iter().any(|r| matches_reason(r, query)))
    });
    let Some(client) = selected
        .or_else(|| a.clients.iter().find(|c| !c.reasons.is_empty()))
        .or_else(|| a.clients.first())
    else {
        return tr("证据不足，暂不建议归档。").to_owned();
    };
    let detail = client
        .reasons
        .iter()
        .chain(&a.reasons)
        .find(|r| matches_reason(r, query))
        .or_else(|| client.reasons.first())
        .or_else(|| a.reasons.first())
        .map(|r| tr(r.label()))
        .unwrap_or_else(|| tr("证据不足，暂不建议归档。"));
    format!("{} · {detail}", tr(&client.agent))
}

fn matches_assessment(s: &V, a: &Assessment, query: &str) -> bool {
    query.is_empty()
        || [title(s), text(&s["slug"])]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
        || list(&s["locations"])
            .iter()
            .any(|l| text(&l["path"]).to_lowercase().contains(query))
        || a.clients.iter().any(|c| {
            c.agent.to_lowercase().contains(query)
                || c.reasons.iter().any(|r| matches_reason(r, query))
                || c.missing
                    .is_some_and(|span| range(tr("缺少时段"), span).to_lowercase().contains(query))
                || c.from
                    .zip(c.to)
                    .is_some_and(|span| range(tr("可查时段"), span).to_lowercase().contains(query))
        })
        || a.reasons.iter().any(|r| matches_reason(r, query))
}

impl App {
    pub(super) fn coverage_notice(&mut self, ui: &mut Ui) -> bool {
        if self.cleanup.unknown == 0 {
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            let toggle = if self.cleanup.show_unknown {
                tr("返回建议").to_owned()
            } else {
                msg!("查看 {} 项待核对", self.cleanup.unknown)
            };
            if link(ui, &toggle) {
                self.cleanup.page = 0;
                self.cleanup.selected.clear();
                self.cleanup.show_unknown = !self.cleanup.show_unknown;
            }
            if self.cleanup.show_unknown {
                muted(ui, tr("证据不足，暂不建议归档。"));
            }
            if let Some(gap) = summary_gap(&self.cleanup.assessments) {
                ui.colored_label(pal().warn, range(tr("缺少时段"), gap));
            }
        });
        if !self.cleanup.show_unknown {
            return false;
        }
        self.unknown_installations(ui);
        true
    }

    fn unknown_installations(&mut self, ui: &mut Ui) {
        if manage_search(ui, &mut self.cleanup.query) {
            self.cleanup.page = 0;
        }
        let query = self.cleanup.query.trim().to_lowercase();
        let rows = unknown_rows(&self.cleanup.assessments)
            .filter(|a| matches_assessment(&self.data.skills[a.index], a, &query))
            .collect::<Vec<_>>();
        if rows.is_empty() {
            muted(ui, tr("没有匹配的建议"));
            return;
        }
        self.cleanup.page = self.cleanup.page.min((rows.len() - 1) / 12);
        let start = self.cleanup.page * 12;
        let mut selected = None;
        ScrollArea::vertical()
            .id_salt(("unknown-activity", start, &query))
            .auto_shrink([false; 2])
            .max_height((ui.available_height() - 42.).max(72.))
            .show(ui, |ui| {
                for &a in rows.iter().skip(start).take(12) {
                    ui.push_id(a.index, |ui| {
                        let s = &self.data.skills[a.index];
                        let detail = description(a, &query);
                        ui.horizontal(|ui| {
                            if link(ui, tr("覆盖详情")) {
                                selected = Some(a.index);
                            }
                            ui.add(Label::new(em(title(s), 14.)).truncate())
                                .on_hover_text(text(&s["slug"]));
                        });
                        ui.add(
                            Label::new(RichText::new(&detail).size(13.).color(pal().muted))
                                .truncate(),
                        )
                        .on_hover_text(detail);
                        ui.separator();
                    });
                }
            });
        if let Some(i) = selected {
            self.cleanup.modal = Some(Overlay::Coverage(i));
        }
        manage_pages(ui, &mut self.cleanup.page, rows.len());
    }

    pub(super) fn coverage_details(&mut self, ui: &mut Ui, index: usize) -> bool {
        let Ok(i) = self
            .cleanup
            .assessments
            .binary_search_by_key(&index, |a| a.index)
        else {
            return true;
        };
        let a = &self.cleanup.assessments[i];
        let s = &self.data.skills[index];
        let mut close = false;
        ui.horizontal(|ui| {
            sub(ui, tr("覆盖详情"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = link(ui, tr("关闭  ×"));
            });
        });
        muted(ui, range(tr("核对时段"), (a.start, a.end)));
        ScrollArea::vertical()
            .id_salt(("activity-range", index))
            .max_height((ui.ctx().screen_rect().height() * 0.52).max(170.))
            .show(ui, |ui| {
                ui.add(Label::new(em(title(s), 16.)).wrap());
                muted(ui, display_path(&self.db, text(&s["locations"][0]["path"])));
                if a.decision == Decision::Unknown {
                    ui.colored_label(pal().warn, tr("证据不足，暂不建议归档。"));
                }
                if let Some(installed) = a.installed {
                    muted(
                        ui,
                        format!("{}  {}", tr("当前安装首次记录"), day(installed)),
                    );
                }
                if let Some(last) = a.last {
                    muted(ui, msg!("上次记录 {}", day(last)));
                }
                for reason in &a.reasons {
                    if !a.clients.iter().any(|c| c.reasons.contains(reason)) {
                        ui.colored_label(pal().warn, tr(reason.label()));
                    }
                }
                for c in &a.clients {
                    ui.separator();
                    heading(ui, tr(&c.agent), 14.);
                    if let Some(covered) = c.from.zip(c.to) {
                        muted(ui, range(tr("可查时段"), covered));
                    }
                    if let Some(gap) = c.missing {
                        ui.colored_label(pal().warn, range(tr("缺少时段"), gap));
                    } else if c.from.zip(c.to).is_none() && !c.reasons.is_empty() {
                        muted(ui, tr("无法确定缺失时段"));
                    }
                    for reason in &c.reasons {
                        ui.colored_label(pal().warn, tr(reason.label()));
                    }
                }
            });
        ui.separator();
        let mut settings = false;
        let mut rescan = false;
        ui.horizontal_wrapped(|ui| {
            settings = outline(ui, tr("数据源"));
            rescan = ui
                .add_enabled_ui(self.task.is_none(), |ui| outline(ui, tr("重新扫描")))
                .inner;
        });
        if settings {
            self.go(Page::Settings);
            self.nav.tab = 0;
        } else if rescan {
            self.scan();
        }
        close || settings || rescan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use myskills::organize::idle::Client;

    #[test]
    fn lookup_can_explain_a_gap_specific_to_another_client() {
        let date = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let assessment = Assessment {
            index: 0,
            last: None,
            installed: None,
            decision: Decision::Unknown,
            start: date,
            end: date,
            reasons: vec![],
            clients: vec![
                Client {
                    agent: "Codex".into(),
                    from: Some(date),
                    to: Some(date),
                    missing: None,
                    reasons: vec![],
                },
                Client {
                    agent: "Pi".into(),
                    from: None,
                    to: None,
                    missing: None,
                    reasons: vec![Reason::Damaged],
                },
            ],
        };
        for locale in Locale::ALL {
            i18n::in_locale(locale, || {
                let why = tr(Reason::Damaged.label());
                for query in [
                    why.to_lowercase(),
                    Reason::Damaged.label().to_lowercase(),
                    "pi".to_owned(),
                ] {
                    assert!(matches_assessment(&V::Null, &assessment, &query));
                    assert_eq!(description(&assessment, &query), format!("Pi · {why}"));
                }
                assert!(summary_gap(std::slice::from_ref(&assessment)).is_none());
            });
        }
    }
}
