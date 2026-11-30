use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;

const MAX_APP_SIZE: u64 = clock_core::ota::MAX_APP_SIZE as u64;
const MAX_RESPONSE: u64 = 8192;

struct Upload {
    file: File,
    remaining: u64,
    size: u64,
    reported: u64,
}

impl Read for Upload {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buffer.is_empty() {
            return Ok(0);
        }
        let limit = buffer.len().min(self.remaining as usize);
        let count = self.file.read(&mut buffer[..limit])?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "app image changed during upload",
            ));
        }
        self.remaining -= count as u64;
        let percent = (self.size - self.remaining) * 100 / self.size;
        if percent / 10 > self.reported / 10 {
            eprintln!("Read for upload: {percent}%");
            self.reported = percent;
        }
        Ok(count)
    }
}

pub fn upload(host: &str, image: &str) -> Result<(), String> {
    let mut file = File::open(image).map_err(|_| "Could not open app image")?;
    let size = file
        .metadata()
        .map_err(|_| "Could not inspect app image")?
        .len();
    if size == 0 || size > MAX_APP_SIZE {
        return Err("App image must be non-empty and fit the 0x1F0000-byte OTA slot; full recovery images cannot be uploaded".into());
    }
    let mut prefix = [0; clock_core::ota::APP_PREFIX_LEN];
    file.read_exact(&mut prefix)
        .map_err(|_| "Invalid or truncated app image")?;
    if !clock_core::ota::valid_esp32_app_prefix(&prefix) {
        return Err("Not an ESP32 application image; never upload fullrecovery.bin".into());
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "Could not rewind app image")?;

    let address = if host.contains("://") {
        host.to_owned()
    } else {
        format!("http://{host}")
    };
    let mut url = url::Url::parse(&address).map_err(|_| "Invalid HTTP host or URL")?;
    if url.scheme() != "http"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "/" | "/api/ota")
    {
        return Err(
            "Expected an HTTP host or URL without credentials, query, or unrelated path".into(),
        );
    }
    url.set_path("/api/ota");
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(30))
        .redirects(0)
        .build();
    eprintln!("Uploading {size} bytes of app firmware...");
    let response = match agent
        .post(url.as_str())
        .set("Content-Type", "application/octet-stream")
        .set("Content-Length", &size.to_string())
        .send(Upload {
            file,
            remaining: size,
            size,
            reported: 0,
        }) {
        Ok(response) => response,
        Err(ureq::Error::Status(status, response)) => {
            let mut body = Vec::new();
            let _ = response
                .into_reader()
                .take(MAX_RESPONSE)
                .read_to_end(&mut body);
            let message = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
                .map(|message| {
                    message
                        .chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>()
                })
                .filter(|message| !message.is_empty());
            return Err(match message {
                Some(message) => format!("OTA failed with HTTP status {status}: {message}"),
                None => format!("OTA failed with HTTP status {status}"),
            });
        }
        Err(_) => return Err("OTA network or HTTP request failed".into()),
    };
    if !(200..300).contains(&response.status()) {
        return Err(format!("OTA failed with HTTP status {}", response.status()));
    }
    let content_length = response
        .header("Content-Length")
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|_| "Invalid OTA response length")
        })
        .transpose()?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut body)
        .map_err(|_| "Could not read complete OTA response")?;
    if body.len() as u64 > MAX_RESPONSE
        || content_length.is_some_and(|length| length != body.len() as u64)
    {
        return Err("Invalid or truncated OTA response".into());
    }
    let response: serde_json::Value =
        serde_json::from_slice(&body).map_err(|_| "Invalid OTA JSON response")?;
    if response.get("ok") != Some(&serde_json::Value::Bool(true))
        || response.get("rebooting") != Some(&serde_json::Value::Bool(true))
    {
        return Err("Device did not accept the OTA update and confirm reboot".into());
    }
    Ok(())
}
