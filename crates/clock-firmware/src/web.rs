use crate::ota::EspOtaTarget;
use crate::runtime::Shared;
use clock_core::config::{Config, MAX_JSON_BYTES};
use clock_core::device_state::{LiveCommand, PresetCommand};
use clock_core::mapping::{MappingUpdate, TestCommand, MAX_MAPPING_BYTES};
use clock_core::ota::{receive_update, MAX_APP_SIZE};
use esp_idf_svc::http::server::{Configuration, EspHttpConnection, EspHttpServer, Request};
use esp_idf_svc::http::Method;
use esp_idf_svc::io::{EspIOError, Write};
use esp_idf_sys as sys;
use serde_json::json;
use std::time::Duration;

type Req<'a, 'b> = Request<&'a mut EspHttpConnection<'b>>;

fn respond(
    request: Req<'_, '_>,
    status: u16,
    content_type: &str,
    cache_control: &str,
    body: &[u8],
) -> Result<(), EspIOError> {
    let mut response = request.into_response(
        status,
        None,
        &[
            ("Content-Type", content_type),
            ("Cache-Control", cache_control),
        ],
    )?;
    response.write_all(body)
}

fn respond_json(request: Req<'_, '_>, status: u16, body: &[u8]) -> Result<(), EspIOError> {
    respond(request, status, "application/json", "no-store", body)
}

fn result(request: Req<'_, '_>, result: Result<(), String>) -> Result<(), EspIOError> {
    match result {
        Ok(()) => respond_json(request, 200, br#"{"ok":true}"#),
        Err(error) => respond_json(
            request,
            400,
            json!({"ok":false,"error":error}).to_string().as_bytes(),
        ),
    }
}

fn require_content_type(request: &Req<'_, '_>, expected: &str) -> Result<(), String> {
    if !request
        .header("Content-Type")
        .unwrap_or("")
        .split(';')
        .next()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case(expected))
    {
        return Err(format!("{expected} required"));
    }
    Ok(())
}

fn length(request: &Req<'_, '_>, limit: usize) -> Result<usize, String> {
    if request.header("Transfer-Encoding").is_some() {
        return Err("transfer encoding is not supported".into());
    }
    let length: usize = request
        .header("Content-Length")
        .ok_or("Content-Length required")?
        .parse()
        .map_err(|_| "invalid Content-Length")?;
    if length == 0 || length > limit {
        return Err("invalid body size".into());
    }
    Ok(length)
}

fn body(request: &mut Req<'_, '_>, limit: usize) -> Result<Vec<u8>, String> {
    require_content_type(request, "application/json")?;
    let length = length(request, limit)?;
    let mut bytes = vec![0; length];
    let mut read = 0;
    while read < length {
        let count = request
            .read(&mut bytes[read..])
            .map_err(|_| "request read failed")?;
        if count == 0 {
            return Err("truncated request".into());
        }
        read += count;
    }
    Ok(bytes)
}

fn prepare_restart() -> Result<std::sync::mpsc::Sender<()>, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(4096)
        .spawn(move || {
            if receiver.recv().is_ok() {
                std::thread::sleep(Duration::from_secs(2));
                unsafe { sys::esp_restart() }
            }
        })
        .map_err(|_| "could not schedule restart".to_owned())?;
    Ok(sender)
}

fn reboot_response(
    request: Req<'_, '_>,
    sender: std::sync::mpsc::Sender<()>,
) -> Result<(), EspIOError> {
    let response = respond_json(request, 200, br#"{"ok":true,"rebooting":true}"#);
    let _ = sender.send(());
    response
}

struct ReqReader<'a, 'b, 'c>(&'c mut Req<'a, 'b>);

impl std::io::Read for ReqReader<'_, '_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0
            .read(buf)
            .map_err(|_| std::io::Error::other("upload read failed"))
    }
}

fn ota(request: &mut Req<'_, '_>) -> Result<std::sync::mpsc::Sender<()>, String> {
    require_content_type(request, "application/octet-stream")?;
    let length = length(request, MAX_APP_SIZE)?;
    let mut target = EspOtaTarget::open()?;
    let sender = prepare_restart()?;
    let mut reader = ReqReader(request);
    receive_update(&mut target, &mut reader, length)?;
    Ok(sender)
}

