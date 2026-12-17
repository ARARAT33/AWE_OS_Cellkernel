#!/usr/bin/env bash
# Build hello-elf, the first ELF64 user program, from source with GNU
# as/ld (same commands kernel/build.rs runs during the kernel build).
# Usage: scripts/build-hello-elf.sh [output.elf]   (default dist/hello-elf.elf)
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/kernel/user/hello-elf"
OUT="${1:-$ROOT/dist/hello-elf.elf}"
mkdir -p "$(dirname "$OUT")"

AS="${AS:-as}"
LD="${LD:-ld}"
OBJ="$(dirname "$OUT")/hello-elf.o"

"$AS" --64 "$SRC/hello.S" -o "$OBJ"
"$LD" -m elf_x86_64 -T "$SRC/hello.ld" -o "$OUT" "$OBJ"
echo "built $OUT"
if command -v readelf >/dev/null 2>&1; then
    readelf -lW "$OUT"
fi
