# CLAUDE.md

Guidance for working in this repository.

## What this is

A native COSMIC desktop application for editing the metadata of ripped movie and
TV-series video files before they are served from a media server. Rust +
[libcosmic](https://github.com/pop-os/libcosmic) (iced-based), tracking
libcosmic's `main` branch.

Memory safety and speed are explicit project goals: it exists because the
author's earlier Python/PySide prototype (`../tui-meta-editor`, kept only as a
reference for the domain model and naming conventions) was too slow and too
heavy. Prefer a native solution over shelling out or pulling in a large
dependency.

**Current state:** folder selection and file discovery work. Metadata reading
and writing are not implemented. Do not claim otherwise in docs or commits.

## Commands

| Task | Command |
| --- | --- |
| Build (debug) | `just build-debug` |
| Build (release) | `just` or `just build-release` |
| Run | `just run` |
| Lint | `just check` — clippy with `-W clippy::pedantic`, crate **and** tests |
| Test | `just test` |
| Coverage | `just coverage` — fails below 90% line coverage |
| Coverage report | `just coverage-html`, `just coverage-missing` |

**The tree must stay clean under `just check`.** Pedantic clippy is the project
standard, not an optional extra. When a pedantic lint is genuinely wrong for the
situation, silence it narrowly with `#[allow(...)]` plus a comment saying why —
do not loosen the lint level for the crate.

Do not launch the GUI to "verify" a change unless asked. It opens a window on the
author's live desktop and steals focus. `cargo check`, `just check` and
`just test` are the normal feedback loop.

## Testing

**Line coverage must stay at or above 90%.** `just coverage` enforces it and is
part of the definition of done for any change, alongside `just check`. It needs
`cargo-llvm-cov` and the `llvm-tools-preview` rustup component:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
```

`just coverage-missing` prints the unreached lines; `just coverage-html` writes a
browsable report to `target/llvm-cov/html/index.html`.

Three things make this app testable despite being a GUI:

- **`cosmic::Core` implements `Default`**, so `AppModel::for_test()` (a
  `#[cfg(test)]` constructor) builds a real model with no compositor. Every
  `update()` arm is driven through `app.update(Message::…)` and the resulting
  state asserted.
- **`view()` can be called headlessly.** Building the widget tree does not
  render it, so the `the_view_builds_*` tests construct the interface in each
  state — no folder, scanning, empty folder, results, filter matching nothing,
  selection plus errors, drawer open. They assert nothing; their job is to catch
  a panic or a degenerate layout in a state that is otherwise reachable only by
  hand. One such bug (a `Length::FillPortion(0)` column that would have rendered
  at zero width) was found this way.
- **Config tests never touch the real store.** `AppModel::for_test()` sets
  `config_handler: None`, and the tests that do need a handler build one with
  `cosmic_config::Config::with_custom_path` pointed at a throwaway directory
  under `std::env::temp_dir()`, which they remove afterwards. Never call
  `Config::handler` with the real `APP_ID` in a test that writes.

What is deliberately left uncovered, and why:

- `main.rs` — the process entry point; nothing to assert.
- `open_folder_task` — its body awaits the XDG portal, which would put a real
  dialog on screen. The decision logic that surrounds it is covered through
  `Message::FolderPicked` / `Message::FolderDismissed`.
- `Message::LaunchUrl` — calls `open::that_detached`, which would launch a
  browser.
- `update_title`'s window-id branch — needs a mapped window.
- The `else` arm of `Message::ToggleContextPage` — unreachable while
  `ContextPage` has a single variant. It becomes live with the second context
  page; leave it.

When adding a message, add a test for it in the same change. `run_scan` is a
named `async fn` rather than an inline block precisely so a test runtime can
drive it (`tokio::runtime::Builder::new_current_thread`); keep new async work
shaped that way.

Entities from the table model (`table::Entity`) are only meaningful within one
model generation. A rebuilt model reissues the same slotmap keys, so do not
write tests that treat an entity from an older model as invalid — use
`table::Entity::default()` for that.

