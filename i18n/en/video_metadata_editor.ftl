app-title = Video Metadata Editor
app-comment = Allows the editing of individual video file metadata and can be used to apply bulk changes to TV series videos.
app-keywords = video;metadata;media;movies;tv;mkv;mp4;
git-description = Git commit {$hash} on {$date}

## Menus

about = About
file = File
repository = Repository
view = View

## Library

open-folder = Open Folder…
rescan = Rescan
recursive-scan = Include subfolders
search-placeholder = Filter by name or folder
clear-selection = Clear selection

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
selection-count =
    { $count ->
        [one] 1 selected
       *[other] { $count } selected
    }
scan-errors =
    { $count ->
        [one] 1 entry could not be read
       *[other] { $count } entries could not be read
    }
