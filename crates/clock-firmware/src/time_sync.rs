use clock_core::fault::{ResetReason, TimeSource};
use clock_core::retention::RetainedTime;
use esp_idf_svc::sntp::{EspSntp, SntpConf};
use esp_idf_sys as sys;
use std::ffi::CString;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[unsafe(link_section = ".rtc_noinit")]
static mut RETAINED: RetainedTime = RetainedTime::EMPTY;
static TZ_LOCK: Mutex<()> = Mutex::new(());

pub struct RetainedSource {
    pub source: TimeSource,
    pub ntp_age: Option<Duration>,
    pub ntp_rtc_us: Option<u64>,
}

pub struct RetentionWriter(());

impl RetentionWriter {
    pub fn retain(&mut self, ntp_rtc_us: Option<u64>) {
        let record = RetainedTime::new(rtc_us(), utc(), ntp_rtc_us);
        unsafe { std::ptr::write_volatile(&raw mut RETAINED, record) };
    }
}

unsafe extern "C" {
    fn esp_rtc_get_time_us() -> u64;
}

pub fn utc() -> i64 {
    unsafe { sys::time(std::ptr::null_mut()) }
}

pub fn rtc_us() -> u64 {
    unsafe { esp_rtc_get_time_us() }
}

pub fn retained_source() -> (RetainedSource, RetentionWriter) {
    let reason = unsafe { sys::esp_reset_reason() };
    let source = if matches!(
        reason,
        sys::esp_reset_reason_t_ESP_RST_SW
            | sys::esp_reset_reason_t_ESP_RST_TASK_WDT
            | sys::esp_reset_reason_t_ESP_RST_INT_WDT
            | sys::esp_reset_reason_t_ESP_RST_PANIC
    ) {
        let retained = unsafe { std::ptr::read_volatile(&raw const RETAINED) };
        match retained.recover(ResetReason::QualifiedWarmReset, rtc_us(), utc()) {
            Some(ntp_age) => RetainedSource {
                source: TimeSource::RetainedRtcHrt,
                ntp_age,
                ntp_rtc_us: (retained.ntp_rtc_us != 0).then_some(retained.ntp_rtc_us),
            },
            None => RetainedSource {
                source: TimeSource::Unknown,
                ntp_age: None,
                ntp_rtc_us: None,
            },
        }
    } else {
        RetainedSource {
            source: TimeSource::Unknown,
            ntp_age: None,
            ntp_rtc_us: None,
        }
    };
    (source, RetentionWriter(()))
}

pub fn set_timezone(timezone: &str) -> Result<(), String> {
    let timezone = CString::new(timezone).map_err(|_| "invalid timezone")?;
    let _guard = TZ_LOCK.lock().map_err(|_| "timezone unavailable")?;
    if unsafe { sys::setenv(c"TZ".as_ptr(), timezone.as_ptr(), 1) } != 0 {
        return Err("could not set timezone".into());
    }
    unsafe { sys::tzset() };
    Ok(())
}

pub fn local_time(timestamp: i64) -> Option<(u8, u8)> {
    let _guard = TZ_LOCK.lock().ok()?;
    let mut local = sys::tm::default();
    if unsafe { sys::localtime_r(&timestamp, &mut local) }.is_null()
        || !(0..24).contains(&local.tm_hour)
        || !(0..60).contains(&local.tm_min)
    {
        return None;
    }
    Some((local.tm_hour as u8, local.tm_min as u8))
}

pub fn start(successes: Arc<AtomicU32>) -> Result<EspSntp<'static>, String> {
    EspSntp::new_with_callback(&SntpConf::default(), move |_| {
        successes.fetch_add(1, Ordering::Release);
    })
    .map_err(|error| error.to_string())
}
