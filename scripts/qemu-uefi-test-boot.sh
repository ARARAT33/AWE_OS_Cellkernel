#!/usr/bin/env bash
# QEMU/OVMF UEFI *test-trust* boot evidence for Cellkernel.
#
# This is NOT production trust and must never be presented as such. The
# flow is the documented CI-only validation step:
#   1. build the kernel ELF;
#   2. generate an ephemeral Ed25519 key pair in memory, sign the kernel
#      into KERNEL.EWI, discard the private seed (sign_kernel_ewi.py);
#   3. build aweloader with the `test-trust-root` feature, compiling in
#      only the ephemeral public key (separate target dir, so the
#      production loader artifact is never overwritten);
#   4. build an ESP image with EFI/BOOT/BOOTX64.EFI (test loader) and
#      EFI/AWEOS/KERNEL.EWI;
#   5. boot it under QEMU/OVMF and require, on debugcon + serial:
#      TEST_TRUST_ROOT marker, KERNEL:VERIFIED, PLAN:PASS, EBS:DONE,
#      COPY:PASS, TRANSFER:COMPAT, and the kernel reaching
#      "AWEOS: kernel is alive" via the UEFI entry;
#   6. tamper one payload byte, rebuild the ESP, boot again, and require
#      VERIFY:REJECTED with no EBS:DONE and no kernel-alive line.
#
# Production loaders are built without `test-trust-root`, keep the empty
# fail-closed trust root, and are covered by scripts/qemu-boot-smoke.sh.
#
# QEMU discovery mirrors qemu-boot-smoke.sh ($QEMU_BIN, else the
# user-local install in ${QEMU_LOCAL:-$HOME/workspace/qemu-local}, else
# PATH). OVMF_CODE_4M.fd/OVMF_VARS_4M.fd must be found under $QEMU_LOCAL
# or /usr/share/OVMF; otherwise the script fails (it does not SKIP: its
# whole purpose is the UEFI evidence).
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
QEMU_LOCAL="${QEMU_LOCAL:-$HOME/workspace/qemu-local}"
OUT="${1:-$ROOT/dist/uefi-test}"
mkdir -p "$OUT/tmp"
# Keep build temp files under OUT: /tmp may be a small tmpfs shared with
# other work, and a full /tmp kills cargo mid-build.
export TMPDIR="${TMPDIR:-$OUT/tmp}"
export PATH="$HOME/.cargo/bin:$PATH"

fail() { echo "FAIL uefi-test-boot: $1" >&2; exit 1; }

echo "== build kernel =="
cargo +nightly build --release -p aweos-kernel-bin \
    --target x86_64-unknown-none --manifest-path "$ROOT/Cargo.toml" \
    || fail "kernel build"
KERNEL="$ROOT/target/x86_64-unknown-none/release/aweos"
[ -s "$KERNEL" ] || fail "kernel artifact missing: $KERNEL"

echo "== sign KERNEL.EWI with ephemeral TEST key (private seed discarded) =="
python3 "$ROOT/scripts/sign_kernel_ewi.py" \
    --kernel "$KERNEL" \
    --out "$OUT/KERNEL.EWI" \
    --public-key-out "$OUT/test-public-key.hex" \
    || fail "signing"
PUBKEY_HEX="$(tr -d '[:space:]' < "$OUT/test-public-key.hex")"
[ "${#PUBKEY_HEX}" = 64 ] || fail "test public key is not 64 hex chars"

echo "== build TEST-trust aweloader (separate target dir) =="
AWE_TEST_TRUST_PUBLIC_KEY_HEX="$PUBKEY_HEX" \
CARGO_TARGET_DIR="$OUT/target" \
    cargo +nightly build --release -p aweloader --bin aweloader \
        --features qemu-debugcon,test-trust-root \
        --target x86_64-unknown-uefi --manifest-path "$ROOT/Cargo.toml" \
    || fail "test loader build"
LOADER="$OUT/target/x86_64-unknown-uefi/release/aweloader.efi"
[ -s "$LOADER" ] || fail "test loader artifact missing: $LOADER"

build_esp() { # ewi_path image_path
    python3 - "$ROOT" "$KERNEL" "$LOADER" "$1" "$2" <<'PYEOF'
import importlib.util
import sys
from pathlib import Path

root, kernel, loader, ewi, out = sys.argv[1:6]
spec = importlib.util.spec_from_file_location(
    "make_images", Path(root) / "scripts" / "make_images.py"
)
builder = importlib.util.module_from_spec(spec)
spec.loader.exec_module(builder)
builder.build_gpt_fat_img(
    Path(kernel).read_bytes(),
    Path(loader).read_bytes(),
    b"set timeout=0\n",
    out,
    kernel_ewi_bytes=Path(ewi).read_bytes(),
)
PYEOF
}

echo "== build ESP images (valid + tampered) =="
build_esp "$OUT/KERNEL.EWI" "$OUT/aweos-uefi-test.img" || fail "ESP build"
python3 - "$OUT/KERNEL.EWI" "$OUT/KERNEL-tampered.EWI" <<'PYEOF'
import sys
from pathlib import Path

