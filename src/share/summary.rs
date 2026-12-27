//! Public information is constructed from counts, numeric coordinates and
//! fixed codes. Even an explicitly approved body stays out of this view.
use super::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

impl Problem {
    pub fn code(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Unreadable => "unreadable",
            Self::TooLarge => "limit",
            Self::Syntax => "syntax",
            Self::DuplicateKey => "duplicate_key",
            Self::Format => "format",
            Self::Plan => "plan",
            Self::Case => "case",
            Self::DuplicateCase => "duplicate_case",
            Self::Result => "result",
            Self::DuplicateResult => "duplicate_result",
            Self::OutOfPlan => "out_of_plan",
            Self::Missing => "missing",
            Self::Unknown => "unknown",
            Self::Invalid => "invalid",
        }
    }
}

impl Review {
    pub fn numbers(&self, status: Status) -> Vec<u16> {
        let mut seen = BTreeSet::new();
        self.rows
            .iter()
            .filter(|row| row.status == status && seen.insert(row.number))
            .map(|row| row.number)
            .collect()
    }

    pub fn summary(&self) -> Value {
        let c = self.counts;
        let issues = self
            .issues
            .iter()
            .map(|issue| {
                let side = issue
                    .side
                    .filter(|s| matches!(*s, "baseline" | "candidate"));
                json!({"code":issue.problem.code(),"number":issue.number,"client":issue.client,
                "repeat":issue.repeat,"side":side})
            })
            .collect::<Vec<_>>();
        json!({
            "format":"myskills.review-summary/v1","exitCode":self.exit_code(),
            "counts":{"cases":c.cases,"pairs":c.pairs,"improved":c.improved,
                "same":c.same,"bothFailed":c.both_failed,"regressions":c.regressions,
                "incomplete":c.incomplete,"invalid":c.invalid,"missing":c.missing},
            "regressions":self.numbers(Status::Regression),"incomplete":self.numbers(Status::Incomplete),
            "issues":issues
        })
    }
}
