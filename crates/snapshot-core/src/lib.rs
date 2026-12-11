//! The validation engine: contract parsing, plan building, SQL verification.
//! No database and no HTTP in this crate.
pub mod config;
pub mod contract;
pub mod plan;
pub mod sql_verify;
