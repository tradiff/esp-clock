use clock_core::ota::{OtaTarget, APP_PREFIX_LEN};
use esp_idf_sys as sys;
use std::ptr;

pub struct EspOtaTarget {
    partition: *const sys::esp_partition_t,
}

impl EspOtaTarget {
    pub fn open() -> Result<Self, String> {
        let partition = unsafe { sys::esp_ota_get_next_update_partition(ptr::null()) };
        if partition.is_null() {
            return Err("no inactive OTA partition".into());
        }
        Ok(Self { partition })
    }
}

impl OtaTarget for EspOtaTarget {
    type Handle = sys::esp_ota_handle_t;

    fn partition_size(&self) -> Result<usize, String> {
        Ok(unsafe { (*self.partition).size as usize })
    }

    fn validate_prefix(&self, prefix: &[u8; APP_PREFIX_LEN]) -> Result<(), String> {
        let header =
            unsafe { ptr::read_unaligned(prefix.as_ptr().cast::<sys::esp_image_header_t>()) };
        let app_desc =
            unsafe { ptr::read_unaligned(prefix[32..].as_ptr().cast::<sys::esp_app_desc_t>()) };
        let running = unsafe { sys::esp_app_get_description() };
        if running.is_null() || unsafe { (*running).project_name != app_desc.project_name } {
            return Err("image is incompatible with this Device".into());
        }
        if unsafe {
            sys::esp_ota_check_image_validity(
                sys::esp_partition_type_t_ESP_PARTITION_TYPE_APP,
                &header,
                &app_desc,
            )
        } != sys::ESP_OK
        {
            return Err("image is incompatible with this Device".into());
        }
        Ok(())
    }

    fn begin(&mut self) -> Result<Self::Handle, String> {
        let mut handle = 0;
        let result = unsafe {
            sys::esp_ota_begin(
                self.partition,
                sys::OTA_WITH_SEQUENTIAL_WRITES as usize,
                &mut handle,
            )
        };
        if result != sys::ESP_OK {
            return Err(format!("OTA begin failed: {result}"));
        }
        Ok(handle)
    }

    fn write(&mut self, handle: &mut Self::Handle, chunk: &[u8]) -> Result<(), String> {
        if unsafe { sys::esp_ota_write(*handle, chunk.as_ptr().cast(), chunk.len()) } != sys::ESP_OK
        {
            return Err("OTA write failed".into());
        }
        Ok(())
    }

    fn abort(&mut self, handle: Self::Handle) {
        unsafe { sys::esp_ota_abort(handle) };
    }

    fn finish(&mut self, handle: Self::Handle, expected_length: usize) -> Result<(), String> {
        let result = unsafe { sys::esp_ota_end(handle) };
        if result != sys::ESP_OK {
            return Err(format!("invalid app image: {result}"));
        }
        let position = sys::esp_partition_pos_t {
            offset: unsafe { (*self.partition).address },
            size: unsafe { (*self.partition).size },
        };
        let mut metadata = sys::esp_image_metadata_t::default();
        let result = unsafe {
            sys::esp_image_verify(
                sys::esp_image_load_mode_t_ESP_IMAGE_VERIFY_SILENT,
                &position,
                &mut metadata,
            )
        };
        if result != sys::ESP_OK || metadata.image_len as usize != expected_length {
            return Err("upload length does not match the validated app image".into());
        }
        let result = unsafe { sys::esp_ota_set_boot_partition(self.partition) };
        if result != sys::ESP_OK {
            return Err(format!("OTA selection failed: {result}"));
        }
        Ok(())
    }
}
