# Video Metadata Editor

A native [COSMIC][cosmic] desktop utility for browsing and editing the metadata of
ripped video files before they are handed to a media server.

It is written in Rust against [libcosmic][libcosmic], so it is a single native
binary with no runtime, no interpreter, and no garbage collector.

## Status

Version 1.1. The whole workflow the application set out to cover is in place:

- Pick a folder with a native XDG portal dialog (`Ctrl+O`)
- Scan it for video files, recursively or one level deep
- Review the results in a sortable grid of name, folder, type, size and
  modification time
- Tick the files you want to work on, and sort the ticked ones to the top
- Filter the grid by file name or folder
- Rescan on demand (`F5`)
- Quit from the File menu or with `Ctrl+Q`
- Enter a title, a year and a genre in a collapsible editor panel
- Number a ticked selection as a series: set the season and the episode to start
  from, and each file gets the next episode number
- Rename files to match the title being written
- Give a title a TMDb, TVDb or IMDb identifier, and put it in the file name so
  Jellyfin stops guessing
- Write a `.nfo` sidecar carrying a plot, a sort title and that identifier
- Adjust the naming patterns in Settings, reached by the gear in the header bar
- Write those values to the ticked MP4 and MKV files, after a confirmation that
  shows what each file holds now and what it will be called
- Remember the last folder, the recursion preference and the naming patterns
  between runs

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

## Series sequencing

Turn on **Sequence as series**, set the season and the episode to start from,
and the ticked files are numbered one after another in the order they are
listed. Ten files starting at episode 1 become E01 to E10; starting at 7 gives
E07 to E16, which is what you want after ripping the back half of a season. The
panel spells the range out before you commit to it.

Season and episode numbers are zero-padded to two digits so that a directory
listing sorts `01, 02, … 10` instead of `1, 10, 2`. Season 0 is accepted, since
media servers use it for specials. Files this application cannot edit take no
episode number, so an `.avi` sitting in the middle of a season does not leave a
gap in the numbering.

## Renaming

**Rename files to match** is a separate switch, off by default, so you can retag
without moving anything. When it is on, each file is renamed from the same
values being written to it.

A rename never overwrites. Every collision is caught *before* anything is
written and shown in the confirmation:

- two ticked files that want the same name — which is what renaming a whole
  selection without sequencing would do
- a name already taken by a file you did not tick
- a title that cannot become a file name at all

The extension is part of the name and is always kept, so an `.mkv` and an `.mp4`
rip of the same film live happily side by side.

The grid updates itself once a write finishes — renamed files show their new
names straight away and keep their ticks, and modification times are refreshed
even when nothing was renamed. You should never need to rescan by hand to see
what just happened.

Punctuation that is legal in a tag but not in a file name is cleaned up for the
file only: `Face/Off: The Movie` is written to the metadata exactly as typed and
lands on disk as `Face Off The Movie.mkv`. Characters forbidden on Windows are
removed as well as those forbidden on Linux, because these files usually end up
being read over a network share.

## Naming patterns

Four patterns live in **Settings**, and each can be edited:

| Pattern | Default |
| --- | --- |
| Film title | `%Title%` |
| Episode title | `%Title% - S%Season% - E%Episode%` |
| Film file name | `%Title% (%Year%).%FileExtension%` |
| Episode file name | `%Title% - S%Season% - E%Episode%.%FileExtension%` |

The tokens are `%Title%`, `%Year%`, `%Season%`, `%Episode%`,
`%FileExtension%` and `%ProviderId%`, and their case does not matter. Rearranging them is enough to
match another convention — `S%Season%E%Episode% - %Title%.%FileExtension%`
produces `S01E02 - Firefly.mkv`.

Jellyfin matches a film on the year in its file name, which is why the film
default carries one: `Serenity` lands as `Serenity (2005).mkv`. A pattern that
asks for the year will not let you write until the year field is filled in,
rather than producing `Serenity ().mkv`. Set **Film file name** to
`%Title%.%FileExtension%` if you would rather name films by title alone.

Changing a default only affects a fresh install, or one where you have pressed
**Restore defaults**: a pattern you have already got stored stays as it is.

A token that is not recognized is left in the name as written, so a typo shows
up in the confirmation rather than quietly disappearing. A pattern left empty
falls back to its default. **Restore defaults** puts all four back.

## Helping Jellyfin find the right title

Jellyfin identifies a film by searching for whatever title it parses out of the
name, which is where a wrong match comes from. Two things remove the search, and
this is what they are for.

**An identifier in the file name.** Pick the provider, paste the number, and use
`%ProviderId%` in the file name pattern:

| Pattern | Result |
| --- | --- |
| `%Title% (%Year%) [%ProviderId%].%FileExtension%` | `Serenity (2005) [tmdbid-16320].mkv` |

The token expands to the whole tag, so one pattern works for all three
providers. The brackets are yours: Jellyfin takes `[]`, `()` and `{}`. TMDb is
worth preferring — Jellyfin does not query IMDb directly, it asks TMDb to
translate an IMDb identifier first.

An identifier names one title, so **it is only used when you have ticked a
single file.** Everything else in the editor is one value applied to the whole
selection; an identifier cannot be, because giving ten episodes one identifier
would point all ten at the same entry.

**A `.nfo` sidecar.** Switch on **Write .nfo sidecar** and each file gets a
`Name.nfo` beside it holding the title, year, genre, plot, sort title and
identifier. This is the only way to get a plot or a sort title into Jellyfin
from here: it reads those out of a sidecar and, in practice, out of nothing
else. Jellyfin's own documentation says local `.nfo` metadata cannot be
disabled and takes priority over TMDb.

Three things the sidecar will not do:

- **It will not replace one it did not write.** A sidecar from another tool may
  hold a full cast and a curated plot; it is reported and the file is skipped.
  Delete it and write again. Its own sidecar from a previous run is replaced
  without complaint.
- **It will not let two files share one.** A sidecar drops the extension, so an
  MKV and an MP4 rip of the same film both want `Film.nfo`. Both are reported
  rather than one quietly overwriting the other — rename them apart, or do them
  one at a time.
- **It is not read back.** The preview is built from the files' own tags, not
  from any sidecar already there.

## Supported file types

Scans pick up `.mp4`, `.mkv`, `.m4v`, `.avi`, `.mov`, `.webm` and `.ts` by
default. The list lives in the application's `cosmic-config` store under
`media_extensions` and can be changed there; there is no settings UI yet.

Hidden files and directories, plus `.git`, `.Trash-1000`, `@eaDir` and `lost+found` are
skipped. Symbolic links are not followed, so a loop in the directory tree
cannot hang a scan.

## Roadmap

- Collection fields, for box sets and film series
- Show each file's existing metadata in the grid, not only in the confirmation
- A settings page section for the scanned extensions
- Resolve a rename chain (shifting `E01` onto an `E02` that is itself moving)
  instead of refusing it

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
