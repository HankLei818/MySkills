//! Index-only preview. Installation paths, not skill names or matching
//! package fingerprints, identify which clients share a live directory.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrialImpact {
    pub target: PathBuf,
    pub agents: Vec<String>,
    pub shared: bool,
    /// Invalidates an open confirmation after a rescan, even for replacements
    /// with an identical package fingerprint.
    pub key: String,
}

fn locations(skill: &Value) -> &[Value] {
    skill["locations"].as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn target<'a>(
    skills: &'a [Value],
    draft: &Value,
    agent: &str,
) -> Option<(&'a Value, &'a Value)> {
    if agent.is_empty() || text(&draft["slug"]).is_empty() {
        return None;
    }
    skills
        .iter()
        .filter(|s| s["slug"] == draft["slug"] && s["id"] != draft["id"])
        .flat_map(|s| locations(s).iter().map(move |l| (s, l)))
        .filter(|(_, l)| l["agent"] == agent && l["scope"] == "个人")
        .min_by_key(|(_, l)| (l["link"] == true, l["broken"] == true, l["blocked"] == true))
}

pub fn trial_impact(skills: &[Value], draft: &Value, agent: &str) -> Option<TrialImpact> {
    let (skill, loc) = target(skills, draft, agent)?;
    let path = text(&loc["path"]);
    if path.is_empty() {
        return None;
    }
    let locations = locations(skill);
    let agents = locations
        .iter()
        .map(|l| text(&l["agent"]))
        .filter(|name| ROOTS.iter().any(|(actual, _)| actual == name))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let shared = locations.len() != 1 || loc["link"] == true;
    let key = key(&json!([
        agent,
        skill["id"],
        skill["version"],
        locations,
        draft["id"],
        draft["version"],
        draft["locations"]
    ])
    .to_string());
    Some(TrialImpact {
        target: PathBuf::from(path),
        agents,
        shared,
        key,
    })
}
