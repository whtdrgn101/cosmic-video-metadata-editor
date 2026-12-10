app-title = Video Metadata Editor
app-comment = Allows the editing of movie and tv-series metadata for video files
app-keywords = video;metadata;media;movies;tv;mkv;mp4;
git-description = Git commit {$hash} on {$date}

## Header bar

about = About
file = File
repository = Repository

## Library

open-folder = Open Folder…
rescan = Rescan
recursive-scan = Include subfolders
search-placeholder = Filter by name or folder
clear-checked = Uncheck all
editor-show = Show metadata editor
editor-hide = Hide metadata editor

## Columns

column-name = Name
column-location = Folder
column-kind = Type
column-size = Size
column-modified = Modified

## Status

empty-title = No folder selected
empty-description = Choose the folder holding your ripped movies or TV series to list the video files inside it.
no-matches-title = No matching files
no-matches-description = No video file in this folder matches the current filter.
no-media-title = No video files found
no-media-description = { $path } contains no files with a recognized video extension.
scanning = Scanning { $path }…
scan-summary =
    { $total ->
        [one] 1 video file
       *[other] { $total } video files
    }
scan-summary-filtered = { $shown } of { $total } video files
checked-count =
    { $count ->
        [one] 1 file checked
       *[other] { $count } files checked
    }
scan-errors =
    { $count ->
        [one] 1 entry could not be read
       *[other] { $count } entries could not be read
    }

## Metadata editor

editor-title = Metadata
field-title = Title
field-title-placeholder = Title as it should appear
field-year = Year
field-year-placeholder = e.g. 1999
field-year-invalid = Enter a year between { $min } and { $max }
field-genre = Genre
field-genre-placeholder = Choose a genre
update = Update
clear-fields = Clear fields
nothing-checked = Tick the files in the list that you want to edit.

## Series sequencing and renaming

sequence-as-series = Sequence as series
field-season = Season
field-season-placeholder = e.g. 1
field-episode = Episode
field-episode-placeholder = Start at
sequence-range = Episodes { $first } to { $last }, one per file, in the order listed.
sequence-span = { $first } to { $last }
rename-files = Rename files to match
rename-note = Each file is renamed to match the title being written.
write-nfo = Write .nfo sidecar
nfo-note = Jellyfin reads a sidecar in preference to a provider, and reads these fields out of nothing else.
field-sort-title = Sort title
field-sort-title-placeholder = Leave blank to sort by title
field-plot = Plot
field-plot-placeholder = Short summary
field-provider = Provider
field-provider-id = Identifier
field-provider-id-placeholder = e.g. 16320
field-provider-id-invalid = Not an identifier { $provider } would recognize.
provider-note = Add { "%" }ProviderId{ "%" } to the file name pattern in Settings for Jellyfin to read this.
needs-title = Enter a title: the name is built from it.
title-unusable = This title cannot be turned into a file name.
needs-year = Enter a year: the naming pattern in use includes one.
needs-provider-id = Enter an identifier: the naming pattern in use includes one.
provider-id-one-file = An identifier names one title. Tick a single file to use it.
needs-numbers = Enter a season and the episode to start from.
sequence-too-long = Too many files to number: the sequence would pass episode { $max }.

## Writing metadata

confirm-title = Write metadata to these files?
confirm-writing =
    { $count ->
        [one] 1 file will be changed.
       *[other] { $count } files will be changed.
    }
confirm-values = Values to write
confirm-unchanged = Fields left blank keep whatever the file already holds.
confirm-current = now: { $summary }
confirm-current-empty = now: no metadata
confirm-skipped =
    { $count ->
        [one] 1 ticked file will be skipped
       *[other] { $count } ticked files will be skipped
    }
confirm-new-title = title: { $title }
confirm-new-name = rename to: { $name }
confirm-new-nfo = sidecar: { $name }
confirm-renaming = Files will be renamed as well as retagged.
confirm-write = Write
confirm-cancel = Cancel
preparing = Reading current metadata…
writing = Writing metadata…
report-title = Metadata written
report-title-failed = Metadata partly written
report-written =
    { $count ->
        [one] 1 file updated
       *[other] { $count } files updated
    }
report-failed =
    { $count ->
        [one] 1 file could not be written
       *[other] { $count } files could not be written
    }
report-nothing = No file needed changing.
report-close = Close
error-unsupported = { $name }: not a container this application can edit ({ $detail })
error-io = { $name }: { $detail }
error-refused = { $name }: refused — { $detail }
error-name-unusable = { $name }: { $wanted } cannot be used as a file name
error-name-duplicate = { $name }: another checked file also wants the name { $wanted }
error-name-taken = { $name }: a file named { $wanted } is already there
error-nfo-duplicate = { $name }: another checked file also wants the sidecar { $wanted }
error-nfo-exists = { $name }: { $wanted } is already there and will not be replaced
error-nfo-unusable = { $name }: no sidecar name can be made for this file
checked-unsupported =
    { $count ->
        [one] 1 checked file is not an MP4 or Matroska file and will be skipped
       *[other] { $count } checked files are not MP4 or Matroska files and will be skipped
    }

## Application

quit = Quit

## Settings

settings = Settings
settings-patterns = Naming patterns
settings-tokens = Available tokens: { $tokens }
settings-reset = Restore defaults
pattern-movie-title = Film title
pattern-episode-title = Episode title
pattern-movie-file = Film file name
pattern-episode-file = Episode file name
