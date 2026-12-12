# ESP Clock firmware

ESP Clock is Rust firmware for a four-digit, seven-segment Pixel clock built
with an ESP32. Its web interface controls Brightness, Animations, Presets,
Schedules, and Pixel mapping.

The web interface and OTA updates have no authentication. Use them only on a
trusted LAN. Never expose a Device to the internet.

## Build and test

Install [mise](https://mise.jdx.dev/), then run:

```sh
mise run install
mise run test
mise run build
```

Host tests include Rust and admin UI checks and do not require hardware.
The build produces `dist/app.bin` for OTA updates and `dist/fullrecovery.bin`
for full recovery.

## OTA updates

Build the firmware, then upload the app-only image:

```sh
mise run build
mise run deploy-ota -- --host http://device.local
```

You can also upload `dist/app.bin` in the web interface. Never upload
`dist/fullrecovery.bin` over OTA. An accepted upload starts a reboot; check the
Device's firmware status afterward to confirm that boot health passed.

## Recovery

Before installation or recovery, inspect the Device, wiring, power supply, and
flash size. Measure safe power, calibrate Brightness, and verify the Pixel
mapping. Make a private full-flash backup before writing firmware. The backup
can contain credentials.

Opening a USB serial port can reset the Device. Backing up or flashing requires
explicit authorization.

```sh
# Specify the correct port and a private backup destination.
espflash read-flash --port /dev/ttyUSB0 0x0 0x400000 /private/path/backup.bin
```

`mise run deploy-usb -- --port /dev/ttyUSB0` builds and writes the full recovery
image. **This erases the existing configuration and credentials.** Afterward,
provision WiFi and import a redacted configuration.

For manual recovery, use the verified `dist/fullrecovery.bin`:

```sh
espflash erase-flash --port /dev/ttyUSB0
espflash write-bin --chip esp32 --port /dev/ttyUSB0 0x0 dist/fullrecovery.bin
```

## USB WiFi provisioning

Close any serial monitor and select the correct port:

```sh
mise run provision-wifi -- --port /dev/ttyUSB0 --ssid "Your SSID"
```

Omit `--ssid` for a prompt. Enter the password at the hidden prompt, or leave it
empty for an open network. Never put passwords in command arguments, files, or
logs. Provisioning changes WiFi credentials, not display configuration.

## References

- [Firmware interfaces](crates/clock-firmware/README.md): HTTP, mapping, and UART.
- [Core integration](crates/clock-core/README.md): rendering and persistence contracts.
- [Glossary](GLOSSARY.md): project terminology.
