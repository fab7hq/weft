//! RingFrame's core: the record, and the commands that write it.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::too_many_lines))]

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod api;
pub mod ask;
pub mod changes;
pub mod cli;
pub mod config;
pub mod decisions;
pub mod digest;
pub mod documents;
pub mod evaluate;
pub mod evidence;
#[cfg(test)]
mod history;
pub mod ids;
pub mod knowledge;
pub mod output;
pub mod profiles;
pub mod read_check;
pub mod reads;
pub mod review;
pub mod schema;
pub mod seal;
pub mod sessions;
pub mod snapshots;
pub mod store;
pub mod tasks;
pub mod unit;
pub mod workspace;

#[cfg(test)]
mod scale;
#[cfg(test)]
mod testing;
