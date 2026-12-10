// SPDX-License-Identifier: MPL-2.0

//! The domain layer: discovering video files and editing their metadata.
//!
//! This module is deliberately free of application state and of `app.rs`, so
//! it can be unit-tested directly.

pub mod edit;
pub mod file;
pub mod genre;
pub mod metadata;
pub mod mkv;
pub mod mp4;
pub mod naming;
pub mod nfo;
pub mod provider;
pub mod scanner;

pub use edit::EditFields;
pub use file::{Column, MediaFile};
pub use genre::Genre;
pub use metadata::{MediaTags, MetadataError, PlannedChange, WriteOutcome, WriteReport};
pub use naming::Patterns;
pub use provider::Provider;
pub use scanner::ScanOutcome;
