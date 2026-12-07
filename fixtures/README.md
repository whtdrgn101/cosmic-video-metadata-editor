# Test fixtures

Tiny real containers used by the unit tests in `src/media/`. They are committed
so that tests need neither network access nor `ffmpeg` installed.

| File | What it is | Why it exists |
| --- | --- | --- |
| `sample.mkv` | Matroska, one black frame, no audio | The MKV read/write round trip, and the reseat path: it has almost no padding, so any title over about 30 characters forces a rebuild. |
| `sample.mp4` | MP4 with a video and an audio track | The ordinary MP4 round trip. |
| `silent.mp4` | MP4 with a video track and no audio | `lofty`'s MP4 property reader rejects a file with no audio track, so this file is what keeps property parsing switched off. |
| `bare.mp4` | MP4 muxed with no metadata boxes at all | Reading and writing a file that carries no tag atom. |

Tests never write to these files. `metadata::scratch::Scratch` copies one into a
temporary directory first, and removes it afterwards even if the test panics.

Regenerate with:

```sh
ffmpeg -f lavfi -i "color=c=black:size=32x32:duration=0.1:rate=1" \
  -f lavfi -i "sine=frequency=100:duration=0.1" \
  -c:v libx264 -preset ultrafast -crf 51 -c:a aac -b:a 8k -shortest sample.mp4
ffmpeg -f lavfi -i "color=c=black:size=32x32:duration=0.1:rate=1" \
  -c:v libx264 -preset ultrafast -crf 51 silent.mp4
ffmpeg -f lavfi -i "color=c=black:size=32x32:duration=0.1:rate=1" \
  -c:v libx264 -preset ultrafast -crf 51 sample.mkv
ffmpeg -f lavfi -i "color=c=black:size=32x32:duration=0.1:rate=1" \
  -c:v libx264 -preset ultrafast -crf 51 -map_metadata -1 bare.mp4
```
