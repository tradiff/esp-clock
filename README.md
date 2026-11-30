# ESP Clock firmware

The firmware is build-verifiable, but is not yet commissioned or hardware
verified. Do not install it on a Device until its electrical safety, mapping,
rollback, and recovery have been tested. See
[firmware interfaces](crates/clock-firmware/README.md) for the HTTP and UART
contracts. HTTP administration and OTA have no authentication; use a trusted
LAN only and never expose a Device to the internet.

## Build

Install [mise](https://mise.jdx.dev/), then run:

```sh
mise run install
mise run test
mise run build
```

The host tests require no hardware or Xtensa toolchain. The release build
uses the pinned Xtensa Rust toolchain and ESP-IDF v6.1.1. If an SDK environment
is already active, it must be v6.1.1; otherwise the native builder installs
the SDK and its tools. An EIM v6.1.1 activation script in the usual home
directory is reused when available. `espup` writes `~/export-esp.sh` (or the
path in `ESPUP_EXPORT_FILE`), which the build task sources automatically.

`dist/app.bin` is an app-only OTA image. `dist/fullrecovery.bin` is a 4 MiB
image containing the ESP-IDF-built rollback-enabled bootloader, the explicit
`partitions.csv`, blank NVS/otadata, `app.bin` in `ota_0`, and a blank
`ota_1`. The build verifies these contents and the app slot limit before
publishing them. It also copies the SDK bootloader to `dist/bootloader.bin`;
`espflash.toml` points to that file so a missing bootloader is an error, not
permission to use espflash's bundled bootloader. Never substitute the SDK's
default generated single-app partition table for `partitions.csv`.

## Recovery workflow

Before installation, inspect the Device, flash size, wiring, supply, and any
RTC; measure safe power and calibrate Brightness, verify the Pixel mapping, and
make a private full-flash backup. Test one Device before migrating the second.
Opening USB can reset a Device; backing up or flashing requires explicit
operator authorization. Backups can contain secrets: keep them private and
outside the repository.

```sh
# Specify the correct port and a private backup destination.
espflash read-flash --port /dev/ttyUSB0 0x0 0x400000 /private/path/backup.bin
```

`mise run deploy-usb -- --port /dev/ttyUSB0` builds and writes the full image
at offset zero. **This destroys all existing configuration and credentials**;
it is not an app-only update. After full recovery, provision WiFi
over USB and import a redacted configuration.

For destructive manual recovery, use the verified `dist/fullrecovery.bin`:

```sh
espflash erase-flash --port /dev/ttyUSB0
espflash write-bin --chip esp32 --port /dev/ttyUSB0 0x0 dist/fullrecovery.bin
```

## USB WiFi provisioning

Close any serial monitor and select the correct port:

```sh
mise run provision-wifi -- --port /dev/ttyUSB0 --ssid "Your SSID"
```

Omit `--ssid` for a prompt. Enter the password at the hidden terminal prompt;
leave it empty for an open network. Never put passwords in command arguments,
files, or logs. The helper uses 115200 8N1, requests DTR and RTS deasserted,
waits two seconds for startup, and ignores unrelated UART lines. Port opening
or adapter control-line behavior may still reset the Device. Provisioning
changes only WiFi credentials, not display configuration.

## OTA updates

Build first, then upload the app-only image:

```sh
mise run build
mise run deploy-ota -- --host http://device.local
```

The default image is `dist/app.bin`; use `--image PATH` to select another
app-only image. Alternatively, upload `dist/app.bin` in the web UI. Never
upload `dist/fullrecovery.bin` over OTA. The CLI checks the size and ESP32
app prefix before connecting; the Device performs full image, compatibility,
and integrity checks. OTA acceptance schedules a reboot, not proof that the
new image passed boot health or rollback checks.
