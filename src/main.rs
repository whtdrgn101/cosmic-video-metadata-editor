// SPDX-License-Identifier: MPL-2.0

//! A native COSMIC utility for editing the metadata of ripped video files.

// A test that cannot reach its fixture, or gets the wrong answer, should fail
// loudly and immediately, so tests are exempt from the `unwrap_used`,
// `expect_used` and `panic` denials set in `Cargo.toml`. Non-test code is still
// held to them: `clippy --all-targets` lints the binary with `cfg(test)` off as
// well as on, and the former is where a stray `unwrap` in the application gets
// caught.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod app;
mod config;
mod i18n;
mod media;

fn main() -> cosmic::iced::Result {
    // Get the system's preferred languages.
    let requested_languages = i18n_embed::DesktopLanguageRequester::requested_languages();

    // Enable localizations to be applied.
    i18n::init(&requested_languages);

    // Settings for configuring the application window and iced runtime.
    let settings = cosmic::app::Settings::default().size_limits(
        cosmic::iced::Limits::NONE
            .min_width(1024.0)
            .min_height(768.0),
    );

    // Starts the application's event loop with `()` as the application's flags.
    cosmic::app::run::<app::AppModel>(settings, ())
}
