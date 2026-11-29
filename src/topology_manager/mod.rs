//! Topology policy, durable identities, and current observations. Service activation remains gated.

pub mod activity;
pub mod aggregate;
pub mod canvas;
pub mod catalog;
pub mod edits;
pub mod failover;
pub mod identity;
pub mod ids;
pub mod layout;
pub mod model;
pub mod normalize;
pub mod observation;
pub mod rates;
pub mod reader;
pub mod resolver;
pub mod routing_balance;
pub mod speed_explain;
pub mod wan;
pub mod wan_events;
pub mod wan_health;
pub mod wan_lists;
pub mod web_receipts;
pub mod web_view;
pub use resolver::rebalance;
pub mod admission;
pub mod migration;
pub mod parity;
pub mod publication;
pub mod settings;
pub mod source_policy;
pub mod source_rate;
pub mod source_studio;
pub mod store;

pub mod ownership;

pub mod legacy_rate;

mod compiler_sandbox;

pub mod compiler;

pub(crate) mod runtime;

pub(crate) mod coordinator;

pub mod preflight;

mod dhcp_overrides;

pub mod legacy_bounds;

pub mod static_input;

mod shared_static;

pub mod legacy_static;

pub mod staging;

pub(crate) mod enrollment;

pub mod policy_draft;

pub mod enroll_mapping;

pub mod conflicts;

pub mod preview;

pub mod plans;

pub mod live_check;
