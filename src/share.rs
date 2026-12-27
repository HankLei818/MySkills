//! Read-only, offline review of two recorded results. Parsing a report cannot
//! open a workspace, invoke a client or follow a link.
use std::fmt;
mod export;
mod inspect;
mod markdown;
mod summary;
pub use export::from_report;
pub use inspect::inspect;

pub const MAX_BYTES: usize = 1024 * 1024;
pub const FORMAT: &str = "myskills.review/v1";
const MAX_CASES: usize = 40;
const MAX_CLIENTS: u8 = 2;
const MAX_REPEATS: u8 = 5;
const MAX_RESULTS: usize = MAX_CASES * MAX_CLIENTS as usize * MAX_REPEATS as usize * 2;

pub fn sample() -> &'static str {
    include_str!("share/sample.json")
}

#[derive(Clone, PartialEq, Eq)]
pub struct Body {
    pub task: String,
    pub rule: String,
    pub candidate_task: Option<String>,
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Body { .. }")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    pub number: u16,
    pub body: Option<Body>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    Timeout,
    Unknown,
    Invalid,
    Missing,
    Conflict,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "通过",
            Self::Fail => "未通过",
            Self::Timeout => "超时",
            Self::Unknown => "结果未知",
            Self::Invalid => "结果不可比",
            Self::Missing => "没有记录",
            Self::Conflict => "记录冲突",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Improved,
    Same,
    Regression,
    Incomplete,
    Invalid,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Improved => "改善",
            Self::Same => "不变",
            Self::Regression => "退步",
            Self::Incomplete => "记录不全",
            Self::Invalid => "格式错误",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub number: u16,
    pub client: u8,
    pub repeat: u8,
    pub baseline: Outcome,
    pub candidate: Outcome,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Usage,
    Unreadable,
    TooLarge,
    Syntax,
    DuplicateKey,
    Format,
    Plan,
    Case,
    DuplicateCase,
    Result,
    DuplicateResult,
    OutOfPlan,
    Missing,
    Unknown,
    Invalid,
}

impl Problem {
    pub fn label(self) -> &'static str {
        match self {
            Self::Usage => "请指定一个用例包文件，或用 - 从标准输入读取",
            Self::Unreadable => "无法读取用例包。请检查文件大小和读取权限。",
            Self::TooLarge => "报告超过大小或条数限制",
            Self::Syntax => "无法解析报告，请检查 JSON 格式",
            Self::DuplicateKey => "同一对象中有重复字段",
            Self::Format => "不支持此报告格式或版本",
            Self::Plan => "对照类型、客户端数或重复次数无效",
            Self::Case => "题号、题面或验收条件无效",
            Self::DuplicateCase => "题号重复，无法确定对应题目",
            Self::Result => "结果字段、侧别或取值无效",
            Self::DuplicateResult => "同一题、客户端、轮次和侧别有多条记录",
            Self::OutOfPlan => "结果不在计划内",
            Self::Missing => "缺少该侧结果",
            Self::Unknown => "结果未知，无法比较",
            Self::Invalid => "执行条件不符，无法比较",
        }
    }

    fn malformed(self) -> bool {
        !matches!(self, Self::Missing | Self::Unknown | Self::Invalid)
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl std::error::Error for Problem {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issue {
    pub problem: Problem,
    pub number: Option<u16>,
    pub client: Option<u8>,
    pub repeat: Option<u8>,
    pub side: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub cases: usize,
    pub pairs: usize,
    pub improved: usize,
    pub same: usize,
    /// A subset of unchanged pairs. A timeout counts as a non-pass.
    pub both_failed: usize,
    pub regressions: usize,
    pub incomplete: usize,
    pub invalid: usize,
    /// Number of absent side records, not the number of affected pairs.
    pub missing: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub comparison: &'static str,
    pub clients: u8,
    pub repeats: u8,
    pub cases: Vec<Case>,
    pub rows: Vec<Row>,
    pub issues: Vec<Issue>,
    pub counts: Counts,
}

impl Review {
    /// Zero means no observed regression. Both sides may still have failed.
    pub fn exit_code(&self) -> u8 {
        if self.issues.iter().any(|i| i.problem.malformed()) || self.counts.invalid != 0 {
            3
        } else if self.counts.incomplete != 0 {
            2
        } else if self.counts.regressions != 0 {
            1
        } else {
            0
        }
    }
}

mod files;
pub use files::{read_bounded, read_file, write_new};
