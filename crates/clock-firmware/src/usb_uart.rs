use crate::runtime::SharedStorage;
use clock_core::provisioning::{response_line, ProvisionError, WifiCredentials, WifiLineReceiver};
use esp_idf_sys as sys;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

static TRANSMIT: Mutex<()> = Mutex::new(());

pub fn diagnostic(args: std::fmt::Arguments<'_>) {
    if let Ok(_guard) = TRANSMIT.lock() {
        eprintln!("{args}");
    }
}

fn handle_provision_command(
    storage: &SharedStorage,
    command: Result<WifiCredentials, ProvisionError>,
) -> Result<(), ProvisionError> {
    let credentials = command?;
    let mut guard = storage.lock().map_err(|_| ProvisionError::StorageFailure)?;
    let store = guard.as_mut().ok_or(ProvisionError::StorageFailure)?;
    store
        .save_wifi_credentials(&credentials)
        .map_err(|_| ProvisionError::StorageFailure)
}

pub fn start(storage: SharedStorage, generation: Arc<AtomicU32>) -> Result<(), String> {
    let port = sys::uart_port_t_UART_NUM_0;
    // UART0 is already configured by the console; the RX driver does not echo input.
    let result = unsafe { sys::uart_driver_install(port, 2048, 0, 0, ptr::null_mut(), 0) };
    if result != sys::ESP_OK {
        return Err(format!("UART driver initialization failed: {result}"));
    }
    let task = std::thread::Builder::new()
        .name("usb-wifi".into())
        .stack_size(6144)
        .spawn(move || {
            let started = Instant::now();
            let mut receiver = WifiLineReceiver::default();
            let mut bytes = [0u8; 128];
            loop {
                let count = unsafe {
                    sys::uart_read_bytes(port, bytes.as_mut_ptr().cast(), bytes.len() as u32, 10)
                };
                if count < 0 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                }
                if count == 0 {
                    if let Some(error) = receiver.expire(started.elapsed()) {
                        respond(port, Some(error));
                    }
                    continue;
                }
                for &byte in &bytes[..count as usize] {
                    if let Some(command) = receiver.push(byte, started.elapsed()) {
                        let result = handle_provision_command(&storage, command);
                        if result.is_ok() {
                            generation.fetch_add(1, Ordering::Release);
                        }
                        respond(port, result.err());
                    }
                }
                bytes.fill(0);
            }
        });
    if let Err(error) = task {
        unsafe { sys::uart_driver_delete(port) };
        return Err(error.to_string());
    }
    Ok(())
}

fn respond(port: sys::uart_port_t, error: Option<ProvisionError>) {
    let response = response_line(error);
    let Ok(_guard) = TRANSMIT.lock() else {
        return;
    };
    let written = unsafe { sys::uart_write_bytes(port, response.as_ptr().cast(), response.len()) };
    let drained = unsafe { sys::uart_wait_tx_done(port, 50) };
    drop(_guard);
    if written != response.len() as i32 || drained != sys::ESP_OK {
        diagnostic!("UART response write failed");
    }
}
