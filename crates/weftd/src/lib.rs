//! The daemon: what Weft does, as opposed to what it decides.
//!
//! One per machine, holding every project anyone opens. It owns the pane
//! processes, follows each project's record, runs the RingFrame CLI, and
//! holds what is waiting on a person. Every rule it applies comes from
//! [`weft_core`]; nothing is decided twice.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::too_many_lines))]

pub mod accounts;
pub mod acts;
pub mod agent;
pub mod conversation;
pub mod export;
pub mod fab7;
pub mod files;
pub mod forward;
pub mod harness;
mod kept;
pub mod ledger;
pub mod listen;
pub mod login_path;
pub mod machine;
pub mod onboarding;
pub mod outside;
pub mod pane;
pub mod process;
pub mod readiness;
pub mod receipts;
pub mod record;
pub mod review;
pub mod ringframe;
pub mod routing;
pub mod sent;
pub mod server;
pub mod service;
pub mod signal;
pub mod state;
pub mod sync;
pub mod trust;
pub mod turns;
pub mod units;
pub mod versions;
pub mod voice;
pub mod weave;