pub fn start(shared: Shared) -> Result<EspHttpServer<'static>, String> {
    let config = Configuration {
        stack_size: 16 * 1024,
        max_open_sockets: 3,
        max_sessions: 4,
        ..Default::default()
    };
    let mut server = EspHttpServer::new(&config).map_err(|e| e.to_string())?;
    for (path, content_type, content) in [
        (
            "/",
            "text/html; charset=utf-8",
            include_str!("../assets/index.html"),
        ),
        (
            "/app.css",
            "text/css; charset=utf-8",
            include_str!("../assets/app.css"),
        ),
        (
            "/pixels.js",
            "application/javascript; charset=utf-8",
            include_str!("../assets/pixels.js"),
        ),
        (
            "/app.js",
            "application/javascript; charset=utf-8",
            include_str!("../assets/app.js"),
        ),
        (
            "/mapping.js",
            "application/javascript; charset=utf-8",
            include_str!("../assets/mapping.js"),
        ),
    ] {
        server
            .fn_handler(path, Method::Get, move |req| {
                respond(req, 200, content_type, "no-cache", content.as_bytes())
            })
            .map_err(|e| e.to_string())?;
    }
    for (path, build_template) in [
        (
            "/api/template/bedroom",
            clock_core::profiles::bedroom as fn() -> Config,
        ),
        (
            "/api/template/living-room",
            clock_core::profiles::living_room as fn() -> Config,
        ),
    ] {
        server
            .fn_handler(path, Method::Get, move |req| {
                match serde_json::to_vec(&build_template()) {
                    Ok(bytes) => respond_json(req, 200, &bytes),
                    Err(_) => respond_json(req, 500, br#"{"ok":false,"error":"template error"}"#),
                }
            })
            .map_err(|e| e.to_string())?;
    }
    let animations_json = serde_json::to_vec(&clock_core::animation::catalog())
        .map_err(|e| format!("animation catalog error: {e}"))?;
    server
        .fn_handler("/api/animations", Method::Get, move |req| {
            respond_json(req, 200, &animations_json)
        })
        .map_err(|e| e.to_string())?;
    let palettes_json = serde_json::to_vec(clock_core::animation::GRADIENT_PALETTES)
        .map_err(|e| format!("gradient palette catalog error: {e}"))?;
    server
        .fn_handler("/api/palettes", Method::Get, move |req| {
            respond_json(req, 200, &palettes_json)
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/status", Method::Get, move |req| {
            let json = app
                .lock()
                .map(|mut state| state.status())
                .unwrap_or(json!({"error":"runtime unavailable"}));
            respond_json(req, 200, json.to_string().as_bytes())
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/config", Method::Get, move |req| {
            let validated = app
                .lock()
                .ok()
                .and_then(|state| state.validated_config().cloned());
            match validated.and_then(|c| serde_json::to_vec(c.config()).ok()) {
                Some(json) => respond_json(req, 200, &json),
                None => respond_json(
                    req,
                    404,
                    br#"{"ok":false,"error":"no valid configuration"}"#,
                ),
            }
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/config", Method::Put, move |mut req| {
            let value = body(&mut req, MAX_JSON_BYTES)
                .and_then(|bytes| Config::from_json(&bytes))
                .and_then(|config| {
                    app.lock()
                        .map_err(|_| "runtime unavailable".to_string())?
                        .replace_config(config)
                });
            result(req, value)
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/mapping", Method::Put, move |mut req| {
            let value = body(&mut req, MAX_MAPPING_BYTES)
                .and_then(|bytes| {
                    serde_json::from_slice::<MappingUpdate>(&bytes)
                        .map_err(|_| "invalid mapping update".to_string())
                })
                .and_then(|update| {
                    app.lock()
                        .map_err(|_| "runtime unavailable".to_string())?
                        .save_mapping(update)
                });
            result(req, value)
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/mapping-test", Method::Post, move |mut req| {
            let value = body(&mut req, MAX_MAPPING_BYTES)
                .and_then(|bytes| {
                    serde_json::from_slice::<TestCommand>(&bytes)
                        .map_err(|_| "invalid mapping test".to_string())
                })
                .and_then(|command| {
                    app.lock()
                        .map_err(|_| "runtime unavailable".to_string())?
                        .test_mapping(command)
                });
            match value {
                Ok(value) => respond_json(req, 200, value.to_string().as_bytes()),
                Err(error) => result(req, Err(error)),
            }
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/live", Method::Post, move |mut req| {
            let value = body(&mut req, 2048)
                .and_then(|bytes| {
                    serde_json::from_slice::<LiveCommand>(&bytes)
                        .map_err(|_| "invalid live request".into())
                })
                .and_then(|command| {
                    app.lock()
                        .map_err(|_| "runtime unavailable".to_string())?
                        .live(command)
                });
            result(req, value)
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/presets", Method::Post, move |mut req| {
            let value = body(&mut req, 2048)
                .and_then(|bytes| {
                    serde_json::from_slice::<PresetCommand>(&bytes)
                        .map_err(|_| "invalid preset request".into())
                })
                .and_then(|command| {
                    app.lock()
                        .map_err(|_| "runtime unavailable".to_string())?
                        .preset(command)
                });
            result(req, value)
        })
        .map_err(|e| e.to_string())?;
    let app = shared.clone();
    server
        .fn_handler("/api/ota", Method::Post, move |mut req| {
            let allowed = app.lock().is_ok_and(|state| state.writes_allowed());
            if !allowed {
                return result(req, Err("finish candidate verification before OTA".into()));
            }
            match ota(&mut req) {
                Ok(sender) => reboot_response(req, sender),
                Err(error) => result(req, Err(error)),
            }
        })
        .map_err(|e| e.to_string())?;
    server
        .fn_handler("/api/reboot", Method::Post, move |mut req| {
            match body(&mut req, 128).and_then(|bytes| {
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .map_err(|_| "invalid JSON".into())
            }) {
                Ok(value) if value == json!({}) => match prepare_restart() {
                    Ok(sender) => reboot_response(req, sender),
                    Err(error) => result(req, Err(error)),
                },
                Ok(_) => result(req, Err("expected an empty JSON object".into())),
                Err(error) => result(req, Err(error)),
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(server)
}