## Layout

```
src/
  main.rs            entry point: i18n init, window settings, app::run
  app.rs             AppModel, Message, update/view/subscription — all UI
  config.rs          Config, persisted via cosmic-config
  i18n.rs            Fluent loader and the fl!() macro (template code, leave alone)
  media/
    mod.rs           re-exports
    file.rs          MediaFile, the Column enum, table trait impls, formatting
    scanner.rs       blocking directory walk
i18n/en/video_metadata_editor.ftl   every user-facing string
resources/           desktop entry, appstream metadata, app icon
build.rs             expands the desktop entry and metainfo from the .ftl via xdgen
```

`media/` stays free of application state and of `app.rs`: it is the domain layer
and is unit-tested directly. The table trait impls (`ItemCategory`,
`ItemInterface`) live in `media/file.rs` because they are a property of the data,
not of the window.

## Conventions

- **Every file starts with `// SPDX-License-Identifier: MPL-2.0`.**
- **No user-facing string literals in Rust.** Add a message to
  `i18n/en/video_metadata_editor.ftl` and use `fl!("message-id")`. `fl!` resolves
  at compile time, so a missing id is a build error. Diagnostics printed to
  stderr are not user-facing and stay as plain English.
- **Doc comments on every item**, including private ones. Say *why*, not what the
  code already says.
- **No `unwrap`/`expect`/`panic!` outside tests.** Filesystem and dialog errors
  are reported to stderr and the application keeps running; a lost preference or
  an unreadable directory must never take the window down.
- **Blocking I/O never runs on the UI thread.** Wrap it in
  `tokio::task::spawn_blocking` inside a `cosmic::task::future`, as
  `AppModel::scan_task` does.
- **Unit tests live beside the code** in `#[cfg(test)] mod tests`, and name the
  behaviour they pin (`non_recursive_scan_stays_in_the_root`), not the function.
  Tests are linted at the same pedantic level as the crate.
- Format with `cargo fmt`. Rust 2024 edition.

## libcosmic notes worth remembering

These cost time to rediscover:

- `cosmic::widget::table` builds a widget for **every row in its model** — there
  is no virtualization. Filter *before* inserting into the model
  (`AppModel::rebuild_table`), never in `view`, which runs on every redraw. If
  the author's libraries grow past a few thousand files, this is the first thing
  to replace.
- `table::MultiSelect::activate(entity)` **toggles** rather than selects. Row
  selection is therefore mirrored in `AppModel::selected` as a `HashSet<PathBuf>`,
  which also survives the model being rebuilt by a filter or sort change — and is
  what bulk metadata edits will need.
- `table::Model::sort(category, ascending)` returns early if the model is already
  sorted that way, so pass the *new* direction when toggling a column.
- Keyboard shortcuts are not wired up by the menu bar. `KEY_BINDS` is consulted
  both by `menu::items` (to draw the accelerator) and by an
  `iced::event::listen_with` subscription (to act on it). That subscription only
  sees events no widget consumed, which is why typing `o` in the filter field
  does not open the folder dialog.
- `cosmic_config` writes each field as a separate RON file, so any new `Config`
  field needs `Serialize`/`Deserialize` and an entry in the manual `Default` impl.
  Bump `#[version = N]` on a breaking shape change.
- The XDG portal folder dialog returns a `Url`; convert with `to_file_path()` and
  handle the error case — a portal can hand back a non-local URI.

## When adding metadata editing

- Keep container-format work behind a trait in `src/media/`, one module per
  container (mirroring `mkv_editor` / `mp4_editor` in the Python prototype), so
  the UI never learns what a container is.
- MKV editing in the prototype shelled out to `mkvpropedit`. Prefer a Rust crate;
  if an external tool is unavoidable, make it a documented runtime requirement,
  detect it at startup, and degrade gracefully instead of failing at write time.
- Writes are destructive to the author's media library. Any write path needs a
  confirmation step and an accurate preview of what will change.
