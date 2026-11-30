use crate::runtime::Shared;
use clock_core::health::{BootHealth, BootHealthState, HealthAction, HealthSample};
use esp_idf_sys as sys;
use std::ffi::CStr;
use std::ptr;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub struct ImageState {
    pub partition: Option<String>,
    pub ota_state_known: bool,
    pub pending_verify: bool,
    pub confirmed: bool,
}

fn decode_partition_label(partition: *const sys::esp_partition_t) -> Option<String> {
    if partition.is_null() {
        return None;
    }
    let label = unsafe { &(*partition).label };
    #[allow(clippy::unnecessary_cast)] // c_char signedness differs by target.
    let bytes = label.map(|ch| ch as u8);
    let text = match CStr::from_bytes_until_nul(&bytes) {
        Ok(cstr) => cstr.to_string_lossy().into_owned(),
        Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    Some(text)
}

pub fn image_state() -> ImageState {
    let partition = unsafe { sys::esp_ota_get_running_partition() };
    let label = decode_partition_label(partition);
    if partition.is_null() {
        return ImageState {
            partition: None,
            ota_state_known: false,
            pending_verify: false,
            confirmed: false,
        };
    }
    let mut state = 0;
    let result = unsafe { sys::esp_ota_get_state_partition(partition, &mut state) };
    if result == sys::ESP_ERR_NOT_FOUND {
        let ota_data = unsafe {
            sys::esp_partition_find_first(
                sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
                sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_OTA,
                ptr::null(),
            )
        };
        if !ota_data.is_null() && unsafe { (*ota_data).size } >= 8192 {
            let mut first = [0u8; 32];
            let mut second = [0u8; 32];
            let reads_ok = unsafe {
                sys::esp_partition_read(ota_data, 0, first.as_mut_ptr().cast(), first.len())
                    == sys::ESP_OK
                    && sys::esp_partition_read(
                        ota_data,
                        4096,
                        second.as_mut_ptr().cast(),
                        second.len(),
                    ) == sys::ESP_OK
            };
            if reads_ok && first.iter().chain(&second).all(|byte| *byte == 0xff) {
                return ImageState {
                    partition: label,
                    ota_state_known: true,
                    pending_verify: false,
                    confirmed: false,
                };
            }
        }
        return ImageState {
            partition: label,
            ota_state_known: false,
            pending_verify: false,
            confirmed: false,
        };
    }
    if result != sys::ESP_OK {
        diagnostic!("OTA partition state failed: {result}");
        return ImageState {
            partition: label,
            ota_state_known: false,
            pending_verify: false,
            confirmed: false,
        };
    }
    ImageState {
        partition: label,
        ota_state_known: true,
        pending_verify: state == sys::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY,
        confirmed: state == sys::esp_ota_img_states_t_ESP_OTA_IMG_VALID,
    }
}

pub fn supervise(shared: Shared) -> ! {
    let registered = unsafe { sys::esp_task_wdt_add(ptr::null_mut()) } == sys::ESP_OK;
    let start = Instant::now();
    let mut health = BootHealth::new(registered);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let watchdog_ok = !registered || unsafe { sys::esp_task_wdt_reset() } == sys::ESP_OK;
        let (heartbeat, local_ok, pending_verify, state_known) = match shared.lock() {
            Ok(app) => (
                app.heartbeat.load(Ordering::Acquire),
                app.http_started
                    && app.state.config_error().is_none()
                    && (app.config().is_none() || app.driver_error.is_none()),
                app.pending_verify,
                app.ota_state_known,
            ),
            Err(_) => (0, false, false, false),
        };
        let action = health.step(HealthSample {
            elapsed: start.elapsed(),
            heartbeat,
            watchdog_ok,
            local_ok,
            state_known,
            pending_verify,
        });
        match action {
            HealthAction::Continue => {}
            HealthAction::MarkResult { passed } => {
                if let Ok(mut app) = shared.lock() {
                    app.boot_health = if passed {
                        BootHealthState::Passed
                    } else {
                        BootHealthState::Failed
                    };
                }
            }
            HealthAction::ConfirmOta => {
                if let Ok(mut app) = shared.lock() {
                    app.boot_health = BootHealthState::Passed;
                }
                let result = unsafe { sys::esp_ota_mark_app_valid_cancel_rollback() };
                if result == sys::ESP_OK {
                    if let Ok(mut app) = shared.lock() {
                        app.pending_verify = false;
                        app.confirmed = true;
                    }
                } else {
                    diagnostic!("OTA confirmation failed: {result}");
                    unsafe { sys::esp_ota_mark_app_invalid_rollback_and_reboot() };
                    unsafe { sys::esp_restart() };
                }
            }
            HealthAction::RollbackAndReboot => {
                if let Ok(mut app) = shared.lock() {
                    app.boot_health = BootHealthState::Failed;
                }
                diagnostic!("OTA candidate failed local health checks; rolling back");
                unsafe { sys::esp_ota_mark_app_invalid_rollback_and_reboot() };
                unsafe { sys::esp_restart() };
            }
            HealthAction::Restart => {
                diagnostic!("Display owner stalled; restarting");
                unsafe { sys::esp_restart() };
            }
        }
    }
}
