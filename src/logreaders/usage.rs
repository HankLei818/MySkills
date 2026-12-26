//! Counters belong to the entire thread, never to an individual skill.
//! Cumulative snapshots replace earlier values. Message streams may repeat
//! an ID many times, so keep only the last usage report for that ID.
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(super) enum Provider {
    Codex,
    Dsh,
    FreeHand,
    Pi,
    Claude,
    Copilot,
}

#[derive(Clone, Copy, Default)]
struct Reading {
    total: Option<u64>,
    input: Option<u64>,
    output: Option<u64>,
    cached: Option<u64>,
    cache_write: Option<u64>,
    reasoning: Option<u64>,
    retries: Option<u64>,
    cost_usd: Option<f64>,
}

fn sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    a?.checked_add(b?)
}

impl Reading {
    fn new(provider: Provider, usage: &Value) -> Self {
        use Provider::*;
        let read = |k: &str| usage[k].as_u64();
        let mut v = Self {
            retries: read("retry_count").or_else(|| read("retryCount")),
            cost_usd: usage["cost_usd"]
                .as_f64()
                .filter(|x| x.is_finite() && *x >= 0.),
            ..Default::default()
        };
        match provider {
            Codex | FreeHand => {
                v.input = read("input_tokens");
                v.output = read("output_tokens");
                v.total = read("total_tokens").or_else(|| sum(v.input, v.output));
                v.cached = read("cached_input_tokens").or_else(|| read("cached_tokens"));
                v.cache_write =
                    read("cache_write_input_tokens").or_else(|| read("cache_write_tokens"));
                v.reasoning = read("reasoning_output_tokens").or_else(|| read("reasoning_tokens"));
            }
            Claude => {
                v.output = read("output_tokens");
                v.cached = read("cache_read_input_tokens");
                v.cache_write = read("cache_creation_input_tokens");
                v.input = sum(sum(read("input_tokens"), v.cached), v.cache_write);
                v.total = read("total_tokens").or_else(|| sum(v.input, v.output));
            }
            Dsh => {
                v.output = read("outputTokens");
                v.cached = read("cacheReadTokens");
                v.input = sum(read("inputTokens"), v.cached);
                v.total = read("totalTokens").or_else(|| sum(v.input, v.output));
            }
            Pi => {
                v.output = read("output");
                v.cached = read("cacheRead");
                v.cache_write = read("cacheWrite");
                v.reasoning = read("reasoning");
                v.input = sum(sum(read("input"), v.cached), v.cache_write);
                v.total = read("totalTokens").or_else(|| sum(v.input, v.output));
            }
            Copilot => {
                v.input = read("inputTokens");
                v.output = read("outputTokens");
                v.cached = read("cacheReadTokens");
                v.cache_write = read("cacheWriteTokens");
                v.total = read("totalTokens");
            }
        }
        v
    }

    // Completeness is field-specific. Missing a cache counter in one message
    // invalidates the cache total without discarding a complete token total.
    fn plus(self, b: Self) -> Self {
        Self {
            total: sum(self.total, b.total),
            input: sum(self.input, b.input),
            output: sum(self.output, b.output),
            cached: sum(self.cached, b.cached),
            cache_write: sum(self.cache_write, b.cache_write),
            reasoning: sum(self.reasoning, b.reasoning),
            retries: sum(self.retries, b.retries),
            cost_usd: self
                .cost_usd
                .zip(b.cost_usd)
                .map(|(x, y)| x + y)
                .filter(|v| v.is_finite()),
        }
    }
}

#[derive(Default)]
pub(super) struct Usage {
    snapshot: Option<Reading>,
    anonymous: Option<Reading>,
    messages: HashMap<String, Reading>,
    source: Option<&'static str>,
    includes_cache: Option<bool>,
}

impl Usage {
    pub fn snapshot(&mut self, usage: &Value, source: &'static str) {
        if usage.is_object() {
            self.source = Some(source);
            self.snapshot = Some(Reading::new(Provider::Codex, usage));
            self.includes_cache = Some(true);
        }
    }

    pub fn message(&mut self, provider: Provider, id: &str, usage: &Value) {
        use Provider::*;
        // A later response without a thread total cannot be safely added to
        // a cumulative counter. Wait for a new complete snapshot instead.
        if self.snapshot.is_some() {
            self.snapshot = Some(Reading::default());
            return;
        }
        self.source = Some(match provider {
            Claude => "claude.message",
            Pi => "pi.message",
            Dsh => "dsh.assistant",
            FreeHand => "freehand.model_call",
            Copilot => "copilot.usage",
            Codex => "codex.response",
        });
        self.includes_cache = match provider {
            FreeHand | Copilot => None,
            _ => Some(true),
        };
        let reading = Reading::new(provider, usage);
        if id.is_empty() {
            self.anonymous = Some(self.anonymous.map_or(reading, |old| old.plus(reading)));
        } else if usage.is_object() || !self.messages.contains_key(id) {
            self.messages.insert(id.to_owned(), reading);
        }
    }

    pub fn finish(self) -> (Option<u64>, Value) {
        let v = self
            .snapshot
            .or_else(|| {
                self.anonymous
                    .into_iter()
                    .chain(self.messages.into_values())
                    .reduce(Reading::plus)
            })
            .unwrap_or_default();
        (
            v.total,
            json!({
                "source":self.source,"input":v.input,"output":v.output,"cached":v.cached,
                "cacheWrite":v.cache_write,"reasoning":v.reasoning,"retries":v.retries,
                "costUsd":v.cost_usd,"inputIncludesCache":self.includes_cache,
                "partial":v.total.is_none()
            }),
        )
    }
}
