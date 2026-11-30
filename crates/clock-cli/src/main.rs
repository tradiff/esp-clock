mod ota;
mod provision;

use std::io::{self, Write};
use std::process::ExitCode;

const HELP: &str = "Usage: clock-cli <COMMAND>\n\nCommands:\n  provision-wifi  Save WiFi credentials over USB\n  deploy-ota      Upload an app-only firmware image\n\nUse clock-cli <COMMAND> --help for options.";
const WIFI_HELP: &str = "Usage: clock-cli provision-wifi --port <PATH> [--ssid <SSID>]\n\nOpens USB, which may reset the Device. The password is prompted with hidden echo.";
const OTA_HELP: &str = "Usage: clock-cli deploy-ota --host <HOST_OR_HTTP_URL> [--image <PATH>]\n       clock-cli deploy-ota <HOST_OR_HTTP_URL> [--image <PATH>]\n\nThe image defaults to dist/app.bin. Never upload fullrecovery.bin.";

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        return Err(HELP.into());
    };
    let remaining: Vec<_> = args.collect();
    if command == "--help" || command == "-h" {
        println!("{HELP}");
        return Ok(());
    }
    let help = match command.as_str() {
        "provision-wifi" => WIFI_HELP,
        "deploy-ota" => OTA_HELP,
        _ => return Err(HELP.into()),
    };
    if remaining.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{help}");
        return Ok(());
    }
    let mut port = None;
    let mut ssid = None;
    let mut host = None;
    let mut image = None;
    let mut args = remaining.into_iter();
    while let Some(arg) = args.next() {
        let target = match (command.as_str(), arg.as_str()) {
            ("provision-wifi", "--port") => &mut port,
            ("provision-wifi", "--ssid") => &mut ssid,
            ("deploy-ota", "--host") => &mut host,
            ("deploy-ota", "--image") => &mut image,
            ("deploy-ota", _) if !arg.starts_with('-') && host.is_none() => {
                host = Some(arg);
                continue;
            }
            _ => return Err(format!("Invalid option.\n{help}")),
        };
        if target.is_some() {
            return Err(format!("Duplicate option.\n{help}"));
        }
        *target = Some(
            args.next()
                .ok_or_else(|| format!("Missing option value.\n{help}"))?,
        );
    }
    match command.as_str() {
        "provision-wifi" => {
            let port = port.ok_or_else(|| format!("A port is required.\n{help}"))?;
            let ssid = match ssid {
                Some(ssid) => ssid,
                None => {
                    eprint!("WiFi SSID: ");
                    io::stderr()
                        .flush()
                        .map_err(|_| "Could not display prompt")?;
                    let mut input = String::new();
                    io::stdin()
                        .read_line(&mut input)
                        .map_err(|_| "Could not read SSID")?;
                    input.trim_end_matches(['\r', '\n']).to_owned()
                }
            };
            let password = rpassword::prompt_password("WiFi password (empty for open network): ")
                .map_err(|_| "Could not read password from terminal")?;
            let credentials = clock_core::provisioning::WifiCredentials::new(ssid, password)
                .map_err(|_| "Invalid WiFi credentials: SSID must be 1–32 UTF-8 bytes without control characters; password must be empty or 8–63 printable ASCII bytes")?;
            provision::open_and_send(&port, &credentials)?;
            println!("WiFi credentials saved; the Device will reconnect.");
        }
        "deploy-ota" => {
            let host = host.ok_or_else(|| format!("A host is required.\n{help}"))?;
            ota::upload(&host, image.as_deref().unwrap_or("dist/app.bin"))?;
            println!("OTA accepted; the Device is rebooting.");
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
