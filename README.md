# Video Metadata Editor

A native [COSMIC][cosmic] desktop utility for browsing and editing the metadata of
ripped video files before they are handed to a media server.

It is written in Rust against [libcosmic][libcosmic], so it is a single native
binary with no runtime, no interpreter, and no garbage collector.

## Status

Early. The application currently covers the library side of the workflow:

- Pick a folder with a native XDG portal dialog (`Ctrl+O`)
- Scan it for video files, recursively or one level deep
- Review the results in a sortable, multi-select grid of name, folder, type,
  size and modification time
- Filter the grid by file name or folder
- Rescan on demand (`F5`)
- Remember the last folder and the recursion preference between runs

Metadata reading and editing — the point of the application — is not
implemented yet. See [Roadmap](#roadmap).

## Supported file types

Scans pick up `.mp4`, `.mkv`, `.m4v`, `.avi`, `.mov`, `.webm` and `.ts` by
default. The list lives in the application's `cosmic-config` store under
`media_extensions` and can be changed there; there is no settings UI yet.

Hidden files and directories, plus `.git`, `.Trash-1000`, `@eaDir` and `lost+found` are
skipped. Symbolic links are not followed, so a loop in the directory tree
cannot hang a scan.

## Roadmap

- Read existing metadata from MP4 and MKV containers
- Edit title, season, episode, genre, year and collection for one file
- Apply a bulk change across a selected TV series, with episode sequencing
- Rename files to a consistent pattern derived from the metadata
- A settings page for the scanned extensions and naming patterns

## Building and running

A [justfile](./justfile) is included for the [casey/just][just] command runner.

- `just` builds the application with the default `just build-release` recipe
- `just run` builds and runs the application
- `just install` installs the project into the system
- `just vendor` creates a vendored tarball
- `just build-vendored` compiles with vendored dependencies from that tarball
- `just check` runs clippy over the crate and its tests
- `just check-json` can be used by IDEs that support LSP
- `just test` runs the unit tests
- `just coverage` reports test coverage and fails below 90%
- `just coverage-html` writes a browsable coverage report

The project tracks the `main` branch of libcosmic, which needs a recent stable
Rust toolchain.

Coverage reporting additionally needs:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
```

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
[libcosmic]: https://github.com/pop-os/libcosmic
[fluent]: https://projectfluent.org/
[fluent-guide]: https://projectfluent.org/fluent/guide/hello.html
[iso-codes]: https://en.wikipedia.org/wiki/List_of_ISO_639-1_codes
[just]: https://github.com/casey/just
[rustup]: https://rustup.rs/
[rust-analyzer]: https://rust-analyzer.github.io/
[mold]: https://github.com/rui314/mold
[sccache]: https://github.com/mozilla/sccache
