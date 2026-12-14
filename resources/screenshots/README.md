<!-- SPDX-License-Identifier: MPL-2.0 -->

# Screenshots

Flathub rejects a graphical application that ships none, so these are a release
requirement rather than decoration. They are referenced from
`resources/app.metainfo.xml`, which holds a commented block to fill in.

## Where they go

Commit the PNGs here, then point each `<image>` at
`https://raw.githubusercontent.com/whtdrgn101/cosmic-video-metadata-editor/<TAG>/resources/screenshots/<name>.png`.

**Pin the URL to a tag or a commit, never to `main`.** A branch URL moves under
the catalogue's feet, and Flathub's linter refuses it. That means the order is:
commit the images, tag the release, then write the tag into the metainfo.

The names the metainfo template already expects:

| File | Shows |
| --- | --- |
| `library.png` | a folder of rips, ticked and ready to edit |
| `editor.png` | editing title, year and genre across a season |
| `confirm.png` | the confirmation listing what each file will become |

## What they have to look like

- **PNG.** Flathub's guideline asks for a window of 1000x700 or smaller
  (2000x1400 for HiDPI), which **this application cannot meet**: `main.rs` sets
  a 1024x768 minimum, so the smallest window it will open is already over.
  Capture the window at that minimum and leave it there. The size is a quality
  guideline that affects being featured, not a validation rule, and 1024x768 is
  as close as the application can get. Do not resize or crop to force the
  number -- a cropped window looks worse than a slightly large one.
- **Do not maximise the window** before capturing, and keep the normal COSMIC
  decoration, shadow and rounded corners.
- Do not crop them, paint text on them, or assemble promotional collages.
- Use the default COSMIC theme, not a personal one.
- Three to six is the useful range; past ten is too many.
- Exactly one `<screenshot>` carries `type="default"`, and it should be the one
  that best shows what the application is for. The linter errors on
  `screenshot-default-missing`.
- A caption is one sentence, with no full stop, and must not begin with a
  number.
