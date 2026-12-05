//! Modules shared by the binary and the test suite.
//!
//! `main.rs` builds on this library, so the same code is exercised by both
//! `cargo test` and the shipped executable.

pub mod cache;
pub mod capture;
pub mod config;
pub mod error;
pub mod fetch;
pub mod hotkey;
pub mod http;
pub mod index;
pub mod item_class;
pub mod keyboard;
pub mod normalize;
pub mod parser;
pub mod query;
pub mod ratelimit;
pub mod stats;
