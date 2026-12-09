#!/usr/bin/env bash
# Downloads Stockfish's NNUE network (about 100 MB, GPLv3) once into a cache
# outside the repository, then copies it to stockfish/nets/, where the build
# (stockfish/build.rs) and the Apple/Android packaging pick it up.
#
#   tools/fetch-stockfish-net.sh            # prints the path of the network
#
# Cache folder: $MYCHESS_NET_CACHE, default ~/.cache/mychess.
set -euo pipefail

cd "$(dirname "$0")/.."
NET=$(grep -oE 'nn-[0-9a-f]{12}\.nnue' stockfish/vendor/evaluate.h | head -1)
CACHE="${MYCHESS_NET_CACHE:-$HOME/.cache/mychess}"
mkdir -p "$CACHE" stockfish/nets

sha() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -c1-12
  else shasum -a 256 "$1" | cut -c1-12; fi
}
valid() { [ -f "$1" ] && [ "nn-$(sha "$1").nnue" = "$NET" ]; }

if ! valid "$CACHE/$NET"; then
  for base in \
    "https://tests.stockfishchess.org/api/nn/" \
    "https://media.githubusercontent.com/media/official-stockfish/networks/master/" \
    "https://github.com/official-stockfish/networks/raw/master/"; do
    echo "Downloading $base$NET" >&2
    if curl -fsSL --retry 2 --max-time 900 -o "$CACHE/$NET.part" "$base$NET" && valid "$CACHE/$NET.part"; then
      mv "$CACHE/$NET.part" "$CACHE/$NET"
      break
    fi
    rm -f "$CACHE/$NET.part"
  done
fi
valid "$CACHE/$NET" || { echo "Could not download $NET" >&2; exit 1; }
valid "stockfish/nets/$NET" || cp "$CACHE/$NET" "stockfish/nets/$NET"
echo "$PWD/stockfish/nets/$NET"
