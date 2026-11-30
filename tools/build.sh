#!/usr/bin/env bash
set -eo pipefail
cd "$(dirname "$0")/.."

source "${ESPUP_EXPORT_FILE:-$HOME/export-esp.sh}"

if [[ -z "${IDF_PATH:-}" && -f "$HOME/.espressif/tools/activate_idf_v6.1.1.sh" ]]; then
    # The generated activation script may try to change the user's EIM selection.
    eim() { :; }
    source "$HOME/.espressif/tools/activate_idf_v6.1.1.sh" >/dev/null || true
    unset -f eim
fi
if [[ -n "${IDF_PATH:-}" ]]; then
    [[ "$(git -C "$IDF_PATH" describe --tags --exact-match)" == "v6.1.1" ]]
    [[ -x "${IDF_PYTHON_ENV_PATH:?SDK Python environment missing}/bin/python" ]]
    export PATH="$IDF_PATH/tools:$PATH"
    export ESP_IDF_TOOLS_INSTALL_DIR=fromenv
fi
export ESP_IDF_VERSION=tag:v6.1.1

mkdir -p target
cargo +esp build --locked --release --target xtensa-esp32-espidf \
    -Zbuild-std=std,panic_abort -p clock-firmware \
    --message-format=json-render-diagnostics > target/clock-firmware-build.jsonl

out=$(python - <<'PY'
import json

with open("target/clock-firmware-build.jsonl") as messages:
    paths = [message["out_dir"] for line in messages
             if (message := json.loads(line)).get("reason") == "build-script-executed"
             and message.get("package_id", "").split("@", 1)[0].endswith("#esp-idf-sys")]
if len(paths) != 1:
    raise SystemExit(f"Expected one esp-idf-sys build output, got {paths}")
print(paths[0])
PY
)
bootloader="$out/build/bootloader/bootloader.bin"
sdkconfig="$out/sdkconfig"
grep -qx 'CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y' "$sdkconfig"
grep -qx 'CONFIG_PARTITION_TABLE_OFFSET=0x8000' "$sdkconfig"
test -s "$bootloader"

staging=$(mktemp -d target/clock-release.XXXXXXXX)
trap 'rm -f "$staging/app.bin" "$staging/fullrecovery.bin" "$staging/partition-table.bin"; rmdir "$staging"' EXIT
elf=target/xtensa-esp32-espidf/release/clock-firmware
espflash partition-table --to-binary --output "$staging/partition-table.bin" partitions.csv
espflash save-image --chip esp32 --flash-size 4mb --bootloader "$bootloader" \
    --partition-table partitions.csv --target-app-partition ota_0 "$elf" "$staging/app.bin" &
pid_app=$!
espflash save-image --chip esp32 --flash-size 4mb --merge --bootloader "$bootloader" \
    --partition-table partitions.csv --target-app-partition ota_0 "$elf" "$staging/fullrecovery.bin" &
pid_full=$!
wait "$pid_app"
wait "$pid_full"

python - "$bootloader" "$staging" <<'PY'
import hashlib
import pathlib
import struct
import sys

bootloader = pathlib.Path(sys.argv[1]).read_bytes()
stage = pathlib.Path(sys.argv[2])
app = (stage / "app.bin").read_bytes()
table = (stage / "partition-table.bin").read_bytes()
full = (stage / "fullrecovery.bin").read_bytes()
slot_size = 0x1F0000
if not 0 < len(app) <= slot_size:
    raise SystemExit(f"App size {len(app)} exceeds OTA slot {slot_size}")
if app[80:112] != b"esp-clock\0" + b"\0" * 22:
    raise SystemExit("App descriptor project name is not esp-clock")
if not 24 + 32 < len(bootloader) <= 0x7000:
    raise SystemExit("Bootloader does not fit before partition table")
if len(full) != 0x400000:
    raise SystemExit("Recovery image is not 4 MiB")
merged_boot = full[0x1000:0x1000 + len(bootloader)]
# espflash may rewrite the image header and its digest for the flash settings.
if (bootloader[24:-32] != merged_boot[24:-32]
        or hashlib.sha256(bootloader[:-32]).digest() != bootloader[-32:]
        or hashlib.sha256(merged_boot[:-32]).digest() != merged_boot[-32:]):
    raise SystemExit("Recovery bootloader differs from the SDK build or has an invalid digest")
if full[0x8000:0x8000 + len(table)] != table:
    raise SystemExit("Recovery partition table differs from partitions.csv")
entries = [struct.unpack("<HBBII16sI", table[i:i + 32]) for i in range(0, 128, 32)]
expected = [
    (0x50AA, 1, 2, 0x9000, 0x10000, b"nvs", 0),
    (0x50AA, 1, 0, 0x19000, 0x2000, b"otadata", 0),
    (0x50AA, 0, 0x10, 0x20000, slot_size, b"ota_0", 0),
    (0x50AA, 0, 0x11, 0x210000, slot_size, b"ota_1", 0),
]
entries = [(magic, kind, subtype, offset, size, name.rstrip(b"\0"), flags)
           for magic, kind, subtype, offset, size, name, flags in entries]
if entries != expected or table[128:130] != b"\xeb\xeb":
    raise SystemExit("Partition table does not match the required dual-OTA layout")
if full[0x9000:0x1B000].count(0xFF) != 0x12000:
    raise SystemExit("Recovery NVS/otadata must be blank")
if full[0x20000:0x20000 + len(app)] != app:
    raise SystemExit("Recovery app differs from app.bin")
if full[0x210000:].count(0xFF) != 0x1F0000:
    raise SystemExit("Recovery second OTA slot must be blank")
remaining = slot_size - len(app)
print(f"Bootloader: {sys.argv[1]} ({len(bootloader)} bytes)")
print(f"OTA app: {len(app)} / {slot_size} bytes; {remaining} bytes ({100 * remaining / slot_size:.2f}%) remaining")
print("Recovery: 4194304 bytes; verified bootloader, partition table, blank NVS/otadata and ota_1, and app")
PY
mkdir -p dist
cp "$bootloader" dist/bootloader.bin
cp "$staging/app.bin" dist/app.bin
cp "$staging/fullrecovery.bin" dist/fullrecovery.bin
