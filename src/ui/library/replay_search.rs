//! The same matching event drives the explanation and the click destination.
//! Window-only titles are never copied into the prepared search index.
use super::*;
use myskills::replay_ui::SessionLabels;

pub(super) fn time_terms(value: &V) -> String {
    let Some(ts) = value.as_f64().filter(|t| *t > 0.) else {
        return String::new();
    };
    chrono::DateTime::from_timestamp(ts as i64, 0)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M\n%m/%d %H:%M\n%m/%d  %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

#[derive(Clone, Copy)]
pub(super) enum Hit<'a> {
    Title,
    ParentTitle,
    Project,
    Agent,
    Reference,
    Time,
    Skill(usize),
    Model(Option<usize>),
    Manual(&'a str),
}

impl Hit<'_> {
    pub(super) fn event(self) -> Option<usize> {
        match self {
            Self::Skill(i) | Self::Model(Some(i)) => Some(i),
            _ => None,
        }
    }

    pub(super) fn explanation(self, row: &V, labels: SessionLabels<'_>, nav: &Nav) -> String {
        let (kind, value) = match self {
            Self::Title => (tr("标题"), nav.query.trim().to_owned()),
            Self::ParentTitle => (tr("主会话标题"), nav.query.trim().to_owned()),
            Self::Project => (tr("项目"), text(&row["project"]).to_owned()),
            Self::Agent => (tr("客户端"), text(&row["agent"]).to_owned()),
            Self::Reference => (tr("会话编号"), labels.reference(row)),
            Self::Time => (
                tr("时间"),
                time_terms(sidebar_time(row, nav))
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            ),
            Self::Skill(i) => (tr("技能"), text(&row["events"][i]["skill"]).to_owned()),
            Self::Model(Some(i)) => (tr("模型"), model(row, &row["events"][i]).to_owned()),
            Self::Model(None) => (tr("模型"), text(&row["model"]).to_owned()),
            Self::Manual(slug) => (tr("补录预期"), slug.to_owned()),
        };
        msg!("命中{} · {}", kind, value)
    }
}

impl App {
    pub(super) fn session_hit<'a>(&self, row: &'a V, query: &str) -> Option<Hit<'a>> {
        self.session_hit_in(row, query, &self.nav)
    }

    pub(super) fn session_hit_in<'a>(&self, row: &'a V, query: &str, nav: &Nav) -> Option<Hit<'a>> {
        if query.is_empty() {
            if nav.filter == "补录预期" && !event_scoped(nav) {
                return manual(row).next().map(Hit::Manual);
            }
            if nav.mode == 1 && !nav.focus.is_empty()
                || matches!(nav.filter.as_str(), "有失败回执" | "待核验")
            {
                return selected_event(row, nav).map(Hit::Skill);
            }
            if !nav.model.is_empty() {
                return selected_event(row, nav).map(|i| Hit::Model(Some(i)));
            }
            if !nav.project.is_empty() {
                return Some(Hit::Project);
            }
            return (!nav.agent.is_empty()).then_some(Hit::Agent);
        }
        let id = text(&row["id"]);
        let matches = |value: &str| value.to_lowercase().contains(query);
        if query
            .strip_prefix('#')
            .is_some_and(|q| id.to_lowercase().starts_with(q))
        {
            return Some(Hit::Reference);
        }
        if self.names.matches(row, query) {
            return Some(Hit::Title);
        }
        if let Some(i) = self.threads.get(id)
            && self.matches_title(i, query)
        {
            return Some(Hit::ParentTitle);
        }
        if matches(text(&row["project"])) {
            return Some(Hit::Project);
        }
        if matches(text(&row["agent"])) {
            return Some(Hit::Agent);
        }
        if matches(id) {
            return Some(Hit::Reference);
        }
        if query
            .bytes()
            .all(|c| c.is_ascii_digit() || b"-/: ".contains(&c))
            && time_terms(sidebar_time(row, nav)).contains(query)
        {
            return Some(Hit::Time);
        }
        if !event_scoped(nav)
            && !matches!(nav.filter.as_str(), "有失败回执" | "待核验")
            && let Some(slug) = manual(row).find(|v| matches(v))
        {
            return Some(Hit::Manual(slug));
        }
        if nav.filter == "补录预期" {
            return None;
        }
        // A skill and a failure or model filter must agree on the same call.
        // When the skill appears again later, start at its failed attempt.
        let mut hit = None;
        for (i, event) in matching_events(row, nav) {
            if matches(text(&event["skill"])) {
                if event["failed"] == true {
                    return Some(Hit::Skill(i));
                }
                if !matches!(hit, Some(Hit::Skill(_))) {
                    hit = Some(Hit::Skill(i));
                }
            } else if matches(model(row, event))
                && (hit.is_none() || event["failed"] == true && matches!(hit, Some(Hit::Model(_))))
            {
                hit = Some(Hit::Model(Some(i)));
            }
        }
        hit.or_else(|| {
            (!event_scoped(nav) && list(&row["events"]).is_empty() && matches(text(&row["model"])))
                .then_some(Hit::Model(None))
        })
    }
}
