#!/bin/sh
# Downloads the model files (about 72 MB) from a fixed version of tinyasr and checks each one.
# Usage: scripts/models.sh [folder]
set -eu
dir="${1:-models}"
base="https://raw.githubusercontent.com/dkaraush/tinyasr/27a9038d667b49350b529dfcadb45c210f98be75/models"
mkdir -p "$dir"
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
get() {
  [ -s "$dir/$1" ] && return 0
  echo "downloading $1"
  curl -fsSL --retry 3 -o "$dir/$1.gz" "$base/$1.gz"
  [ "$(sum "$dir/$1.gz")" = "$2" ] || { echo "$1.gz: wrong checksum, not used" >&2; exit 1; }
  gunzip -f "$dir/$1.gz"
}
get uz.tzf 525696fb30a35ca5adb5615faec55553f451b9c2aa5401b33fa15bec2ae833b6
get en-ru-uk.tzf 5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53
get tinylid.bin 3c5a84e8ef21c8245f07a9fe1f3ea2c0bf1366b2a2db7ecc26668d491ecf8e79
get silero_vad.onnx 4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13
echo "models are ready in $dir"
