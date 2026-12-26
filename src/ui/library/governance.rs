use super::*;
use myskills::i18n::tr;
use myskills::organize::{self, Rule, RulePreview};
use organizer::Action as Panel;
use std::sync::Weak;
mod filters;
mod related;
mod rules;

#[derive(Default)]
pub(super) struct State {
    rule: Rule,
    preview: Option<RulePreview>,
    add: String,
    present: Vec<String>,
    filters: Vec<V>,
    name: String,
    rename: String,
    editing: String,
    deleting: String,
    related: dialogs::Check<Vec<V>>,
    source: String,
    dataset: Weak<Dataset>,
    dependencies: BTreeMap<String, dialogs::Check<Vec<String>>>,
}

fn strings(v: &V) -> String {
    list(v).iter().map(text).collect::<Vec<_>>().join("、")
}

impl App {
    pub(super) fn governance_actions(&mut self, ui: &mut Ui, g: &Group, s: &V, explicit: bool) {
        let multi = !explicit && g.sources.len() > 1;
        let tags = strings(&s["tags"]);
        ui.horizontal_wrapped(|ui| {
            if !tags.is_empty() {
                let label = format!(
                    "{}{}",
                    if multi { tr("当前来源 · ") } else { "" },
                    truncate(&tags, 24)
                );
                ui.label(RichText::new(label).small().color(pal().accent))
                    .on_hover_text(&tags);
            }
            if link(
                ui,
                if multi {
                    tr("编辑全部来源标签")
                } else {
                    tr("编辑标签")
                },
            ) {
                self.start_tags(if multi {
                    g.ids(&self.data)
                } else {
                    vec![text(&s["id"]).into()]
                })
            }
            if link(ui, tr("核对相似职责")) {
                self.start_related(s)
            }
        });
        let summary = &self.org.summary;
        let mut reasons = vec![];
        if summary.divergent_names.contains(&g.slug) {
            reasons.push(tr("同名异版"))
        }
        if summary.identical_ids.contains(text(&s["id"])) {
            reasons.push(tr("同内容多处安装，可能需分别保留"))
        }
        if list(&s["locations"])
            .iter()
            .any(|l| l["link"] == true && l["broken"] != true && l["blocked"] != true)
        {
            reasons.push(tr("共享链接"))
        }
        if list(&s["locations"])
            .iter()
            .any(|l| l["broken"] == true || l["blocked"] == true)
        {
            reasons.push(tr("入口失效或受限"))
        }
        if !reasons.is_empty() {
            muted(ui, reasons.join(" · "));
        }
    }
}

#[cfg(test)]
mod tests;
