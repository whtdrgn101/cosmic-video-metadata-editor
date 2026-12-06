// SPDX-License-Identifier: MPL-2.0

//! Discovery and representation of video files on disk.
//!
//! This module is deliberately free of UI concerns beyond the table traits in
//! [`file`], so the scanning logic can be tested and reused independently.

pub mod file;
pub mod scanner;

pub use file::{Column, MediaFile};
pub use scanner::ScanOutcome;
