use std::io::ErrorKind;

pub const APP_PREFIX_LEN: usize = 288;
pub const MAX_APP_SIZE: usize = 0x1f0000;

/// Check the fixed ESP32 image header and application descriptor prefix.
/// Full image integrity and chip revision still require ESP-IDF OTA validation.
pub fn valid_esp32_app_prefix(bytes: &[u8]) -> bool {
    bytes.len() >= APP_PREFIX_LEN
        && bytes[0] == 0xe9
        && (1..=16).contains(&bytes[1])
        && bytes[12..14] == [0, 0]
        && u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]) >= 256
        && bytes[32..36] == [0x32, 0x54, 0xcd, 0xab]
        && &bytes[80..90] == b"esp-clock\0"
}

pub trait OtaTarget {
    type Handle;

    fn partition_size(&self) -> Result<usize, String>;
    fn validate_prefix(&self, prefix: &[u8; APP_PREFIX_LEN]) -> Result<(), String>;
    fn begin(&mut self) -> Result<Self::Handle, String>;
    fn write(&mut self, handle: &mut Self::Handle, chunk: &[u8]) -> Result<(), String>;
    fn abort(&mut self, handle: Self::Handle);
    fn finish(&mut self, handle: Self::Handle, expected_length: usize) -> Result<(), String>;
}

/// Validates and streams an app-only OTA image, aborting cleanly on any mid-stream error.
pub fn receive_update<T: OtaTarget, R: std::io::Read>(
    target: &mut T,
    reader: &mut R,
    length: usize,
) -> Result<(), String> {
    let slot_size = target.partition_size()?;
    if length == 0 || length > slot_size {
        return Err("invalid body size".into());
    }
    if length < APP_PREFIX_LEN {
        return Err("invalid app image".into());
    }
    let mut first = [0u8; APP_PREFIX_LEN];
    reader.read_exact(&mut first).map_err(|error| {
        if error.kind() == ErrorKind::UnexpectedEof {
            "truncated upload"
        } else {
            "upload read failed"
        }
    })?;
    if !valid_esp32_app_prefix(&first) {
        return Err("not an ESP32 application image".into());
    }
    target.validate_prefix(&first)?;
    let mut handle = target.begin()?;
    let upload = (|| {
        target.write(&mut handle, &first)?;
        let mut remaining = length - first.len();
        let mut buffer = [0u8; 4096];
        while remaining > 0 {
            let chunk_len = remaining.min(buffer.len());
            let count = reader
                .read(&mut buffer[..chunk_len])
                .map_err(|_| "upload read failed")?;
            if count == 0 {
                return Err("truncated upload".into());
            }
            target.write(&mut handle, &buffer[..count])?;
            remaining -= count;
        }
        Ok(())
    })();
    if let Err(error) = upload {
        target.abort(handle);
        return Err(error);
    }
    target.finish(handle, length)
}
