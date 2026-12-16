#!/bin/sh
# Renders the sound bank (src/audio/sfx.rs, amb.rs) into what the game ships: assets/sounds.mp3,
# every take in one stereo stream, and assets/sounds.txt, where each one is in it. Run it after
# changing a sound; `cargo test --release --lib` fails while the shipped bank is out of date.
# Needs ffmpeg with libmp3lame.
set -e
cd "$(dirname "$0")/.."
DIR=$(mktemp -d)
FLUNKI_BANK="$DIR" cargo test --release --lib bank_stream -- --ignored --quiet
ffmpeg -hide_banner -loglevel error -y -i "$DIR/sounds.wav" -c:a libmp3lame -q:a 5 -ac 2 assets/sounds.mp3
cp "$DIR/sounds.txt" assets/sounds.txt
rm -r "$DIR"
ls -la assets/sounds.mp3 assets/sounds.txt
