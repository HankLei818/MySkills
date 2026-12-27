//! Reuse the exact rollback destination shown during confirmation. Disk
//! identity, permissions and content are checked by the upgrade worker.
use super::*;
use crate::manage::TrialImpact;

#[cfg(test)]
mod tests;

impl TrialUi {
    pub(super) fn clear_preview(&mut self) {
        *self = Self {
            binding: self.binding.take(),
            ..Default::default()
        };
    }

    pub(super) fn prepare_preview(
        &mut self,
        data: &Dataset,
        store: &Store,
        draft: &V,
        agent: &str,
        impact: &TrialImpact,
    ) {
        let key = format!("{:?}:{:?}:{}", store.home, store.data, impact.key);
        if self.key != key {
            self.clear_preview();
            self.key.clone_from(&key);
        }
        if impact.shared {
            return;
        }
        if let Some(plan) = &self.upgrade {
            let current = data.changes.iter().find(|op| {
                op["path"] == plan.prior["path"]
                    && op["undone"] == false
                    && op["historical"] != true
                    && matches!(
                        op["action"].as_str(),
                        Some("安装快照" | "升级快照" | "接管快照")
                    )
            });
            if draft == &plan.candidate && current == Some(&plan.prior) {
                return;
            }
            self.checked = false;
            self.upgrade = None;
        }
        if let Some(plan) = Upgrade::preview(&data.skills, &data.changes, draft, agent) {
            self.clear_preview();
            self.key = key;
            self.upgrade = Some(plan);
        }
    }
}

pub(super) fn show(ui: &mut Ui, store: &Store, impact: &TrialImpact, plan: Option<&Upgrade>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(
            ui,
            if impact.shared {
                tr("共享目录")
            } else {
                tr("独立副本")
            },
            14.,
        ));
        caption(ui, msg!("受影响的 Agent · {}", impact.agents.join(" / ")));
    });
    let path = |ui: &mut Ui, title: &str, value: &Path| {
        let label = value
            .strip_prefix(&store.home)
            .map(|p| Path::new("~").join(p).display().to_string())
            .unwrap_or_else(|_| value.display().to_string());
        ui.label(
            RichText::new(format!("{title} · {label}"))
                .size(13.)
                .color(pal().muted),
        )
        .on_hover_text(value.display().to_string());
    };
    path(ui, tr("安装位置"), &impact.target);
    if let Some(plan) = plan {
        path(ui, tr("旧版回退位置"), &plan.rollback_path(store));
    }
}