data = bytearray(Path(sys.argv[1]).read_bytes())
# Flip one byte inside the signed kernel payload (offset 256 + 4096).
data[256 + 4096] ^= 0xFF
Path(sys.argv[2]).write_bytes(bytes(data))
print("tampered KERNEL.EWI: one payload byte flipped")
PYEOF
build_esp "$OUT/KERNEL-tampered.EWI" "$OUT/aweos-uefi-test-tampered.img" \
    || fail "tampered ESP build"

if [ -n "${QEMU_BIN:-}" ]; then
    QEMU=("$QEMU_BIN")
elif [ -x "$QEMU_LOCAL/root/usr/bin/qemu-system-x86_64" ]; then
    export LD_LIBRARY_PATH="$QEMU_LOCAL/root/usr/lib/x86_64-linux-gnu:$QEMU_LOCAL/root/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export QEMU_MODULE_DIR="$QEMU_LOCAL/root/usr/lib/x86_64-linux-gnu/qemu"
    QEMU=("$QEMU_LOCAL/root/usr/bin/qemu-system-x86_64"
          -L "$QEMU_LOCAL/root/usr/share/qemu"
          -L "$QEMU_LOCAL/root/usr/share/seabios")
else
    QEMU=(qemu-system-x86_64)
fi

OVMF_CODE=""; OVMF_VARS=""
for dir in "$QEMU_LOCAL/root/usr/share/OVMF" /usr/share/OVMF /usr/share/edk2/ovmf; do
    if [ -s "$dir/OVMF_CODE_4M.fd" ] && [ -s "$dir/OVMF_VARS_4M.fd" ]; then
        OVMF_CODE="$dir/OVMF_CODE_4M.fd"; OVMF_VARS="$dir/OVMF_VARS_4M.fd"; break
    fi
done
[ -n "$OVMF_CODE" ] || fail "OVMF_CODE_4M.fd not found"

run_ovmf() { # image debug_log serial_log
    cp "$OVMF_VARS" "$OUT/OVMF_VARS.fd"; chmod +w "$OUT/OVMF_VARS.fd"
    timeout --signal=TERM --kill-after=2s 20s "${QEMU[@]}" \
        -machine pc,accel=tcg -cpu qemu64 -m 512M \
        -drive "if=pflash,format=raw,unit=0,readonly=on,file=$OVMF_CODE" \
        -drive "if=pflash,format=raw,unit=1,file=$OUT/OVMF_VARS.fd" \
        -drive "if=none,id=uefi_disk,format=raw,file=$1" \
        -device qemu-xhci,id=xhci \
        -device usb-storage,drive=uefi_disk,bus=xhci.0,bootindex=1 \
        -net none -display none -serial "file:$3" \
        -monitor none -debugcon "file:$2" \
        -global isa-debugcon.iobase=0x402 -no-reboot -no-shutdown \
        >/dev/null 2>&1
    # Timeout (124) is expected: a booted kernel idles, and a rejected
    # image returns to firmware. The logs are the evidence.
    return 0
}

echo "== QEMU/OVMF boot: valid test-signed KERNEL.EWI =="
run_ovmf "$OUT/aweos-uefi-test.img" "$OUT/uefi-test-debug.log" "$OUT/uefi-test-serial.log"
echo "--- debugcon ---"; cat "$OUT/uefi-test-debug.log"
echo "--- serial (head) ---"; head -n 30 "$OUT/uefi-test-serial.log"
for marker in "AWEOS:UEFI:TEST_TRUST_ROOT:ACTIVE" \
              "AWEOS:UEFI:KERNEL:LOADED" \
              "AWEOS:UEFI:KERNEL:VERIFIED" \
              "AWEOS:UEFI:KERNEL:PLAN:PASS" \
              "AWEOS:UEFI:EBS:DONE" \
              "AWEOS:UEFI:KERNEL:COPY:PASS" \
              "AWEOS:UEFI:KERNEL:TRANSFER:COMPAT"; do
    grep -q "$marker" "$OUT/uefi-test-debug.log" \
        || fail "missing debugcon marker: $marker"
done
for marker in "AWEOS boot: x86_64 UEFI entry (aweloader)" \
              "AWEOS: kernel state = RUNNING" \
              "AWEOS: kernel is alive"; do
    grep -q "$marker" "$OUT/uefi-test-serial.log" \
        || fail "missing serial marker: $marker"
done
echo "PASS uefi-test-signed-boot (debugcon: $OUT/uefi-test-debug.log, serial: $OUT/uefi-test-serial.log)"

echo "== QEMU/OVMF boot: tampered KERNEL.EWI must be rejected =="
run_ovmf "$OUT/aweos-uefi-test-tampered.img" "$OUT/uefi-tampered-debug.log" "$OUT/uefi-tampered-serial.log"
echo "--- debugcon ---"; cat "$OUT/uefi-tampered-debug.log"
grep -q "AWEOS:UEFI:KERNEL:VERIFY:REJECTED" "$OUT/uefi-tampered-debug.log" \
    || fail "tampered image was not rejected"
if grep -q "AWEOS:UEFI:EBS:DONE" "$OUT/uefi-tampered-debug.log"; then
    fail "tampered image reached ExitBootServices"
fi
if grep -q "AWEOS: kernel is alive" "$OUT/uefi-tampered-serial.log"; then
    fail "tampered image booted the kernel"
fi
echo "PASS uefi-tampered-image-rejected (debugcon: $OUT/uefi-tampered-debug.log)"
echo "NOTE: TEST trust root only (ephemeral key). Production trust root remains empty/fail-closed."
