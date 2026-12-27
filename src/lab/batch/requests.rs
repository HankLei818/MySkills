//! A preview is not a reservation. Durable reservations still happen once
//! per slot inside Archive::claim immediately before invoking a client.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    pub cases: usize,
    pub agents: usize,
    pub arms: usize,
    pub repeat: usize,
    pub total: usize,
    /// Every occupied position, including an interrupted or skipped request.
    pub processed: usize,
    pub pending: usize,
    /// Confirmed by a response; absence of a response is not a refund.
    pub sent: usize,
    /// Explicitly closed before dispatch.
    pub cancelled: usize,
    /// Includes active reservations and errors without a delivery receipt.
    pub uncertain: usize,
    pub now: usize,
    pub remaining: usize,
}

/// `limit` is for the next batch. To enforce a cumulative cap, deduct
/// `processed`, not just the number of confirmed responses.
pub fn budget(cases: usize, agents: usize, repeat: usize, limit: usize) -> Budget {
    let arms = 2;
    let total = cases
        .saturating_mul(agents)
        .saturating_mul(arms)
        .saturating_mul(repeat);
    let now = total.min(limit);
    Budget {
        cases,
        agents,
        arms,
        repeat,
        total,
        pending: total,
        now,
        remaining: total - now,
        ..Default::default()
    }
}

const LIMIT: &str = "本批请求数必须介于 1 和待发送数量之间";

pub(in crate::lab) fn validate_limit(limit: &V, pending: u64) -> Result<()> {
    ensure!(
        limit.as_u64().is_some_and(|v| (1..=pending).contains(&v)),
        LIMIT
    );
    Ok(())
}

/// Keep only coordinates and a digest. Never store approvals in a saved
/// plan, expose its instructions here, or reuse an approval on restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    budget: Budget,
    order: Vec<usize>,
    seal: String,
}

impl Approval {
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    pub fn budget(&self) -> Budget {
        self.budget
    }
}

impl Batch {
    pub fn budget(&self, limit: usize) -> Budget {
        let mut estimate = budget(
            list(&self.plan["cases"]).len(),
            list(&self.plan["agents"]).len(),
            self.plan["repeat"].as_u64().unwrap_or_default() as usize,
            limit,
        );
        estimate.pending = 0;
        let mut blocked = false;
        for row in &self.slots {
            if row["status"] == "pending" && row["sent"] == false {
                estimate.pending += 1;
            } else if row["sent"] == true {
                estimate.sent += 1;
            } else if row["status"] == "missing" && row["sent"] == false {
                estimate.cancelled += 1;
            } else {
                estimate.uncertain += 1;
            }
            blocked |= row["status"] == "running";
        }
        estimate.processed = estimate.sent + estimate.cancelled + estimate.uncertain;
        estimate.now = if blocked {
            0
        } else {
            estimate.pending.min(limit)
        };
        estimate.remaining = estimate.pending - estimate.now;
        estimate
    }

    /// Compute at confirmation and compare again before dispatch. Each call
    /// independently rechecks the selected preview against its frozen input.
    pub fn approval(&self, limit: usize) -> Result<Approval> {
        self.verify(0)?;
        ensure!(
            self.slots.iter().all(|s| s["status"] != "running"),
            "请先核对未结束的请求。"
        );
        let budget = self.budget(limit);
        ensure!(limit > 0 && budget.now == limit, LIMIT);
        let order = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s["status"] == "pending" && s["sent"] == false).then_some(i))
            .take(limit)
            .collect::<Vec<_>>();
        let mut inputs = Vec::with_capacity(limit);
        for &index in &order {
            let row = &self.slots[index];
            let receipt = &self.archive.receipts[index];
            ensure!(
                self.archive.matches(index, row)
                    && *receipt == lab_agent::receipt(&self.inputs[index]),
                "输入或位置与预览摘要不符，请重新核对"
            );
            let runner = self.runners.get(value(&row["agent"])).map(|(_, id)| id);
            inputs.push(json!([receipt["sha256"], runner]));
        }
        let seal = digest(&json!([self.archive.id, self.archive.plan_hash, inputs]));
        Ok(Approval {
            budget,
            order,
            seal,
        })
    }
}
