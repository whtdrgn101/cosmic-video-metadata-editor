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

**Current state:** folder selection, file discovery, ticking files in the grid,
the metadata editor panel (title, year, genre), **writing** title, year and
genre to MP4/M4V and MKV/WebM files, **series sequencing** (season plus a
starting episode, numbered one per file), **file renaming** from a pattern
(including `%Year%` and `%ProviderId%`, for Jellyfin's `Title (Year)
[tmdbid-NNN]` convention), **`.nfo` sidecars** carrying a plot, a sort title
and a provider identifier, and a **settings page** for the four naming patterns
all work, behind a confirmation that shows what each file holds now, what it
will be called, and which sidecar it will get. Reading tags back is implemented
and is what the preview is built from. Not implemented: collection fields,
cast and crew, and reading a sidecar back. Do not claim otherwise in docs or
commits.

## Commands

| Task | Command |
| --- | --- |
| Toolchain | pinned by `rust-toolchain.toml`; rustup installs it on first use |
| Build (debug) | `just build-debug` |
| Build (release) | `just` or `just build-release` |
| Run | `just run` |
| Format | `just fmt` |
| Lint | `just check` — clippy over the crate **and** tests, `-D warnings` |
| Test | `just test` |
| Coverage | `just coverage` — fails below 90% line coverage |
| Coverage report | `just coverage-html`, `just coverage-missing` |
| Dependency audit | `just deny` — advisories, licenses, bans, sources |
| **Everything** | **`just lint`** — every gate, in CI's order |

**`just lint` is the definition of done**, not `just test`. It runs
`fmt-check`, `check`, `test`, `coverage` and `deny` in the same order
`.github/workflows/ci.yml` does, so a green run locally means a green run in
CI.

**The toolchain is pinned in `rust-toolchain.toml`** (currently 1.100.1, with
`clippy`, `rustfmt` and `llvm-tools-preview`). This is not optional bookkeeping:
`Cargo.toml` denies the whole `clippy::pedantic` group, so a floating `stable`
means **any new Rust release can turn CI red with no code change**. That is
exactly what happened once — the author's machine was on 1.97.1 while CI
installed 1.100.1, and `assert_is_empty` and `map_unwrap_or` began firing on 18
call sites that had always been clean locally.

To upgrade the toolchain: bump `channel`, run `just lint`, fix whatever the new
clippy finds, and commit the bump together with its fixes. Never bump it in a
commit that does anything else.

**`rust-version` in `Cargo.toml` is deliberately *lower* than that pin, and the
gap is load-bearing.** The Flatpak builds against
`org.freedesktop.Sdk.Extension.rust-stable`, whose newest release anywhere is
1.98.1 — the 26.08 branch this application targets ships 1.98.0. So 1.98 is the
real ceiling for anything that has to compile in a package, and `rust-version`
records it. Nothing else in the dependency graph asks for more than 1.93
(libcosmic), so this crate was the only thing standing between the project and
a working Flatpak; `Option::map_or_default` was the single 1.100 API in use and
is now `map_or_else(String::new, …)`, which is what `app.rs` already used.

Development still happens on the pinned 1.100.1, because its clippy is
stricter. The two numbers do different jobs: the pin keeps lints reproducible,
and `rust-version` is what `clippy::incompatible_msrv` reads, so reaching for a
1.99-or-newer API fails `just check` on the author's machine rather than inside
a Flatpak build nobody runs until release. **Raising `rust-version` breaks
packaging** — check what the SDK extension actually ships before touching it.

**Lint levels live in `Cargo.toml`, not on the command line.** The `[lints.rust]`
and `[lints.clippy]` tables are what make pedantic clippy apply to `cargo
check`, `cargo build` and rust-analyzer in an editor — not only to `just
check`. Do not move them back to a `-W` flag: that would make the editor stop
showing what CI will fail on.

What is denied, and why it is denied rather than warned:

- `pedantic` — the project standard, with `priority = -1` so a narrow
  `#[allow(...)]` still wins. When a pedantic lint is genuinely wrong for the
  situation, silence it narrowly with a comment saying why; never loosen the
  level for the crate.
- `unsafe_code` is **forbidden** (not merely denied, so it cannot be
  re-allowed). A malformed container must produce an error, not undefined
  behaviour.
- `unwrap_used`, `expect_used`, `panic` — the rule under Conventions, now
  enforced by the compiler instead of by review. Tests are exempt via
  `#![cfg_attr(test, allow(...))]` at the crate root in `main.rs`; `clippy
  --all-targets` still lints the binary with `cfg(test)` off, which is where a
  stray `unwrap` in application code gets caught. `build.rs` allows them per
  file, because a build script has nothing to degrade to.
- `just check` additionally passes `-D warnings`, which catches the clippy
  lints that are warn-by-default (style, complexity, perf) and rustc's own
  warnings such as dead code. Clippy groups set to `deny` in `Cargo.toml` do
  not cover those.

**Editor diagnostics must match CI.** rust-analyzer defaults to `cargo check`,
which ignores every `clippy::` lint that `Cargo.toml` denies — so an editor left
on defaults stays silent about the things `just check` fails on.
`.zed/settings.json` points rust-analyzer at clippy for exactly that reason
(`cargo.allTargets` is already true by default, so test code is linted too).
Keep an equivalent setting for any other editor. If diagnostics look stale after
a toolchain or lint change, restart the language server: editing
`.zed/settings.json` is one way, and it is why a batch of errors can appear to
vanish on its own.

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
- `media/mp4.rs`, the `None` arms of `primary_tag()` and `primary_tag_mut()` —
  `lofty` hands back an `Ilst` tag for every valid MP4, including one muxed with
  no metadata boxes at all (`fixtures/bare.mp4` proves it). The arms stay
  because the alternative is an `unwrap`, and a future `lofty` could change.
- `media/mkv.rs`, the final `Err(error)` arm of `plan()` — reached only by a
  file that passes `fastmkv::open` and is then refused for a reason other than
  needing a reseat. Not worth hand-building a container for.
- `media/metadata.rs`, the exhausted-name arm of `temp_path` — needs 65 535
  staging files to already exist beside one video.
- `media/metadata.rs`, the defensive arms inside `rename` and
  `flag_name_clashes` — a path with no parent, a target equal to the source, and
  a target that appeared since the plan was built. `plan` already rules the
  first two out and reports the third as `NameProblem::Taken`; the arms stay
  because they are the last thing between a pattern and the filesystem.
- `open_folder_task` — its body awaits the XDG portal, which would put a real
  dialog on screen. The decision logic that surrounds it is covered through
  `Message::FolderPicked` / `Message::FolderDismissed`.
- `Message::LaunchUrl` — calls `open::that_detached`, which would launch a
  browser.
- `update_title`'s window-id branch — needs a mapped window.

When adding a message, add a test for it in the same change. The editor's
enabling rules are pinned by `update_needs_both_a_ticked_file_and_a_filled_field`
and `update_is_blocked_while_the_year_is_half_typed`; keep those honest as
`Update` grows a real implementation. `run_scan` is a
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
    genre.rs         the Genre vocabulary
    naming.rs        %Token% patterns, zero padding, file-name sanitizing
    nfo.rs           .nfo sidecars: the XML, where it goes, what refuses it
    provider.rs      the TMDb/TVDb/IMDb vocabulary and identifier shapes
    edit.rs          EditFields: the editor's values and their validity rules
i18n/en/video_metadata_editor.ftl   every user-facing string
resources/           desktop entry, appstream metadata, app icon
flatpak/             the Flatpak manifest, named for the app id, and cargo-sources.json
LICENSE              MPL-2.0, installed into the package; Flathub requires it
build.rs             expands the desktop entry and metainfo from the .ftl via xdgen
clippy.toml          `doc-valid-idents` only; lint *levels* stay in Cargo.toml
```

`media/` stays free of application state and of `app.rs`: it is the domain layer
and is unit-tested directly. The table trait impls (`ItemCategory`,
`ItemInterface`) live in `media/file.rs` because they are a property of the data,
not of the window.

## Series sequencing and renaming

Both are **off by default** and each has its own switch, because they are
different promises: one changes what a tag says, the other moves the user's
file.

- **The episode field is where the sequence starts, not a value shared by every
  file.** Ticking ten files with season 1, episode 1 gives them E01 through E10,
  in the order `checked_paths()` returns, which is sorted. A single shared
  number would make every file want one name and would have been a
  data-destroying default.
- **Numbering skips files that will not be written.** `plan` reads every file
  *before* assigning numbers, so an unsupported `.avi` in the middle of a
  season does not consume an episode number and leave a gap. The same reasoning
  drives `AppModel::editable_checked`, which is what the panel's range preview
  and the overflow check count.
- **The sequence refuses to wrap.** `episode_at` returns `None` past
  `naming::MAX_NUMBER` rather than clamping, and `sequence_overflows` turns that
  into a disabled button with a reason.
- **A title is required for either switch**, since both build a name from it.
  `EditFields::title_is_required` and `title_is_unusable_as_a_name` are what the
  panel reports; `blocking_problem` picks the single most useful one to show.

### Naming patterns

`media/naming.rs` owns the pattern language: `%Title%`, `%Year%`, `%Season%`,
`%Episode%` and `%FileExtension%`, matched case-insensitively. Four patterns
are stored in `Config` as separate `String` fields — film title, episode title, film file
name, episode file name — and surfaced by the settings page through the
`PatternField` enum in `app.rs`, so adding a pattern is a variant rather than
four new messages.

Rules worth keeping:

- **An unrecognized token is left verbatim**, not dropped, so `%Studio%` shows
  up in the preview as a visible typo instead of silently shortening the name.
- **A blank pattern falls back to its default** in `Config::patterns()`, because
  an empty pattern would name every file the same thing. The default is also the
  field's placeholder, so the fallback is visible.
- **The metadata title keeps the title as typed; only file names are
  sanitized.** `Face/Off: The Movie` is a perfectly good tag and a terrible file
  name, so the tag keeps its punctuation and the file becomes
  `Face Off The Movie.mkv`. `sanitize_title` replaces the Windows *and* POSIX
  reserved set with spaces (these files get served over SMB), collapses the
  whitespace that creates, and drops trailing dots.
- **`is_safe_file_name` is checked on the whole expanded name**, not only the
  title, because the patterns themselves are user-editable: a pattern of
  `../%Title%.%FileExtension%` would otherwise move the file out of its folder.
- **The film file name default carries the year**:
  `%Title% (%Year%).%FileExtension%`, because that is how Jellyfin identifies a
  film. It is the only default that asks for a field the user may not have
  filled in, which is what the rule below is for. Note that changing a default
  reaches an existing install only through **Restore defaults** — every pattern
  already in `cosmic-config` keeps its stored value.
- **A pattern that asks for a value the user has not given blocks the write.**
  `%Year%` exists for Jellyfin, which matches a film on `Title (Year)` in the
  file name — and a missing year would expand to nothing and leave
  `Serenity ().mkv`. `naming::uses_token` is what asks, and
  `AppModel::year_is_required` only asks about the patterns that will actually
  be applied: the title pattern needs a title to compose from, the file pattern
  needs renaming to be on. A half-typed year is left to the field's own range
  error rather than reported twice. The same shape is what any future token
  with no sensible empty form should use.

### Sidecars and provider identifiers

Both exist because **Jellyfin barely reads embedded Matroska tags**, which was
established by reading Jellyfin's own sources rather than assumed: a team member
said in 2024 that the library it parses with does not support Matroska tags,
what arrives comes through `ffprobe` and does not cover all fields, and "prefer
embedded titles over filenames" has years of reports of doing nothing for
films. Writing a correct `SUMMARY` or `SORT_WITH` into an MKV would therefore
be work the server ignores. Two things it does read:

- **An identifier in the file name.** Jellyfin's documentation says identifiers
  may be given "in your movie/show file or folder name", so renaming — which
  this application already does safely — is enough. `%ProviderId%` expands to
  the whole tag (`tmdbid-680`) rather than the bare number, so one token serves
  all three providers; the brackets belong to the pattern, because Jellyfin
  takes `[]`, `()` and `{}` and the choice is the user's.
- **A `.nfo` sidecar.** The documentation is explicit that local `.nfo`
  metadata cannot be disabled and takes priority over remote providers like
  TMDb. So `media/nfo.rs` is where the plot and the sort title live; they are
  deliberately **not** written to either container.

Rules worth keeping:

- **An identifier is per-file, never per-selection.** Every other editor field
  is one value broadcast over a ticked batch. An identifier names one title,
  and Jellyfin reads one on an episode file as *that episode's* own, so even a
  series cannot share one. `AppModel::provider_id_is_ambiguous` refuses the
  write when a pattern asks for an identifier and more than one editable file
  is ticked. Numbering is the only per-file field, and only because a sequence
  can be derived; a set of identifiers cannot.
- **A sidecar is named from the video's stem, so two rips of one film clash.**
  `Film.mkv` and `Film.mp4` do not collide as videos — the extension keeps them
  apart — but both want `Film.nfo`. `flag_sidecar_clashes` is a separate pass
  from `flag_name_clashes` for exactly that reason, and reports both halves.
- **A sidecar this application did not write is refused, not replaced.** One
  from tinyMediaManager may hold a curated plot and a full cast, and replacing
  it with these few fields would be a silent loss. `nfo::plan_for` treats the
  sidecar beside the file's *current* name as its own, which is what makes
  re-running the same edit work instead of being write-once.
- **The sidecar takes the name the rename gives the file**, since Jellyfin
  pairs the two by name. That is why `apply_one` writes it last.
- **An empty sidecar is never written.** Local metadata outranks TMDb, so a
  sidecar holding only a root element would actively stop Jellyfin filling the
  gaps in rather than merely saying nothing.
- **XML is escaped, not stripped.** One bare `&` makes Jellyfin discard the
  whole sidecar, so `Fire & Ice` would cost every field in the file rather than
  just that one.

### Renaming never overwrites

Every way a rename could destroy a file is caught while planning, so the
confirmation can explain it and the file can be skipped:

- `NameProblem::Duplicate` — two ticked files want one name. Renaming without
  sequencing does this to a whole selection, so **both** halves of a clash are
  reported, not just the second. Note that extension is part of the name, so an
  MKV and an MP4 rip of the same film do not clash.
- `NameProblem::Taken` — a file outside the selection already has that name.
- `NameProblem::Unusable` — the expanded name cannot be a file name.

A planned rename that would shift `E01` onto an `E02` that is itself being
renamed is **refused rather than resolved**. Doing it safely needs an ordered
dance through temporary names, and quietly overwriting a rip is not an option.
The user can rename in two passes.

**A write reports where every file ended up, and the library follows it.**
`WriteOutcome` is a struct rather than a `(path, result)` tuple precisely
because a write can move its file: it carries `renamed_to`, `summarize` turns
the successful ones into `WriteReport::renamed`, and `AppModel::finish_write`
then calls `adopt_renames` before showing the report. That matters twice over,
because both the grid *and* `AppModel::checked` are keyed by path — without it a
renamed row keeps a name that no longer exists, and its tick is dropped as
missing the next time a scan lands.

**A move that happened is reported even when a later step failed.** `apply_one`
returns the destination *and* the result as two separate answers, because the
sidecar is written after the rename: a sidecar failure must not hide a move, or
the grid would be left pointing at a path that is gone. The destination is only
ever set after `fs::rename` returned success, so this still never claims a
rename that did not happen — which is the invariant that matters. Do not
"simplify" `summarize` back into only reporting renames for successful
outcomes; `a_sidecar_write_that_fails_still_reports_where_the_file_went` pins
it.

`finish_write` then rescans the folder, because a tag write changes
modification times even when nothing is renamed, and the Modified column would
otherwise be stale. The rescan is a *correction*: `adopt_renames` already left
the library correct on its own, which is what keeps the behaviour right when
there is no folder to rescan.

`apply` writes tags first and renames second. That order is deliberate: the tag
write is staged and atomic and is much more likely to be refused, so failing
there leaves the file's name untouched — a far easier state to recover from than
a renamed file with stale metadata. The existence check inside `rename` cannot
close the race with the plan completely, but it means winning that race is the
only way to lose data.

## Packaging

The application ships as a Flatpak. `flatpak/` holds the manifest, named after
the app id, plus the generated `cargo-sources.json`. `just flatpak-sources`,
`flatpak-build`, `flatpak-run`, `flatpak-lint` and `flatpak-clean` wrap the
whole loop; `flatpak-build` and `flatpak-lint` need `org.flatpak.Builder`
installed from Flathub.

**The app id is `io.github.whtdrgn101.cosmic-video-metadata-editor`, and the
hyphens are not cosmetic.** Flathub derives a repository URL from the id and
requires it to resolve, so the id has to spell the repository exactly:
`io.github.whtdrgn101.VideoMetadataEditor` pointed at a 404, because GitHub
matches repository names case-insensitively but treats hyphens literally. A
hyphen is legal in the final component only — 276 Flathub applications use one.
The id also keys `cosmic-config`, so changing it again orphans every stored
preference, and Flathub treats a rename as a resubmission. It is settled.

libcosmic's `single-instance` feature is what made the hyphen safe to adopt:
`dbus_activation::object_path` rewrites `-` to `_` before building the object
path, and D-Bus permits hyphens in a bus name even though an object path
forbids them. Without that rewrite the application would have failed to serve
its own activation interface at startup.

Rules worth keeping:

- **Every dependency is a declared source, because the build has no network.**
  `cargo-sources.json` is generated from `Cargo.lock`, so the two move together
  — regenerate it in the same commit as any dependency change or the build
  fails on a crate it cannot fetch. The git dependencies make this file large.
- **Permissions stay minimal, and that is now tested rather than hoped.** The
  application reaches the user's files through the XDG portal, so the manifest
  carries no `--filesystem` grant for the library at all. The open question was
  whether a folder picked through the portal gives more than read access to the
  files chosen, since this application both *creates* a file that was never
  picked — a `.nfo` sidecar — and *moves* one, neither of which is the portal's
  simple case. Both were confirmed working in the packaged application on
  2026-12-14: a sidecar written beside a video, and a rename applied to the
  video itself. That is the whole of what the application does to a user's
  disk, so the permission set is complete. Do not add `--filesystem=xdg-videos`
  or anything broader without a specific failure to point at — an unnecessary
  static permission is a rejection reason, and this one has been shown to be
  unnecessary.
- **`--filesystem=xdg-config/cosmic:ro` needs a Flathub linter exception**
  (`finish-args-unnecessary-xdg-config-cosmic-ro-access`), requested in its own
  pull request and explaining which COSMIC settings are read. It is how the
  application follows the desktop's theme.
- **The metainfo must carry screenshots before any Flathub submission.** They
  are mandatory for a graphical application, exactly one must be
  `type="default"`, and each image URL must be pinned to a tag or a commit
  rather than a branch. `resources/app.metainfo.xml` holds a commented template.
- **Flathub forbids AI-generated or AI-assisted manifests outright**, and
  disclosure does not exempt them. It also forbids AI tools from opening the
  submission pull request or writing its commit messages and descriptions.
  Other generated material has to be disclosed and is judged at reviewer
  discretion. Anything in `flatpak/` is therefore the author's to write.
- **The icon's SPDX header has to stay short, and the design notes belong
  inside the root element.** `flatpak build-export` validates every exported
  icon with gdk-pixbuf, which identifies an SVG by sniffing for `<svg` near the
  start of the file. A long comment above the root element pushed it to byte
  625 and the build failed at the very last step with "Format not recognized",
  after compiling every crate. One line of licence header leaves it at byte 81,
  which is found. `flatpak-validate-icon 512 512 <path>` reproduces the check in
  a second, without a build.
- **A local build cannot use Flathub's `flathub-build` wrapper.** That wrapper
  passes `--sandbox`, which refuses the `dir` source's `"path": ".."` — so the
  layout Orbit documents for a local build is incompatible with the command
  Orbit documents for building it. `just flatpak-build` calls `flatpak-builder`
  directly instead, and additionally needs `--disable-rofiles-fuse`, because
  rofiles-fuse cannot get a FUSE mount from inside the Builder flatpak once
  `--sandbox` is off. Both go away when the source becomes a `git` source
  pinned to a tag, which is what a Flathub submission uses.
- **`just flatpak-lint` runs before a build and `flatpak-lint-built` after
  one.** Only the second composes the appstream, which is where
  `metainfo-missing-screenshots` is caught — the pre-build check passes without
  them.
- **Orbit is a separate step from the package.** `orbit.system76.com/contribute`
  files a catalogue entry — name, description, repository, a *direct* icon URL
  and developer — as JSON in a fork of `cosmic-ext-orbit.github.io`. A
  `github.com/.../blob/...` link serves HTML and will not render; the icon
  needs the `raw.githubusercontent.com` form. Standalone applications package
  to Flathub, not to `pop-os/cosmic-flatpak`, which is for Panel and Dock
  applets.

## Conventions

- **Every file starts with `// SPDX-License-Identifier: MPL-2.0`.**
- **No user-facing string literals in Rust.** Add a message to
  `i18n/en/video_metadata_editor.ftl` and use `fl!("message-id")`. `fl!` resolves
  at compile time, so a missing id is a build error. Diagnostics printed to
  stderr are not user-facing and stay as plain English. Two things are data
  rather than interface and stay untranslated: file extensions, and the genre
  names in `media/genre.rs`, which are written into files and read back by media
  servers.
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
- Format with `cargo fmt`. Rust 2024 edition. `just fmt-check` gates it, so
  formatting drift fails the build rather than accumulating.

## Dependency policy

`deny.toml` is checked by `just deny` (cargo-deny) and exists mainly because
this project carries git dependencies — one of them unpublished and
unmaintained — plus roughly 900 transitive crates from libcosmic that nobody
is going to audit by hand.

Four decisions in it are deliberate and should not be casually changed:

- **`all-features = false`.** The graph is checked with the features this
  application actually builds, not `--all-features`. libcosmic has optional
  dependencies that are GPL-3.0-or-later (`cosmic-settings-config`, via
  pop-os/cosmic-settings-daemon). Those are not in this binary. Checking with
  `--all-features` would force them to be pre-approved; checking the real graph
  means that if a feature is ever enabled that pulls one in, `just deny` fails
  and the decision gets made in the open.
- **`unmaintained = "workspace"`.** Only direct dependencies are flagged.
  `"all"` reports six crates deep inside libcosmic's tree — rustybuzz,
  ttf-parser, zvariant, zbus_names, paste, basic-toml — none of which this
  project can act on, and an ignore list for them would grow until it hid
  something real. The workspace scope is what caught `chrono`. **Security
  vulnerabilities remain an error for every crate in the tree, however deep**;
  only the unmaintained *advisory* is scoped.
- **`unknown-git = "deny"` with an explicit `allow-git`.** Adding a git
  dependency has to be a deliberate act. The `pop-os` org is allowed wholesale
  via `allow-org`, since trusting it is implied by using libcosmic at all.
- **`[[licenses.clarify]]` entries.** Ten crates declare no `license` field.
  Each expression was read off the LICENSE file in that crate's own repository,
  not guessed: the libcosmic workspace members are MPL-2.0, `dnd` and `mime`
  come from pop-os/window_clipboard (MIT), and `apply` ships the Unlicense
  text. Re-check these if the libcosmic pin moves.

`xdgen` is GPL-3.0-only and is recorded as an explicit licence exception. It is
a **build** dependency: it generates the desktop entry and metainfo at build
time and is not linked into the shipped binary, the same way a GPL compiler
does not make its output GPL.

**Dates use [`jiff`](https://crates.io/crates/jiff), not `chrono`.** `chrono` is
unmaintained (RUSTSEC-2026-0543) and was a direct dependency used for exactly
one thing: rendering a file's modification time. Do not reintroduce it.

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
- Quitting closes the main window (`iced::window::close`) rather than calling
  `iced::exit` outright, so the runtime performs its usual shutdown. `exit` is
  only the fallback for when no window is mapped, which is the case under test.
- **Settings and About are header-bar icon buttons, not menu entries.**
  `header_end` returns a gear (`emblem-system-symbolic`) and a question mark
  (`help-about-symbolic`), each opening its `ContextPage`; there is no View
  menu. A second press closes the drawer, because `toggle_context_page` reads
  asking for the page already showing as asking to put it away, and
  `AppModel::drawer_button` marks the button selected while that page is up.
  `MenuAction` therefore holds no `About` or `Settings` variant — anything
  reachable only from the header bar sends its `Message` directly.
- Keyboard shortcuts are not wired up by the menu bar. `KEY_BINDS` is consulted
  both by `menu::items` (to draw the accelerator) and by an
  `iced::event::listen_with` subscription (to act on it). That subscription only
  sees events no widget consumed, which is why typing `o` in the filter field
  does not open the folder dialog.
- `cosmic_config` writes each field as a separate RON file, so any new `Config`
  field needs `Serialize`/`Deserialize` and an entry in the manual `Default` impl.
  Bump `#[version = N]` on a breaking shape change.
- `widget::toggler` ships with `spacing` of **0.0**, which runs its label into
  its switch. Always set `.spacing(...)`. Watch for the same default on other
  widgets that pair a label with a control.
- The table widget has no checkbox cell. The tick boxes in the grid are the
  `Column::Checked` column's *icon*, chosen from `MediaFile::checked`, because
  `ItemInterface::get_icon` only sees the row and never the model's selection
  state. That means `MediaFile::checked` must be kept in step with
  `AppModel::checked` — `toggle_row` does it for one row, `rebuild_table` for all
  of them. Clicking anywhere in the row toggles the box; there is no separate
  hit target.
- The XDG portal folder dialog returns a `Url`; convert with `to_file_path()` and
  handle the error case — a portal can hand back a non-local URI.

## When adding metadata editing

This is **done** for title, year and genre. The shape to keep:

- `media/metadata.rs` holds the `ContainerIo` trait, the extension dispatch
  (`backend_for`), the naming decisions (`plan`, `compose`,
  `flag_name_clashes`), and the staging helpers. `media/mkv.rs` and `media/mp4.rs`
  are one backend each. The UI never learns what a container is: `app.rs` calls
  `metadata::plan` and `metadata::apply` and nothing else.
- **A new container is a new module plus one arm in `backend_for`.** Nothing in
  `app.rs` should need touching.
- **Every write is staged.** `replace_via_temp` copies the file to a sibling,
  edits the copy, and renames it over the original; `build_via_temp` is the same
  for a backend that rebuilds rather than patches. The staging file is a
  *sibling* so the rename stays on one filesystem and is atomic. Never write to
  the user's file directly, however safe a library claims to be.
- **Writing is confirmed, never immediate.** `Message::Update` only reads: it
  produces a `Vec<PlannedChange>` holding what each ticked file currently
  carries, the title it will be given and the name it will be called, and that
  becomes `Modal::Confirm`. `Message::ConfirmUpdate` passes *the confirmed plan
  itself* to `metadata::apply`, not a list of paths and not
  `AppModel::checked`, so the composed title and the new name that get applied
  are literally the ones the user saw. `PlannedChange` is the instruction, not a
  hint.
- **Only filled fields are written.** A blank title leaves the existing title
  alone. That is what makes a bulk edit over a season useful, and
  `a_blank_field_leaves_what_the_file_already_holds` pins it in both backends.
- One file failing never stops the rest; `metadata::apply` reports each outcome
  and `summarize` turns them into the report dialog.
- Genres that are not in `Genre` are kept in `MediaTags::unknown_genre` so a
  preview shows the user what is really there rather than claiming no genre.

### Backends in use

`lofty` for MP4/M4V, `fastmkv` for MKV/WebM. Both were verified against real
containers before being adopted, not chosen from documentation.

Two things cost time to find and are easy to regress:

- **`lofty` must not parse properties.** `ParseOptions::new().read_properties(false)`
  is required: `lofty` is an audio library and its MP4 property reader fails
  with "file contains no audio tracks" on a video-only file, which a legitimate
  rip can be. `fixtures/silent.mp4` and the test
  `a_video_only_file_can_still_be_tagged` exist to keep this switched off.
- **`lofty` maps no `Year` key for MP4.** Its `ilst` table only has
  `\u{a9}day => RecordingDate`, so `ItemKey::Year` can be neither written nor
  read in an MP4. Do not add it back as a fallback; it is unreachable.

**`fastmkv` is pinned to an exact revision** in `Cargo.toml`, and must stay
pinned: it is unpublished on crates.io and its README says plainly that the API
will change. Before moving the pin, re-run `just test` — the MKV tests exercise
tag patching, the reseat rebuild, and the refusal path, so they will catch a
behaviour change rather than only a compile error.

`fastmkv`'s design is worth knowing because the error handling depends on it:
`open` checks the whole structure and `plan` decides every byte, and **both
refuse before touching the file**. A `Refused` therefore guarantees the file is
unchanged, which is why `convert_error` keeps it distinct from an `Io` failure.
Its `Plan::apply` can leave a file part-written, which is why writes here always
go through a staged copy.

### Crate survey (checked 2026-12-06)

**MP4 is solved.** [`lofty`](https://crates.io/crates/lofty) writes iTunes-style
`ilst` tags, is actively maintained (v0.26, released the day before this survey,
~1.9M downloads), and covers other formats behind one API.
[`mp4ameta`](https://crates.io/crates/mp4ameta) is the narrower purpose-built
alternative (v0.13, ~1M downloads) but has been quiet since May 2025 — `lofty`
uses it as its MP4 backend, so prefer `lofty`.
[`mp4box`](https://crates.io/crates/mp4box) has an `edit` feature that fixes up
box sizes and chunk offsets, useful if tag writing needs to grow the file.

**MKV, as surveyed:** no crate *appeared* to edit Matroska tags in place well
enough to point at a real library. `fastmkv` was then tested directly and
adopted anyway — see "Backends in use" above for what that commits us to. The
rest of the survey stands:

- [`matroska`](https://crates.io/crates/matroska) (v0.30) and
  [`matroska-demuxer`](https://crates.io/crates/matroska-demuxer) (v0.8) parse
  tags but are read-only.
- [`oxideav-mkv`](https://crates.io/crates/oxideav-mkv) (v0.0.12) has `MkvTag`
  write support, but it applies while muxing — it rebuilds the file.
- [`mkv-element`](https://crates.io/crates/mkv-element) (v0.4) is a low-level
  EBML element reader/writer. Correct foundation, but the in-place tag surgery
  would be ours to write and to get right.
- [`fastmkv`](https://github.com/monomadic/fastmkv) is exactly the right shape
  ("edit Matroska tags without touching the media"). It is unpublished on
  crates.io, has 0 stars, and has had no commit since 2026-10-02 — but it holds
  3 400 lines of dependency-free code with its own test suite, and it does what
  it says. **It is what the project uses.** The risk is maintenance, not
  correctness: nobody else is fixing it.

The fallback, if `fastmkv` turns out to be a dead end, is to shell out to
[`mkvpropedit`](https://mkvtoolnix.download/doc/mkvpropedit.html) as the Python
prototype did — a documented runtime requirement, detected at startup, with MKV
writes disabled with a clear reason rather than failing at write time. Because
everything sits behind `ContainerIo`, that swap is one module.

### What the backends can reach (checked 2026-12-10)

Established by reading the two backends, not from the formats on paper. These
are why the plot, the sort title and the provider identifier go into a
**sidecar** instead of into the containers — see "Sidecars and provider
identifiers" above. Any further field has to be designed around them:

- **`fastmkv` writes every tag at `TargetTypeValue = 50`** (movie/episode level)
  and its `Targets` is read-only — `edit::new_tag` hard-codes 50. So
  movie-level tags (`SUMMARY`, `DIRECTOR`, `IMDB`, `PART_NUMBER`, …) are free,
  but **season (level 60) and collection (level 70) cannot be written at all**
  without patching `fastmkv`. That is the real reason collection fields are
  still unimplemented, and season has no spec-correct home in MKV.
- **`fastmkv::set` keeps one value per tag name** — the first match takes it and
  the rest are removed. A multi-value field (cast, writers) therefore has to be
  one delimited string, not repeated `SimpleTag`s.
- **`lofty`'s generic `Tag` already maps, for MP4:** `tvsh` (ShowName), `desc`
  and `ldes` (Description), `©cmt`, `©dir` (Director), `©ART`, `©alb`, `sonm`
  (TrackTitleSortOrder), `trkn`, `disk`, `cprt`, `©lyr`.
- **It maps no `stik`, `tvsn`, `tves` or `tvnn`.** Reaching those means going
  through `lofty::mp4::Ilst` and `AtomIdent::Fourcc` instead of the generic
  `Tag` — a contained change to `media/mp4.rs`, and the only way to make an
  Apple-family player treat a file as a TV show rather than music video.

The author has also raised writing a Matroska library of their own. The same
trait boundary is what makes that a drop-in replacement rather than a rewrite.

That caveat is now settled, and it was the right one: Plex and Jellyfin largely
ignore embedded Matroska tags and match on filename plus an online agent.
Renaming does matter more than MKV tag writing — which is why the prototype did
both, and why this application now writes an identifier into the name and the
richer fields into a sidecar. Title, year and genre still go into both
containers, because a player reading the file directly does see them.
