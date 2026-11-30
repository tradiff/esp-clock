use crate::runtime::{Shared, SharedStorage};
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::mdns::EspMdns;
use esp_idf_svc::wifi::EspWifi;
use esp_idf_sys as sys;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn hostname(value: &str) -> &str {
    let label = value.strip_suffix(".local").unwrap_or(value);
    if label.is_empty()
        || label.len() > 63
        || label.starts_with('-')
        || label.ends_with('-')
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        "esp-clock"
    } else {
        label
    }
}

pub fn start(
    modem: Modem<'static>,
    event_loop: EspSystemEventLoop,
    shared: Shared,
    storage: SharedStorage,
    wifi_generation: Arc<AtomicU32>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("network".into())
        .stack_size(10 * 1024)
        .spawn(move || {
            if let Err(error) = run(modem, event_loop, shared, storage, wifi_generation) {
                diagnostic!("Network initialization failed: {error}");
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn run(
    modem: Modem<'static>,
    event_loop: EspSystemEventLoop,
    shared: Shared,
    storage: SharedStorage,
    wifi_generation: Arc<AtomicU32>,
) -> Result<(), String> {
    let mut wifi = EspWifi::new(modem, event_loop, None).map_err(|e| e.to_string())?;
    let result = unsafe { sys::esp_wifi_set_storage(sys::wifi_storage_t_WIFI_STORAGE_RAM) };
    if result != sys::ESP_OK {
        return Err(format!("WiFi RAM storage failed: {result}"));
    }
    let mut mdns: Option<EspMdns> = None;
    let mut current_hostname = String::new();
    let mut advertised_mdns: Option<String> = None;
    let mut mdns_retry = Instant::now();
    let mut seen = u32::MAX;
    let mut configured = false;
    let mut backoff = 2u64;
    let mut next_attempt = Instant::now();
    let mut reload_at: Option<Instant> = None;
    let mut last_ip: Option<(Ipv4Addr, String)> = None;
    loop {
        let generation = wifi_generation.load(Ordering::Acquire);
        let desired_name = match shared.lock() {
            Ok(app) => hostname(app.config().map_or("esp-clock", |c| &c.hostname)).to_owned(),
            Err(_) => return Err("runtime lock unavailable".into()),
        };
        let mut mdns_changed = false;
        if mdns.is_none() && Instant::now() >= mdns_retry {
            let service = EspMdns::take().and_then(|mut service| {
                service.set_hostname(&desired_name)?;
                service.add_service(None, "_http", "_tcp", 80, &[])?;
                Ok(service)
            });
            match service {
                Ok(service) => {
                    current_hostname.clone_from(&desired_name);
                    advertised_mdns = Some(format!("{current_hostname}.local"));
                    mdns = Some(service);
                    mdns_changed = true;
                }
                Err(error) => {
                    diagnostic!("mDNS initialization failed: {error}");
                    mdns_retry = Instant::now() + Duration::from_secs(60);
                }
            }
        }
        if let Some(service) = mdns.as_mut() {
            if desired_name != current_hostname && service.set_hostname(&desired_name).is_ok() {
                current_hostname.clone_from(&desired_name);
                advertised_mdns = Some(format!("{current_hostname}.local"));
                mdns_changed = true;
            }
        }
        let changed = generation != seen;
        if changed || reload_at.is_some_and(|at| Instant::now() >= at) {
            if changed {
                backoff = 2;
            }
            seen = generation;
            reload_at = None;
            let credentials = match storage.lock() {
                Ok(store) => store.as_ref().map(|s| s.wifi_credentials()),
                Err(_) => None,
            };
            let _ = wifi.disconnect();
            let _ = wifi.stop();
            configured = false;
            if let Some(Ok(Some(credentials))) = credentials {
                let mut station = sys::wifi_sta_config_t {
                    scan_method: sys::wifi_scan_method_t_WIFI_ALL_CHANNEL_SCAN,
                    sort_method: sys::wifi_sort_method_t_WIFI_CONNECT_AP_BY_SIGNAL,
                    threshold: sys::wifi_scan_threshold_t {
                        rssi: -127,
                        authmode: if credentials.password().is_empty() {
                            sys::wifi_auth_mode_t_WIFI_AUTH_OPEN
                        } else {
                            sys::wifi_auth_mode_t_WIFI_AUTH_WPA2_PSK
                        },
                        ..Default::default()
                    },
                    pmf_cfg: sys::wifi_pmf_config_t {
                        capable: true,
                        required: false,
                    },
                    ..Default::default()
                };
                station.ssid[..credentials.ssid().len()]
                    .copy_from_slice(credentials.ssid().as_bytes());
                station.password[..credentials.password().len()]
                    .copy_from_slice(credentials.password().as_bytes());
                let mut config = sys::wifi_config_t { sta: station };
                // Avoid the service wrapper's debug formatting of credential-bearing configuration.
                let result = unsafe { sys::esp_wifi_set_mode(sys::wifi_mode_t_WIFI_MODE_STA) };
                let result = if result == sys::ESP_OK {
                    unsafe {
                        sys::esp_wifi_set_config(sys::wifi_interface_t_WIFI_IF_STA, &mut config)
                    }
                } else {
                    result
                };
                if result == sys::ESP_OK && wifi.start().is_ok() {
                    configured = true;
                } else {
                    diagnostic!("WiFi configuration failed: {result}");
                    reload_at = Some(Instant::now() + Duration::from_secs(backoff));
                    backoff = (backoff * 2).min(60);
                }
            } else if matches!(credentials, Some(Err(_)) | None) {
                reload_at = Some(Instant::now() + Duration::from_secs(backoff));
                backoff = (backoff * 2).min(60);
            }
            next_attempt = Instant::now();
        }
        let connected = wifi.is_up().unwrap_or(false);
        if configured
            && !connected
            && !wifi.is_connected().unwrap_or(false)
            && Instant::now() >= next_attempt
        {
            let _ = wifi.connect();
            next_attempt = Instant::now() + Duration::from_secs(backoff);
            backoff = (backoff * 2).min(60);
        } else if connected {
            backoff = 2;
        }
        let ip_addr = connected
            .then(|| wifi.sta_netif().get_ip_info().ok().map(|i| i.ip))
            .flatten();
        let ip = match ip_addr {
            Some(addr) => {
                if last_ip.as_ref().is_none_or(|(cached, _)| *cached != addr) {
                    last_ip = Some((addr, addr.to_string()));
                }
                last_ip.as_ref().map(|(_, text)| text.clone())
            }
            None => {
                last_ip = None;
                None
            }
        };
        let rssi = if connected {
            let mut record = sys::wifi_ap_record_t::default();
            (unsafe { sys::esp_wifi_sta_get_ap_info(&mut record) } == sys::ESP_OK)
                .then_some(record.rssi)
        } else {
            None
        };
        if let Ok(mut app) = shared.lock() {
            app.set_wifi(connected, ip, rssi);
            if mdns_changed {
                app.mdns_hostname.clone_from(&advertised_mdns);
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
