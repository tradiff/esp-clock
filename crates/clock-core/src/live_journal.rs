use crate::config::{Config, LastLiveState, Result};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    previous_config: Option<u64>,
    previous: Option<serde_json::Value>,
    next_config: u64,
    next: Option<serde_json::Value>,
}

struct FnvWriter(u64);

impl io::Write for FnvWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for &byte in buf {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn fingerprint(config: &Config) -> Result<u64> {
    config.validate()?;
    let mut writer = FnvWriter(0xcbf2_9ce4_8422_2325);
    serde_json::to_writer(&mut writer, config).map_err(|e| e.to_string())?;
    Ok(writer.0)
}

pub fn transition(
    old: Option<&Config>,
    previous: Option<&LastLiveState>,
    new: &Config,
    next: Option<&LastLiveState>,
) -> Result<Vec<u8>> {
    if let Some(state) = previous {
        state.validate(old.ok_or("missing previous configuration")?)?;
    }
    if let Some(state) = next {
        state.validate(new)?;
    }
    let value = |state: Option<&LastLiveState>| {
        state
            .map(serde_json::to_value)
            .transpose()
            .map_err(|e| e.to_string())
    };
    serde_json::to_vec(&Journal {
        previous_config: old.map(fingerprint).transpose()?,
        previous: value(previous)?,
        next_config: fingerprint(new)?,
        next: value(next)?,
    })
    .map_err(|e| e.to_string())
}

pub fn resolve(bytes: &[u8], config: &Config) -> Result<Option<LastLiveState>> {
    if let Ok(state) = LastLiveState::from_json(bytes, config) {
        return Ok(Some(state));
    }
    let journal: Journal = serde_json::from_slice(bytes).map_err(|_| "invalid live state")?;
    let current = fingerprint(config)?;
    let value = if current == journal.next_config {
        journal.next
    } else if journal.previous_config == Some(current) {
        journal.previous
    } else {
        return Err("live state configuration mismatch".into());
    };
    value
        .map(|value| {
            let bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
            LastLiveState::from_json(&bytes, config)
        })
        .transpose()
}
