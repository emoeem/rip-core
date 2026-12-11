//! Versioned, database-agnostic Report IR contract and fail-closed validator.

pub mod ir;

pub use ir::{from_json, validate_ir, ReportIr};
