//! The state of the Live page and all of its text. No input or output here.
pub mod chart;
pub mod day;
pub mod journal;
pub mod text;

use serde::{Deserialize, Serialize};

/// A wait for the bridge is normal up to this time. After it, the page shows a problem.
pub const PROOF_LIMIT: u64 = 180;
/// How late a check can be before the page says that lqosync stopped.
pub const LATE_LIMIT: u64 = 120;
pub const DAY: u64 = 86_400;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Router {
    pub name: String,
    /// A core router: only its WAN lists are used.
    pub core: bool,
    pub online: bool,
    pub ppp: u32,
    pub dhcp: u32,
    pub hotspot: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Wan {
    pub name: String,
    pub up: bool,
    /// The probes give no answer. lqosync keeps the last state.
    pub unknown: bool,
    pub target: f64,
    pub actual: f64,
    pub clients: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Bridge {
    #[default]
    Confirmed,
    Waiting(u64),
    Failed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Writer {
    #[default]
    Off,
    Ok,
    Held,
    Error,
}

/// What `status.json` says, without text that can hold a name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub last_cycle: u64,
    pub next_cycle: u64,
    pub devices: u32,
    pub nodes: u32,
    pub changed: bool,
    pub error: bool,
    pub routers: Vec<Router>,
    pub wans: Vec<Wan>,
    pub wan_changes: u32,
    pub writer: Writer,
    pub bridge: Bridge,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Quiet,
    Device,
    Wan,
    Bridge,
    Box,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Icon {
    Quiet,
    Ok,
    In,
    Out,
    Move,
    Power,
    Bad,
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub t: u64,
    pub end: u64,
    pub kind: Kind,
    pub icon: Icon,
    pub bad: bool,
    pub title: String,
    pub text: String,
    /// Quiet rows: the number of checks.
    pub n: u32,
    pub raw: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    pub t: u64,
    pub from: u64,
    pub to: u64,
    pub label: String,
}

/// The last 24 hours from the journal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Day {
    pub checks: u32,
    pub quiet: u32,
    pub last_write: Option<u64>,
    pub telegram_fail: Option<u64>,
    /// (time, devices)
    pub devices: Vec<(u64, u32)>,
    /// (time, joined, left)
    pub files: Vec<(u64, u32, u32)>,
    /// (time, to the first WAN, to the second WAN, other)
    pub wan: Vec<(u64, u32, u32, u32)>,
    /// The bridge did not confirm from, to. No end: it still waits.
    pub waits: Vec<(u64, Option<u64>)>,
    /// The box was off.
    pub off: Vec<(u64, u64)>,
    /// Newest first.
    pub rows: Vec<Row>,
    /// Oldest first.
    pub moments: Vec<Moment>,
}

/// One message to the browser.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snap {
    pub now: u64,
    /// Seconds east of UTC on the box.
    pub tz: i64,
    /// None: `status.json` is missing or not readable.
    pub status: Option<Status>,
    pub day: Day,
}
