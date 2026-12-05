//! Testlerin ve ikilinin paylastigi moduller.
//!
//! `main.rs` bu kutuphaneyi kullanir; boylece ayni kod hem `cargo test` hem
//! calistirilabilir tarafindan dogrulanir.

pub mod cache;
pub mod config;
pub mod error;
pub mod fetch;
pub mod http;
pub mod index;
pub mod normalize;
pub mod parser;
pub mod ratelimit;
pub mod sinif;
pub mod stats;
