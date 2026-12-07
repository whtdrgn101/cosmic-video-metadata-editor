# Video Metadata Editor

A native [COSMIC][cosmic] desktop utility for browsing and editing the metadata of
ripped video files before they are handed to a media server.

It is written in Rust against [libcosmic][libcosmic], so it is a single native
binary with no runtime, no interpreter, and no garbage collector.

## Status

Early. The application currently covers the library side of the workflow:

- Pick a folder with a native XDG portal dialog (`Ctrl+O`)
- Scan it for video files, recursively or one level deep
- Review the results in a sortable grid of name, folder, type, size and
  modification time
- Tick the files you want to work on, and sort the ticked ones to the top
- Filter the grid by file name or folder
- Rescan on demand (`F5`)
- Quit from the File menu or with `Ctrl+Q`
- Enter a title, a year and a genre in a collapsible editor panel
- Write those values to the ticked MP4 and MKV files, after a confirmation that
  shows what each file holds now
- Remember the last folder and the recursion preference between runs

## Writing metadata

**Update** never writes straight away. It first reads what each ticked file
currently holds and shows you that, file by file, alongside the values it is
about to write; nothing is touched until you confirm.

Only the fields you fill in are written — leave the title blank and each file
keeps its own title, which is what makes setting a genre and year across a whole
season useful. Files that cannot be edited are listed as skipped rather than
silently dropped, and one file failing never stops the others.

Every write is staged: the file is copied beside itself, the copy is edited, and
only then is it renamed into place. An interrupted write cannot leave a
half-rewritten video behind, at the cost of needing room for one more copy of
the largest file being edited.

| Container | Written by | What is written |
| --- | --- | --- |
| `.mp4`, `.m4v` | [`lofty`][lofty] | iTunes-style `ilst` atoms |
| `.mkv`, `.webm` | [`fastmkv`][fastmkv] | `Info\Title`, and the `GENRE` and `DATE_RELEASED` tags |

Matroska tags are patched where they sit rather than remuxed, so tagging a film
does not rewrite gigabytes of video. If the new values will not fit in the space
the file has at the front, the container is rebuilt with room made.

Other scanned types (`.avi`, `.mov`, `.ts`) are listed and can be ticked, but
cannot be written; the editor panel says so before you press **Update**.

## Supported file types

Scans pick up `.mp4`, `.mkv`, `.m4v`, `.avi`, `.mov`, `.webm` and `.ts` by
default. The list lives in the application's `cosmic-config` store under
`media_extensions` and can be changed there; there is no settings UI yet.

Hidden files and directories, plus `.git`, `.Trash-1000`, `@eaDir` and `lost+found` are
skipped. Symbolic links are not followed, so a loop in the directory tree
cannot hang a scan.

## Roadmap

- Add season, episode and collection fields, with episode sequencing
- Rename files to a consistent pattern derived from the metadata
- Show each file's existing metadata in the grid, not only in the confirmation
- A settings page for the scanned extensions and naming patterns

### A note on the Matroska backend

[`fastmkv`][fastmkv] does exactly what is wanted and is tested here against real
files, but it is unpublished on crates.io, has no other users, and states that
its API will change. It is therefore pinned to an exact revision in
[Cargo.toml](./Cargo.toml).

Both backends sit behind one `ContainerIo` trait, so replacing the Matroska one
— with [`mkvpropedit`][mkvpropedit] from MKVToolNix, or with a purpose-written
library — means adding a module, not reworking the application. See
[CLAUDE.md](./CLAUDE.md) for the full crate comparison and what the trait
boundary guarantees.

## Building and running

A [justfile](./justfile) is included for the [casey/just][just] command runner.

- `just` builds the application with the default `just build-release` recipe
- `just run` builds and runs the application
- `just install` installs the project into the system
- `just vendor` creates a vendored tarball
- `just build-vendored` compiles with vendored dependencies from that tarball
- `just lint` runs every gate below, in the order CI runs them
- `just fmt` formats the tree; `just fmt-check` fails if anything is unformatted
- `just check` runs clippy over the crate and its tests, failing on any warning
- `just check-json` can be used by IDEs that support LSP
- `just test` runs the unit tests
- `just coverage` reports test coverage and fails below 90%
- `just coverage-html` writes a browsable coverage report
- `just deny` audits dependencies for advisories, licenses and sources

The tests write to real containers, using the small fixtures in
[fixtures/](./fixtures) copied into a temporary directory. They need neither
network access nor `ffmpeg`.

The Rust toolchain is pinned by [rust-toolchain.toml](./rust-toolchain.toml);
rustup installs the right version and components on the first `cargo` command,
so no setup step is needed. The pin exists because the project denies the whole
`clippy::pedantic` group, which would otherwise let a new Rust release break CI
without a code change.

The project tracks the `main` branch of libcosmic.

Lint levels are set in [Cargo.toml](./Cargo.toml)'s `[lints]` tables rather
than on the clippy command line, so `cargo check`, a plain build and
rust-analyzer in an editor all report exactly what CI will fail on. `unsafe`
code is forbidden outright, and `unwrap`/`expect`/`panic!` are denied outside
tests.

The full gate additionally needs:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
cargo install cargo-deny --locked
```

[CI](./.github/workflows/ci.yml) runs the same `just` recipes on every push and
pull request, using the pinned toolchain.

Because `cargo check` ignores clippy lints, an editor left on rust-analyzer's
defaults will not show what CI fails on. [.zed/settings.json](./.zed/settings.json)
points rust-analyzer at clippy; set the equivalent in another editor.

## Translators

[Fluent][fluent] is used for localization of the software. Fluent's translation files are found in the [i18n directory](./i18n). New translations may copy the [English (en) localization](./i18n/en) of the project, rename `en` to the desired [ISO 639-1 language code][iso-codes], and then translations can be provided for each [message identifier][fluent-guide]. If no translation is necessary, the message may be omitted.

## Packaging

If packaging for a Linux distribution, vendor dependencies locally with the `vendor` rule, and build with the vendored sources using the `build-vendored` rule. When installing files, use the `rootdir` and `prefix` variables to change installation paths.

```sh
just vendor
just build-vendored
just rootdir=debian/video-metadata-editor prefix=/usr install
```

It is recommended to build a source tarball with the vendored dependencies, which can typically be done by running `just vendor` on the host system before it enters the build environment.

## Developers

Developers should install [rustup][rustup] and configure their editor to use [rust-analyzer][rust-analyzer]. To improve compilation times, disable LTO in the release profile, install the [mold][mold] linker, and configure [sccache][sccache] for use with Rust. The [mold][mold] linker will only improve link times if LTO is disabled.

See [CLAUDE.md](./CLAUDE.md) for the project's layout and conventions.

## License

Mozilla Public License 2.0. See the `license` field in [Cargo.toml](./Cargo.toml).

[cosmic]: https://system76.com/cosmic
[lofty]: https://crates.io/crates/lofty
[fastmkv]: https://github.com/monomadic/fastmkv
[mkvpropedit]: https://mkvtoolnix.download/doc/mkvpropedit.html
[libcosmic]: https://github.com/pop-os/libcosmic
[fluent]: https://projectfluent.org/
[fluent-guide]: https://projectfluent.org/fluent/guide/hello.html
[iso-codes]: https://en.wikipedia.org/wiki/List_of_ISO_639-1_codes
[just]: https://github.com/casey/just
[rustup]: https://rustup.rs/
[rust-analyzer]: https://rust-analyzer.github.io/
[mold]: https://github.com/rui314/mold
[sccache]: https://github.com/mozilla/sccache
