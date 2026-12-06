use crate::health::ImageState;
use crate::storage::Storage;
use crate::time_sync::{self, RetainedSource};
use clock_core::config::{Config, LastLiveState, ValidatedConfig, DEFAULT_TIMEZONE};
use clock_core::device_state::{BlobStore, DeviceState, LiveCommand, PresetCommand};
use clock_core::fault::{FaultStatus, FaultTracker, TimeSource};
use clock_core::health::BootHealthState;
use clock_core::mapping::{MappingTest, MappingUpdate, TestCommand};
use clock_core::schedule::Selection;
use clock_core::time::{mountain_from_utc, next_mountain_boundary};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Shared = Arc<Mutex<Runtime>>;
pub type SharedStorage = Arc<Mutex<Option<Storage>>>;

pub struct Runtime {
    pub storage: SharedStorage,
    pub state: DeviceState,
    pub driver_error: Option<String>,
    pub wifi_connected: bool,
    pub wifi_ip: Option<String>,
    pub wifi_rssi: Option<i8>,
    pub mdns_hostname: Option<String>,
    pub wifi_since: Instant,
    pub http_started: bool,
    pub partition: Option<String>,
    pub pending_verify: bool,
    pub ota_state_known: bool,
    pub confirmed: bool,
    pub boot_health: BootHealthState,
    pub source: TimeSource,
    pub ntp_rtc_us: Option<u64>,
    pub ntp_events: Arc<AtomicU32>,
    pub wifi_generation: Arc<AtomicU32>,
    pub heartbeat: Arc<AtomicU32>,
    pub boot: Instant,
    pub faults: FaultTracker,
    pub mapping_test: MappingTest,
    seen_ntp: u32,
}

impl Runtime {
    pub fn new(storage: SharedStorage, retained: RetainedSource, image: ImageState) -> Self {
        let state = match storage.lock() {
            Ok(guard) => DeviceState::load(guard.as_ref().map(|s| s as &dyn BlobStore)),
            Err(_) => DeviceState::load(None),
        };
        Self {
            storage,
            state,
            driver_error: None,
            wifi_connected: false,
            wifi_ip: None,
            wifi_rssi: None,
            mdns_hostname: None,
            wifi_since: Instant::now(),
            http_started: false,
            partition: image.partition,
            pending_verify: image.pending_verify,
            ota_state_known: image.ota_state_known,
            confirmed: image.confirmed,
            boot_health: BootHealthState::Checking,
            source: retained.source,
            ntp_rtc_us: retained.ntp_rtc_us,
            ntp_events: Arc::new(AtomicU32::new(0)),
            wifi_generation: Arc::new(AtomicU32::new(0)),
            heartbeat: Arc::new(AtomicU32::new(0)),
            boot: Instant::now(),
            faults: FaultTracker::new(Duration::ZERO, false, retained.source, retained.ntp_age),
            mapping_test: MappingTest::default(),
            seen_ntp: 0,
        }
    }

    pub fn writes_allowed(&self) -> bool {
        self.ota_state_known && !self.pending_verify
    }

    pub fn tick(&mut self) -> FaultStatus {
        let now = self.boot.elapsed();
        let events = self.ntp_events.load(Ordering::Acquire);
        if events != self.seen_ntp {
            self.seen_ntp = events;
            self.source = TimeSource::Ntp;
            self.ntp_rtc_us = Some(time_sync::rtc_us());
            self.faults.ntp_success(now);
        }
        self.faults.update(now, self.wifi_connected, self.source);
        let timestamp = self.source.trustworthy().then(time_sync::utc);
        self.state.update_time(timestamp);
        self.faults.status(now)
    }

    pub fn due_live_state(&self) -> Option<(Arc<ValidatedConfig>, LastLiveState, u64)> {
        self.state.due_live_state(
            self.boot.elapsed(),
            self.writes_allowed() && !self.mapping_test.paused(),
        )
    }

    pub fn finish_live_write(&mut self, state: &LastLiveState, epoch: u64, success: bool) {
        self.state
            .finish_live_write(state, epoch, self.boot.elapsed(), success);
    }

    pub fn set_wifi(&mut self, connected: bool, ip: Option<String>, rssi: Option<i8>) {
        if self.wifi_connected != connected {
            self.wifi_since = Instant::now();
        }
        self.wifi_connected = connected;
        self.wifi_ip = ip;
        self.wifi_rssi = rssi;
    }

    pub fn config(&self) -> Option<&Config> {
        self.state.config()
    }

    pub fn validated_config(&self) -> Option<&Arc<ValidatedConfig>> {
        self.state.validated_config()
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.state.selection()
    }

    pub fn local_time_for(&self, utc: i64) -> Option<(u8, u8)> {
        let timezone = self
            .config()
            .map_or(DEFAULT_TIMEZONE, |c| c.timezone.as_str());
        if timezone == DEFAULT_TIMEZONE {
            mountain_from_utc(utc).map(|local| (local.hour, local.minute))
        } else {
            time_sync::local_time(utc)
        }
    }

