use clock_core::device_state::{BlobError, BlobKey, BlobStore};
use clock_core::provisioning::{WifiCredentials, MAX_LINE_BYTES};
use esp_idf_sys as sys;
use std::ffi::CStr;
use std::ptr;

const DISPLAY_CFG: &CStr = c"display_cfg";
const LAST_LIVE_STATE: &CStr = c"last_live_state";
const WIFI_CREDS: &CStr = c"wifi_creds";

fn check(code: i32) -> Result<(), BlobError> {
    if code == sys::ESP_OK {
        Ok(())
    } else {
        diagnostic!("NVS error: {code}");
        Err(BlobError::Io(code))
    }
}

fn blob_cstr(key: BlobKey) -> &'static CStr {
    match key {
        BlobKey::DisplayConfig => DISPLAY_CFG,
        BlobKey::LastLiveState => LAST_LIVE_STATE,
    }
}

pub struct Storage {
    handle: sys::nvs_handle_t,
}

impl Storage {
    pub fn open() -> Result<Self, BlobError> {
        check(unsafe { sys::nvs_flash_init() })?;
        let mut handle = 0;
        check(unsafe {
            sys::nvs_open(
                c"esp_clock".as_ptr(),
                sys::nvs_open_mode_t_NVS_READWRITE,
                &mut handle,
            )
        })?;
        Ok(Self { handle })
    }

    fn read_cstr(&self, key: &CStr, limit: usize) -> Result<Option<Vec<u8>>, BlobError> {
        let mut len = 0;
        // The null destination requests the size without reading into a buffer.
        let code =
            unsafe { sys::nvs_get_blob(self.handle, key.as_ptr(), ptr::null_mut(), &mut len) };
        if code == sys::ESP_ERR_NVS_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        if len > limit {
            return Err(BlobError::TooLarge);
        }
        let mut bytes = vec![0; len];
        check(unsafe {
            sys::nvs_get_blob(
                self.handle,
                key.as_ptr(),
                bytes.as_mut_ptr().cast(),
                &mut len,
            )
        })?;
        bytes.truncate(len);
        Ok(Some(bytes))
    }

    fn write_cstr(&mut self, key: &CStr, bytes: &[u8]) -> Result<(), BlobError> {
        check(unsafe {
            sys::nvs_set_blob(
                self.handle,
                key.as_ptr(),
                bytes.as_ptr().cast(),
                bytes.len(),
            )
        })
        .and_then(|()| check(unsafe { sys::nvs_commit(self.handle) }))
    }

    pub fn wifi_credentials(&self) -> Result<Option<WifiCredentials>, BlobError> {
        self.read_cstr(WIFI_CREDS, MAX_LINE_BYTES)?
            .map(|bytes| WifiCredentials::from_json(&bytes).map_err(|_| BlobError::Invalid))
            .transpose()
    }

    pub fn save_wifi_credentials(
        &mut self,
        credentials: &WifiCredentials,
    ) -> Result<(), BlobError> {
        credentials.validate().map_err(|_| BlobError::Invalid)?;
        let bytes = serde_json::to_vec(credentials).map_err(|_| BlobError::Invalid)?;
        if bytes.len() > MAX_LINE_BYTES {
            return Err(BlobError::TooLarge);
        }
        self.write_cstr(WIFI_CREDS, &bytes)
    }
}

impl BlobStore for Storage {
    fn read(&self, key: BlobKey, limit: usize) -> Result<Option<Vec<u8>>, BlobError> {
        self.read_cstr(blob_cstr(key), limit)
    }

    fn write(&mut self, key: BlobKey, bytes: &[u8]) -> Result<(), BlobError> {
        self.write_cstr(blob_cstr(key), bytes)
    }

    fn erase(&mut self, key: BlobKey) -> Result<(), BlobError> {
        let code = unsafe { sys::nvs_erase_key(self.handle, blob_cstr(key).as_ptr()) };
        if code == sys::ESP_ERR_NVS_NOT_FOUND {
            return Ok(());
        }
        check(code).and_then(|()| check(unsafe { sys::nvs_commit(self.handle) }))
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        unsafe { sys::nvs_close(self.handle) };
    }
}
