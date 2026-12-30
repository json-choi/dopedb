//! DopeDB without a screen.
//!
//! Projects hold databases in four fixed environments. This crate stores them,
//! keeps their passwords in the operating system's credential store, runs queries
//! under the safety rules, and lets the AI tools on this computer use them only as
//! far as a person allowed.

pub mod ai;
pub mod app;
pub mod browse;
pub mod catalog;
pub mod complete;
pub mod connect;
pub mod error;
pub mod exec;
pub mod import;
pub mod model;
pub mod paths;
mod process;
pub mod safety;
pub mod secrets;
pub mod sql;
pub mod store;
pub mod text;

pub use error::{Error, ErrorKind, Result};
pub use text::{Lang, Text};
