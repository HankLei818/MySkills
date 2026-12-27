//! Markdown contains only static labels and numeric coordinates. Never emit
//! user text, paths, URLs or GitHub issue references.
use super::*;
use std::fmt::Write;

fn outcome(value: Outcome) -> &'static str {
    match value {
        Outcome::Pass => "Pass",
        Outcome::Fail => "Fail",
        Outcome::Timeout => "Timeout",
        Outcome::Unknown => "Unknown",
        Outcome::Invalid => "Not comparable",
        Outcome::Missing => "Missing",
        Outcome::Conflict => "Conflict",
    }
}

fn verdict(row: &Row) -> &'static str {
    match row.status {
        Status::Improved => "Improved",
        Status::Same if row.baseline == Outcome::Pass => "Both passed",
        Status::Same => "Neither passed",
        Status::Regression => "Regression",
        Status::Incomplete => "Incomplete",
        Status::Invalid => "Invalid",
    }
}

impl Review {
    pub fn markdown(&self) -> String {
        let c = self.counts;
        let label = match self.exit_code() {
            0 => "No regressions found",
            1 => "Regressions found",
            2 => "Incomplete records",
            _ => "Invalid report",
        };
        let mut output = format!("## MySkills review\n\n**{label}**\n\n");
        for (status, heading) in [
            (Status::Regression, "Regressions"),
            (Status::Incomplete, "Missing or not comparable"),
            (Status::Invalid, "Invalid records"),
        ] {
            let numbers = self.numbers(status);
            if numbers.is_empty() {
                continue;
            }
            write!(&mut output, "- **{heading}**").unwrap();
            for number in numbers {
                write!(&mut output, " `#{number}`").unwrap();
            }
            output.push('\n');
        }
        if !output.ends_with("\n\n") {
            output.push('\n');
        }
        write!(
            &mut output,
            "| Cases | Pairs | Improved | Unchanged | Neither passed | Regressions | Incomplete | Invalid | Missing results |\n| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n| {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            c.cases,
            c.pairs,
            c.improved,
            c.same,
            c.both_failed,
            c.regressions,
            c.incomplete,
            c.invalid,
            c.missing
        ).unwrap();
        if c.both_failed > 0 {
            output.push_str("\nUnchanged pairs include those where neither side passed.\n");
        }
        if !self.rows.is_empty() {
            output.push_str("\n| Case | Client | Repeat | Baseline | Candidate | Result |\n| --- | ---: | ---: | --- | --- | --- |\n");
            for row in &self.rows {
                writeln!(
                    &mut output,
                    "| `#{}` | {} | {} | {} | {} | {} |",
                    row.number,
                    row.client,
                    row.repeat,
                    outcome(row.baseline),
                    outcome(row.candidate),
                    verdict(row)
                )
                .unwrap();
            }
        }
        if !self.issues.is_empty() {
            output.push_str("\n### Records to check\n");
            for issue in &self.issues {
                output.push_str("\n- ");
                if let Some(n) = issue.number {
                    write!(&mut output, "`#{n}` ").unwrap();
                }
                if let Some(n) = issue.client {
                    write!(&mut output, "client {n} ").unwrap();
                }
                if let Some(n) = issue.repeat {
                    write!(&mut output, "repeat {n} ").unwrap();
                }
                match issue.side {
                    Some("baseline") => output.push_str("baseline "),
                    Some("candidate") => output.push_str("candidate "),
                    _ => (),
                }
                write!(&mut output, "`{}`", issue.problem.code()).unwrap();
            }
            output.push('\n');
        }
        output
    }
}
