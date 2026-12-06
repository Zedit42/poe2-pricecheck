//! Modules shared by the binary and the test suite.
//!
//! `main.rs` builds on this library, so the same code is exercised by both
//! `cargo test` and the shipped executable.

pub mod age;
pub mod app;
pub mod boxes;
pub mod cache;
pub mod capture;
pub mod category;
pub mod category_panel;
pub mod category_ui;
pub mod category_worker;
pub mod config;
pub mod console;
pub mod cursor;
pub mod diag;
pub mod error;
pub mod exchange;
pub mod fetch;
pub mod governor;
pub mod gui;
pub mod hotkey;
pub mod http;
pub mod index;
pub mod instance;
pub mod item_class;
pub mod keyboard;
pub mod leagues;
pub mod normalize;
pub mod overlay;
pub mod overlay_ui;
pub mod panels;
pub mod panels_ui;
pub mod parser;
pub mod placement;
pub mod prices;
pub mod query;
pub mod ratelimit;
pub mod session;
pub mod settings;
pub mod settings_flow;
pub mod settings_panel;
pub mod settings_ui;
pub mod stats;
pub mod trade;
pub mod tray;
pub mod win_style;
pub mod worker;
