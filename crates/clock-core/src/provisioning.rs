use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const COMMAND_PREFIX: &[u8] = b"ESPCLOCK-WIFI ";
pub const RESPONSE_PREFIX: &[u8] = b"ESPCLOCK-WIFI-RES ";
/// Maximum frame bytes, excluding the line ending.
pub const MAX_LINE_BYTES: usize = 1024;
pub const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// Deliberately does not implement `Debug`: credentials must never appear in logs.
#[derive(Serialize)]
pub struct WifiCredentials {
    ssid: String,
    password: String,
}

impl WifiCredentials {
    pub fn new(ssid: String, password: String) -> Result<Self, ProvisionError> {
        let credentials = Self { ssid, password };
        credentials.validate()?;
        Ok(credentials)
    }

    pub fn ssid(&self) -> &str {
        &self.ssid
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    /// Parse a credential blob without ever exposing parser errors containing input.
    pub fn from_json(bytes: &[u8]) -> Result<Self, ProvisionError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            ssid: String,
            password: String,
        }
        if bytes.len() > MAX_LINE_BYTES - COMMAND_PREFIX.len() {
            return Err(ProvisionError::TooLong);
        }
        let record: Record = serde_json::from_slice(bytes).map_err(|_| ProvisionError::Invalid)?;
        Self::new(record.ssid, record.password)
    }

    pub fn validate(&self) -> Result<(), ProvisionError> {
        if self.ssid.is_empty()
            || self.ssid.len() > 32
            || self.ssid.chars().any(char::is_control)
            || !(self.password.is_empty()
                || ((8..=63).contains(&self.password.len())
                    && self.password.bytes().all(|b| (0x20..=0x7e).contains(&b))))
        {
            return Err(ProvisionError::Invalid);
        }
        Ok(())
    }

    /// The caller must write this only to the intended UART, never to logs.
    pub fn command_line(&self) -> Result<Vec<u8>, ProvisionError> {
        self.validate()?;
        let mut line = COMMAND_PREFIX.to_vec();
        serde_json::to_writer(&mut line, self).map_err(|_| ProvisionError::Invalid)?;
        if line.len() > MAX_LINE_BYTES {
            return Err(ProvisionError::TooLong);
        }
        line.push(b'\n');
        Ok(line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvisionError {
    Invalid,
    TooLong,
    Timeout,
    StorageFailure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WifiResponse {
    Saved,
    Error(ProvisionError),
}

/// Only fixed error codes are serialized, never input or storage error details.
pub fn response_line(error: Option<ProvisionError>) -> Vec<u8> {
    #[derive(Serialize)]
    struct Response {
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ProvisionError>,
    }
    let mut line = RESPONSE_PREFIX.to_vec();
    serde_json::to_writer(
        &mut line,
        &Response {
            ok: error.is_none(),
            error,
        },
    )
    .expect("fixed response serialization");
    line.push(b'\n');
    line
}

/// Parse a complete frame, without its line ending. Other UART traffic is ignored.
pub fn parse_command(line: &[u8]) -> Option<Result<WifiCredentials, ProvisionError>> {
    let body = line.strip_prefix(COMMAND_PREFIX)?;
    Some(if line.len() > MAX_LINE_BYTES {
        Err(ProvisionError::TooLong)
    } else {
        WifiCredentials::from_json(body)
    })
}

/// Parse a complete response frame; other UART traffic is ignored.
pub fn parse_response(line: &[u8]) -> Option<Result<WifiResponse, ProvisionError>> {
    let body = line.strip_prefix(RESPONSE_PREFIX)?;
    if line.len() > MAX_LINE_BYTES {
        return Some(Err(ProvisionError::TooLong));
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Response {
        ok: bool,
        error: Option<ProvisionError>,
    }
    Some(
        serde_json::from_slice::<Response>(body)
            .map_err(|_| ProvisionError::Invalid)
            .and_then(|response| match (response.ok, response.error) {
                (true, None) => Ok(WifiResponse::Saved),
                (false, Some(error)) => Ok(WifiResponse::Error(error)),
                _ => Err(ProvisionError::Invalid),
            }),
    )
}

/// A line receiver that drops oversized or timed-out frames until the next newline.
/// `now` must be monotonic; call `expire` while the UART is idle.
#[derive(Default)]
pub struct WifiLineReceiver {
    line: Vec<u8>,
    started: Option<Duration>,
    discarding: bool,
}

impl WifiLineReceiver {
    pub fn expire(&mut self, now: Duration) -> Option<ProvisionError> {
        if !self.discarding
            && self
                .started
                .is_some_and(|start| now.saturating_sub(start) >= FRAME_TIMEOUT)
        {
            let command = self.line.starts_with(COMMAND_PREFIX);
            self.line.clear();
            self.started = None;
            self.discarding = true;
            return command.then_some(ProvisionError::Timeout);
        }
        None
    }

    pub fn push(
        &mut self,
        byte: u8,
        now: Duration,
    ) -> Option<Result<WifiCredentials, ProvisionError>> {
        let expired = self.expire(now);
        if self.discarding {
            if byte == b'\n' {
                self.discarding = false;
            }
            return expired.map(Err);
        }
        if byte == b'\n' {
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let result = parse_command(&self.line);
            self.line.clear();
            self.started = None;
            return result;
        }
        self.started.get_or_insert(now);
        if self.line.len() >= MAX_LINE_BYTES
            && !(self.line.len() == MAX_LINE_BYTES && byte == b'\r')
        {
            let command = self.line.starts_with(COMMAND_PREFIX);
            self.line.clear();
            self.started = None;
            self.discarding = true;
            return command.then_some(Err(ProvisionError::TooLong));
        }
        self.line.push(byte);
        None
    }
}
