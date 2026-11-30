macro_rules! diagnostic {
    ($($args:tt)*) => {
        crate::usb_uart::diagnostic(format_args!($($args)*))
    };
}

mod display;
mod health;
mod network;
mod ota;
mod runtime;
mod storage;
mod time_sync;
mod usb_uart;
mod web;

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::netif::NetifStack;
use esp_idf_sys as sys;
use std::sync::{Arc, Mutex};

fn main() {
    sys::link_patches();
    // Vendor networking logs can contain SSIDs; protocol responses use UART directly.
    unsafe { sys::esp_log_level_set(c"*".as_ptr(), sys::esp_log_level_t_ESP_LOG_NONE) };
    if let Err(error) = time_sync::set_timezone(clock_core::config::DEFAULT_TIMEZONE) {
        diagnostic!("Timezone initialization failed: {error}");
    }
    let storage = Arc::new(Mutex::new(match storage::Storage::open() {
        Ok(storage) => Some(storage),
        Err(error) => {
            diagnostic!("NVS initialization failed: {error}");
            None
        }
    }));
    let (retained, retention_writer) = time_sync::retained_source();
    let image = health::image_state();
    let app = Arc::new(Mutex::new(runtime::Runtime::new(
        storage.clone(),
        retained,
        image,
    )));
    if let Err(error) = display::start(app.clone(), retention_writer) {
        diagnostic!("Display task failed: {error}");
    }
    let generation = app.lock().unwrap().wifi_generation.clone();
    if let Err(error) = usb_uart::start(storage.clone(), generation.clone()) {
        diagnostic!("UART task failed: {error}");
    }

    if let Err(error) = NetifStack::initialize() {
        diagnostic!("Network stack failed: {error}");
    }
    let server = match web::start(app.clone()) {
        Ok(server) => {
            if let Ok(mut app) = app.lock() {
                app.http_started = true;
            }
            Some(server)
        }
        Err(error) => {
            diagnostic!("HTTP server failed: {error}");
            None
        }
    };
    let _server = server;
    let _sntp = match time_sync::start(app.lock().unwrap().ntp_events.clone()) {
        Ok(service) => Some(service),
        Err(error) => {
            diagnostic!("SNTP failed: {error}");
            None
        }
    };
    match (Peripherals::take(), EspSystemEventLoop::take()) {
        (Ok(peripherals), Ok(event_loop)) => {
            if let Err(error) = network::start(
                peripherals.modem,
                event_loop,
                app.clone(),
                storage,
                generation,
            ) {
                diagnostic!("Network task failed: {error}");
            }
        }
        _ => diagnostic!("Network initialization failed"),
    }
    health::supervise(app);
}
