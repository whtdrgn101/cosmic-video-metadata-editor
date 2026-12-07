// SPDX-License-Identifier: MPL-2.0

//! Expands the desktop entry and the appstream metainfo from the Fluent
//! strings, so the application's name and description are written once.

// There is no graceful degradation available to a build script: if the desktop
// entry cannot be generated the package is incomplete, and aborting the build
// with the cause is the correct outcome.
#![allow(clippy::unwrap_used)]

use std::{env, fs, path::Path};
use xdgen::{App, Context, FluentString};

fn main() {
    let ctx = Context::new("i18n", env::var("CARGO_PKG_NAME").unwrap()).unwrap();
    let app = App::new(FluentString("app-title"))
        .comment(FluentString("app-comment"))
        .keywords(FluentString("app-keywords"));

    let desktop_entry = app.expand_desktop("resources/app.desktop", &ctx).unwrap();
    let metainfo = app
        .expand_metainfo("resources/app.metainfo.xml", &ctx)
        .unwrap();

    let output = Path::new("target/xdgen/");
    fs::create_dir_all(output).unwrap();
    fs::write(output.join("app.desktop"), desktop_entry).unwrap();
    fs::write(output.join("app.metainfo.xml"), metainfo).unwrap();
}