    pub fn replace_config(&mut self, config: Config) -> Result<(), String> {
        self.require_clock_mode()?;
        let utc = self.source.trustworthy().then(time_sync::utc);
        let allowed = self.writes_allowed();
        let mut guard = self.storage.lock().map_err(|_| "NVS unavailable")?;
        let store = guard.as_mut().ok_or("NVS unavailable")?;
        self.state.replace_config(store, config, utc, allowed)?;
        self.driver_error = None;
        Ok(())
    }

    pub fn live(&mut self, command: LiveCommand) -> Result<(), String> {
        self.require_clock_mode()?;
        let now = self.boot.elapsed();
        let allowed = self.writes_allowed();
        if matches!(command, LiveCommand::SaveToPreset { .. }) {
            let mut guard = self.storage.lock().map_err(|_| "NVS unavailable")?;
            let store = guard.as_mut().map(|s| s as &mut dyn BlobStore);
            self.state.apply_live(store, command, now, allowed)
        } else {
            self.state.apply_live(None, command, now, allowed)
        }
    }

    pub fn preset(&mut self, command: PresetCommand) -> Result<(), String> {
        self.require_clock_mode()?;
        let now = self.boot.elapsed();
        let allowed = self.writes_allowed();
        let mut guard = self.storage.lock().map_err(|_| "NVS unavailable")?;
        let store = guard.as_mut().ok_or("NVS unavailable")?;
        self.state.apply_preset(store, command, now, allowed)
    }

    pub fn require_clock_mode(&self) -> Result<(), String> {
        if self.mapping_test.paused() {
            return Err("exit mapping mode before changing settings".into());
        }
        Ok(())
    }

    pub fn save_mapping(&mut self, update: MappingUpdate) -> Result<(), String> {
        let current = self.validated_config().ok_or("no valid configuration")?;
        let candidate = update.candidate(current)?;
        self.replace_config(candidate)
    }

    pub fn test_mapping(&mut self, command: TestCommand) -> Result<Value, String> {
        if !self.writes_allowed() {
            return Err("mapping tests unavailable during candidate verification".into());
        }
        if matches!(
            command,
            TestCommand::Start { .. } | TestCommand::Renew { .. }
        ) && (self.driver_error.is_some() || self.state.config_error().is_some())
        {
            return Err("resolve the display error before testing the mapping".into());
        }
        let config = self
            .validated_config()
            .cloned()
            .ok_or("no valid calibrated configuration")?;
        self.mapping_test
            .apply(command, &config, self.boot.elapsed())?;
        let now = self.boot.elapsed();
        Ok(json!({
            "ok": true,
            "elapsed_ms": self.mapping_test.elapsed(now).as_millis() as u64,
            "remaining_ms": self.mapping_test.remaining(now).as_millis() as u64
        }))
    }

    pub fn status(&mut self) -> Value {
        let faults = self.faults.status(self.boot.elapsed());
        let now = self.source.trustworthy().then(time_sync::utc);
        let selection = self.state.selection();
        let config = self.state.config();
        let source = match self.source {
            TimeSource::Unknown => "untrustworthy",
            TimeSource::Ntp => "ntp",
            TimeSource::RetainedRtcHrt => "retained",
            TimeSource::ExternalRtc => "external_rtc",
        };
        json!({
            "hostname": config.map_or("esp-clock", |c| c.hostname.as_str()),
            "config_epoch": self.state.config_epoch(),
            "mapping_test": {"paused": self.mapping_test.paused(),
                             "remaining_ms": self.mapping_test.remaining(self.boot.elapsed()).as_millis() as u64},
            "utc": now,
            "local_time": now.and_then(|utc| self.local_time_for(utc)).map(|(h,m)| format!("{h:02}:{m:02}")),
            "time_source": source,
            "last_ntp_age_seconds": faults.last_ntp_age.map(|d| d.as_secs()),
            "ntp_succeeded": faults.ntp_succeeded,
            "wifi": {"connected": self.wifi_connected, "ip": self.wifi_ip, "rssi": self.wifi_rssi, "mdns_hostname": self.mdns_hostname,
                     "disconnected_seconds": (!self.wifi_connected).then(|| self.wifi_since.elapsed().as_secs())},
            "faults": {"wifi_disconnected": faults.wifi_disconnected,
                       "untrustworthy_time": faults.untrustworthy_time, "stale_ntp": faults.stale_ntp},
            "display": {"configured": config.is_some(), "error": self.state.config_error(),
                         "driver_error": self.driver_error},
            "active_preset": selection.and_then(|s| s.active_preset.as_deref()),
            "brightness": selection.map(|s| s.brightness),
            "animation": selection.map(|s| &s.animation),
            "schedule": {"rule_count": config.map_or(0, |c| c.schedule.len()),
                         "override": self.state.override_boundary().is_some(),
                         "next_boundary_utc": config.and_then(|c| now.and_then(|n| next_mountain_boundary(&c.schedule,n)))},
            "firmware": {"version": env!("CARGO_PKG_VERSION"), "partition": self.partition,
                         "ota_state_known": self.ota_state_known, "pending_verify": self.pending_verify,
                         "confirmed": self.confirmed, "boot_health": self.boot_health.as_str()}
        })
    }
}
