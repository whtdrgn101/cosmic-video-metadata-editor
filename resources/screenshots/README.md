<!-- SPDX-License-Identifier: MPL-2.0 -->

# Screenshots

Flathub rejects a graphical application that ships none, so these are a release
requirement rather than decoration. They are referenced from
`resources/app.metainfo.xml`.

## Where they go

The PNGs live here and `resources/app.metainfo.xml` already points at them:

```
https://raw.githubusercontent.com/whtdrgn101/cosmic-video-metadata-editor/1.2.0/resources/screenshots/<name>.png
```

**Pinned to the `1.2.0` tag, not to `main`.** A branch URL moves under the
catalogue's feet, and Flathub's linter refuses it. The consequence is that
`appstreamcli` and `just flatpak-lint` fail with `screenshot-image-not-found`
until the images are committed, tagged and *pushed* -- the validator really
fetches each URL. There is no way to have both a pinned URL and unpushed
images, so that failure is the expected state in between.

Retaking the screenshots means a new tag and the same bump in the metainfo.

What is here:

| File | Shows | |
| --- | --- | --- |
| `editor.png` | a season ticked, with sequencing, renaming and a sidecar on | `type="default"` |
| `library.png` | a folder of video files in the grid, nothing ticked yet | |
| `confirm.png` | the confirmation listing what each file will become | |
| `settings.png` | the settings drawer and its four naming patterns | |

`editor.png` is the default because the guideline asks for the one that best
shows what the application is *for*, and it is the only one showing an edit in
progress. `library.png` is the obvious alternative if a cleaner thumbnail
matters more -- swap which one carries `type="default"`, never have two.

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
- Use the default COSMIC theme, not a personal one. The current set was
  taken in a custom olive-and-gold theme; that is a quality guideline
  rather than a validation rule, so it will pass the linter, but a default
  theme reads better in the catalogue and is worth a retake before any
  Flathub submission.
- Three to six is the useful range; past ten is too many.
- Exactly one `<screenshot>` carries `type="default"`, and it should be the one
  that best shows what the application is for. The linter errors on
  `screenshot-default-missing`.
- A caption is one sentence, with no full stop, and must not begin with a
  number.
