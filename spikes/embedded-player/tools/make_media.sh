#!/usr/bin/env bash
# Regenerates the synthetic (non-private) spike media locally. Not committed media.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p media /tmp/opencode/spike-media-tmp
cat > /tmp/opencode/spike-media-tmp/subs.srt <<'EOF'
1
00:00:02,000 --> 00:00:06,000
Spike subtitle cue one (synthetic)

2
00:00:12,000 --> 00:00:16,000
Spike subtitle cue two (synthetic)

3
00:00:25,000 --> 00:00:29,000
Spike subtitle cue three (synthetic)
EOF
ffmpeg -y -v error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30:duration=40" \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=40" \
  -f lavfi -i "sine=frequency=880:sample_rate=48000:duration=40" \
  -i /tmp/opencode/spike-media-tmp/subs.srt \
  -map 0:v -map 1:a -map 2:a -map 3:s \
  -c:v libx264 -pix_fmt yuv420p -preset veryfast -crf 20 \
  -c:a aac -b:a 96k -c:s srt \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=spa -metadata:s:s:0 language=eng \
  media/synthetic-720p.mkv
ffmpeg -y -v error \
  -f lavfi -i "testsrc2=size=640x360:rate=30:duration=20" \
  -f lavfi -i "sine=frequency=330:sample_rate=48000:duration=20" \
  -map 0:v -map 1:a -c:v libx264 -pix_fmt yuv420p -preset veryfast -crf 20 -vf hue=h=120 \
  -c:a aac -b:a 64k media/synthetic-second-360p.mkv
printf 'not media\n' > media/corrupt.mkv
for f in media/synthetic-720p.mkv media/synthetic-second-360p.mkv; do
  echo "== $f"
  ffprobe -v error -show_entries stream=index,codec_type,codec_name,width,height,r_frame_rate:stream_tags=language -show_entries format=duration -of default=noprint_wrappers=1 "$f"
done
