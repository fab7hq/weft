//! Weft's rules: what the record means, and what may be done about it.
//!
//! This crate holds every rule and **nothing that does anything** — no
//! filesystem, no processes, no network, no terminal. That is what makes the
//! rules testable in milliseconds, and what lets a second client agree with
//! the first instead of re-deriving them.
//!
//! The shell that does reach those things lives above: it reads the files,
//! runs `ringframe`, owns the PTYs, and asks this crate what any of it means.

#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::too_many_lines))]

pub mod accounts;
pub mod after_seal;
pub mod ask;
pub mod asks_first;
pub mod board;
pub mod config;
pub mod conversation;
pub mod cron;
pub mod eval_line;
pub mod eval_page;
pub mod eval_stages;
pub mod eval_view;
pub mod export;
pub mod file_pick;
pub mod files;
pub mod harness;
pub mod headless;
pub mod inject;
pub mod ledger;
pub mod limits;
pub mod listen;
pub mod machine;
pub mod markdown;
pub mod models;
pub mod notice;
pub mod offers;
pub mod onboarding;
pub mod own;
pub mod past;
pub mod projects;
pub mod queue;
pub mod readiness;
pub mod record;
pub mod routing;
pub mod seal_questions;
pub mod servers;
pub mod session;
pub mod sessions;
pub mod side;
pub mod signal;
pub mod site;
pub mod skip;
pub mod spoken;
pub mod state;
pub mod steps;
pub mod sync;
pub mod text_keys;
pub mod tree;
pub mod trust;
pub mod turns;
pub mod uses;
pub mod voice;
pub mod weave;
pub mod words;
pub mod work;
pub mod workspace;
pub mod wrapped;
