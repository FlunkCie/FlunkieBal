#!/bin/sh
# Deploy everything, in the order the game needs (CLAUDE.md, Deployment): the APK must be downloadable
# before the server announces its build. What can be built at the same time is: the APK on this machine
# and the server and web images in Docker. Then it publishes the APK on the website (and commits it
# there), starts the new server and web game, and checks that each one is live with this build.
#
#   tools/deploy.sh            deploy (proto::APP_BUILD must be newer than what's live)
#   tools/deploy.sh --test     run the three test suites first
#   FORCE=1 tools/deploy.sh    deploy the same build again
#   FLUNKI_ABIS="arm64-v8a x86_64" tools/deploy.sh   more ABIs in the APK (default: phones only)
set -e
cd "$(dirname "$0")/.."
ROOT=$(pwd)
SITE=${FLUNKI_SITE:-$HOME/dev/FlunkCie-website}
T0=$(date +%s)
step() { echo "[$(( $(date +%s) - T0 ))s] $*"; }
fail() { echo "deploy: $*" >&2; exit 1; }

BUILD=$(sed -n 's/^pub const APP_BUILD: u32 = \([0-9]*\);/\1/p' core/src/proto.rs)
[ -n "$BUILD" ] || fail "no APP_BUILD in core/src/proto.rs"
LIVE=$(curl -fsS http://127.0.0.1:7878/version.json 2>/dev/null | sed -n 's/.*"build": *\([0-9]*\).*/\1/p')
if [ -n "$LIVE" ] && [ "$BUILD" -le "$LIVE" ] && [ "${FORCE:-0}" != 1 ]; then
  fail "build $LIVE is live and proto::APP_BUILD is $BUILD: bump it (FORCE=1 deploys the same build again)"
fi
grep -Eq "^ +$BUILD,\$" src/ui.rs || fail "no ui::PATCH_NOTES entry for build $BUILD"
[ -d "$SITE/public/downloads" ] || fail "no website at $SITE"

# rustup's cargo (it has the Android and wasm targets), a gradle, and Android Studio's Java if none is set
export PATH="$HOME/.cargo/bin:$PATH"
GRADLE=$(command -v gradle || ls -d "$HOME"/.gradle/wrapper/dists/gradle-*-bin/*/gradle-*/bin/gradle 2>/dev/null | sort -V | tail -1)
[ -x "$GRADLE" ] || fail "no gradle found"
[ -n "$JAVA_HOME" ] || [ ! -d /opt/android-studio/jbr ] || export JAVA_HOME=/opt/android-studio/jbr

LOGS=$(mktemp -d)
if [ "$1" = "--test" ]; then
  step "tests"
  t() { "$@" >"$LOGS/test.log" 2>&1 || { tail -40 "$LOGS/test.log"; fail "tests failed: $*"; }; }
  t cargo test --release --lib
  (cd core && t cargo test --release)
  (cd server && t cargo test --release)
fi

step "building build $BUILD: the APK and the Docker images at once (logs in $LOGS)"
(cd android && FLUNKI_ABIS=${FLUNKI_ABIS:-arm64-v8a} "$GRADLE" -q assembleRelease) >"$LOGS/apk.log" 2>&1 &
APK=$!
docker compose build >"$LOGS/images.log" 2>&1 &
IMAGES=$!
if ! wait $APK; then tail -40 "$LOGS/apk.log"; kill $IMAGES 2>/dev/null; fail "the APK didn't build"; fi
OUT=android/app/build/outputs/apk/release
grep -q "\"versionCode\": $BUILD," $OUT/output-metadata.json || fail "the APK isn't build $BUILD"
step "APK built"

# 1. the APK, on the website (baked into its image), and in its git
cp $OUT/app-release.apk "$SITE/public/downloads/flunkiebal.apk"
(cd "$SITE" && docker compose up -d --build >"$LOGS/site.log" 2>&1) || { tail -20 "$LOGS/site.log"; fail "the website didn't build"; }
SIZE=$(stat -c %s "$SITE/public/downloads/flunkiebal.apk")
for _ in 1 2 3 4 5 6 7 8 9 10; do
  GOT=$(curl -fsSI http://127.0.0.1:3000/downloads/flunkiebal.apk 2>/dev/null | tr -d '\r' | sed -n 's/^[Cc]ontent-[Ll]ength: //p')
  [ "$GOT" = "$SIZE" ] && break
  sleep 1
done
[ "$GOT" = "$SIZE" ] || fail "the website doesn't serve the new APK"
if ! git -C "$SITE" diff --quiet -- public/downloads/flunkiebal.apk; then
  git -C "$SITE" add public/downloads/flunkiebal.apk
  git -C "$SITE" commit -q -m "Update FlunkieBal APK to build $BUILD" -- public/downloads/flunkiebal.apk
fi
step "website serves the APK"

# 2. the server and the web game: their images are built by now (or nearly)
if ! wait $IMAGES; then tail -40 "$LOGS/images.log"; fail "the Docker images didn't build"; fi
UP=$(date -u +%Y-%m-%dT%H:%M:%SZ)
docker compose up -d >"$LOGS/up.log" 2>&1 || { cat "$LOGS/up.log"; fail "docker compose up failed"; }
LISTEN=""
for _ in $(seq 1 20); do
  WEB=$(curl -fsS http://127.0.0.1:7878/version.json 2>/dev/null | sed -n 's/.*"build": *\([0-9]*\).*/\1/p')
  LISTEN=$(docker compose logs --since "$UP" server 2>/dev/null | grep -c "listening" || true)
  [ "$WEB" = "$BUILD" ] && [ "${LISTEN:-0}" -gt 0 ] && break
  sleep 1
done
[ "$WEB" = "$BUILD" ] || fail "the web game isn't build $BUILD"
[ "${LISTEN:-0}" -gt 0 ] || { docker compose ps; fail "the server didn't start (docker compose logs server)"; }
# the page's own .wasm, as it asks for it: a real game is megabytes
WASM=$(curl -fsS http://127.0.0.1:7878/ | grep -o 'flunkiebal_bg.wasm?v=[a-f0-9]*' | head -1)
WSIZE=$(curl -fsSI "http://127.0.0.1:7878/$WASM" | tr -d '\r' | sed -n 's/^[Cc]ontent-[Ll]ength: //p')
[ "${WSIZE:-0}" -gt 1000000 ] || fail "the web game's .wasm is only ${WSIZE:-0} bytes"
step "server and web game up"

# 3. what players reach, through the tunnel
PUB=$(curl -fsS https://game.flunkcie.nl/version.json 2>/dev/null | sed -n 's/.*"build": *\([0-9]*\).*/\1/p')
APKPUB=$(curl -fsSI "https://flunkcie.nl/downloads/flunkiebal.apk?build=$BUILD" 2>/dev/null | tr -d '\r' | sed -n 's/^[Cc]ontent-[Ll]ength: //p')
[ "$PUB" = "$BUILD" ] || echo "warning: https://game.flunkcie.nl says build '$PUB'"
[ "$APKPUB" = "$SIZE" ] || echo "warning: https://flunkcie.nl serves an APK of '$APKPUB' bytes, not $SIZE"
step "build $BUILD is live"
rm -rf "$LOGS"
