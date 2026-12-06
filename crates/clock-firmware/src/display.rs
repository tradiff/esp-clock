use crate::runtime::{Shared, SharedStorage};
use crate::time_sync::{self, RetentionWriter};
use clock_core::config::{
    Color, ColorOrder, LastLiveState, Strip, ValidatedConfig, DEFAULT_TIMEZONE,
};
use clock_core::device_state::save_live_state;
use clock_core::render::DisplayRenderer;
use clock_core::schedule::Selection;
use esp_idf_sys as sys;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Driver {
    handle: sys::led_strip_handle_t,
    strip: Strip,
    last_frame: Vec<Color>,
}

impl Driver {
    fn new(strip: &Strip) -> Result<Self, i32> {
        let positions = match strip.color_order {
            ColorOrder::Rgb => (0, 1, 2),
            ColorOrder::Rbg => (0, 2, 1),
            ColorOrder::Grb => (1, 0, 2),
            ColorOrder::Gbr => (2, 0, 1),
            ColorOrder::Brg => (1, 2, 0),
            ColorOrder::Bgr => (2, 1, 0),
        };
        let format = sys::led_color_component_format_t_format_layout {
            _bitfield_align_1: [],
            _bitfield_1: sys::led_color_component_format_t_format_layout::new_bitfield_1(
                positions.0,
                positions.1,
                positions.2,
                3,
                0,
                1,
                3,
            ),
        };
        let config = sys::led_strip_config_t {
            strip_gpio_num: i32::from(strip.data_pin),
            max_leds: u32::from(strip.pixel_count),
            led_model: sys::led_model_t_LED_MODEL_WS2812,
            color_component_format: sys::led_color_component_format_t { format },
            ..Default::default()
        };
        let mut spi = sys::led_strip_spi_config_t {
            spi_bus: sys::spi_host_device_t_SPI2_HOST,
            clk_src: sys::soc_periph_spi_clk_src_t_SPI_CLK_SRC_DEFAULT,
            ..Default::default()
        };
        spi.flags.set_with_dma(1);
        let mut handle = ptr::null_mut();
        let result = unsafe { sys::led_strip_new_spi_device(&config, &spi, &mut handle) };
        if result != sys::ESP_OK || handle.is_null() {
            return Err(if result == sys::ESP_OK {
                sys::ESP_FAIL
            } else {
                result
            });
        }
        let mut driver = Self {
            handle,
            strip: strip.clone(),
            last_frame: Vec::new(),
        };
        let result = unsafe { sys::led_strip_clear(driver.handle) };
        if result != sys::ESP_OK {
            let _ = driver.shutdown();
            return Err(result);
        }
        Ok(driver)
    }

    fn write_frame(&mut self, frame: &[Color]) -> Result<(), i32> {
        if frame == self.last_frame {
            return Ok(());
        }
        for (index, color) in frame.iter().enumerate() {
            let result = unsafe {
                sys::led_strip_set_pixel(
                    self.handle,
                    index as u32,
                    color.r.into(),
                    color.g.into(),
                    color.b.into(),
                )
            };
            if result != sys::ESP_OK {
                return Err(result);
            }
        }
        let result = unsafe { sys::led_strip_refresh(self.handle) };
        if result != sys::ESP_OK {
            return Err(result);
        }
        self.last_frame.clear();
        self.last_frame.extend_from_slice(frame);
        Ok(())
    }

    fn shutdown(&mut self) -> Result<(), i32> {
        if !self.handle.is_null() {
            // A failed refresh can leave the last frame latched; clearing is best effort.
            let clear = unsafe { sys::led_strip_clear(self.handle) };
            let delete = unsafe { sys::led_strip_del(self.handle) };
            self.handle = ptr::null_mut();
            if clear != sys::ESP_OK {
                return Err(clear);
            }
            if delete != sys::ESP_OK {
                return Err(delete);
            }
        }
        Ok(())
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

struct DesiredDisplay {
    config: Arc<ValidatedConfig>,
    local: Option<(u8, u8)>,
    selection: Option<Selection>,
    fault: bool,
    test_frame: Option<Arc<Vec<Color>>>,
}

struct Snapshot {
    storage: SharedStorage,
    due: Option<(Arc<ValidatedConfig>, LastLiveState, u64)>,
    desired: Option<DesiredDisplay>,
    can_init: bool,
    epoch: u64,
}

fn take_snapshot(
    shared: &Shared,
    retention: &mut RetentionWriter,
    retained_at: &mut Instant,
    timezone: &mut String,
) -> Option<Snapshot> {
    let mut app = shared.lock().ok()?;
    let faults = app.tick();
    if app.source.trustworthy() && retained_at.elapsed() >= Duration::from_secs(1) {
        retention.retain(app.ntp_rtc_us);
        *retained_at = Instant::now();
    }
    let due = app.due_live_state();
    let now = app.boot.elapsed();
    let desired = if let Some((config, frame)) = app.mapping_test.frame(now) {
        Some(DesiredDisplay {
            config,
            local: None,
            selection: None,
            fault: false,
            test_frame: Some(frame),
        })
    } else if app.state.config_error().is_none() {
        app.validated_config().cloned().and_then(|config| {
            if *timezone != config.timezone {
                match time_sync::set_timezone(&config.timezone) {
                    Ok(()) => timezone.clone_from(&config.timezone),
                    Err(error) => {
                        app.state.set_config_error(error);
                        return None;
                    }
                }
            }
            let local = app
                .source
                .trustworthy()
                .then(time_sync::utc)
                .and_then(|utc| app.local_time_for(utc));
            let selection = app.selection().cloned();
            Some(DesiredDisplay {
                config,
                local,
                selection,
                fault: faults.has_active_fault(),
                test_frame: None,
            })
        })
    } else {
        None
    };
    Some(Snapshot {
        storage: app.storage.clone(),
        due,
        desired,
        can_init: app.driver_error.is_none(),
        epoch: app.state.config_epoch(),
    })
}

fn flush_due_live_state(
    shared: &Shared,
    storage: &SharedStorage,
    config: &ValidatedConfig,
    state: &LastLiveState,
    write_epoch: u64,
) {
    let Ok(app) = shared.lock() else {
        return;
    };
    if app.state.config_epoch() != write_epoch || !app.writes_allowed() || app.mapping_test.paused()
    {
        return;
    }
    let Ok(mut guard) = storage.lock() else {
        return;
    };
    drop(app);
    let success = guard
        .as_mut()
        .is_some_and(|store| save_live_state(store, config.config(), state).is_ok());
    drop(guard);
    if let Ok(mut app) = shared.lock() {
        app.finish_live_write(state, write_epoch, success);
    }
}

fn refresh_driver(
    driver: &mut Option<Driver>,
    renderer: &mut DisplayRenderer,
    desired: Option<&DesiredDisplay>,
    can_init: bool,
    epoch: u64,
    dt_ms: u32,
) -> Option<String> {
    let mut error = None;
    if driver
        .as_ref()
        .is_some_and(|active| desired.is_none_or(|target| active.strip != target.config.strip))
    {
        renderer.reset();
        if let Some(mut old) = driver.take() {
            if let Err(code) = old.shutdown() {
                error = Some(format!("pixel teardown failed: {code}"));
            }
        }
    }
    let desired = desired?;
    if driver.is_none() && can_init && error.is_none() {
        match Driver::new(&desired.config.strip) {
            Ok(created) => {
                *driver = Some(created);
                renderer.reset();
            }
            Err(code) => error = Some(format!("pixel initialization failed: {code}")),
        }
    }
    if let Some(active) = driver.as_mut() {
        let frame = if let Some(frame) = &desired.test_frame {
            renderer.reset();
            Some(frame.as_slice())
        } else {
            renderer.next_frame(
                &desired.config,
                epoch,
                desired.local,
                desired.selection.as_ref(),
                dt_ms,
                desired.fault,
            )
        };
        if let Some(frame) = frame {
            if let Err(code) = active.write_frame(frame) {
                renderer.reset();
                if let Some(mut failed) = driver.take() {
                    let _ = failed.shutdown();
                }
                error = Some(format!("pixel refresh failed: {code}"));
            } else if desired.test_frame.is_none() {
                renderer.commit();
            }
        }
    }
    error
}

pub fn start(shared: Shared, mut retention: RetentionWriter) -> Result<(), String> {
    std::thread::Builder::new()
        .name("display-owner".into())
        .stack_size(12 * 1024)
        .spawn(move || {
            let watchdog = unsafe { sys::esp_task_wdt_add(ptr::null_mut()) };
            if watchdog != sys::ESP_OK {
                if let Ok(mut app) = shared.lock() {
                    app.driver_error = Some(format!("watchdog enrollment failed: {watchdog}"));
                }
                return;
            }
            let mut driver: Option<Driver> = None;
            let mut renderer = DisplayRenderer::default();
            let mut last_frame = Instant::now();
            let mut retained_at = Instant::now();
            let mut timezone = String::from(DEFAULT_TIMEZONE);
            loop {
                let frame_start = Instant::now();
                let dt_ms = frame_start
                    .saturating_duration_since(last_frame)
                    .as_millis()
                    .min(250) as u32;
                last_frame = frame_start;
                if let Some(snapshot) =
                    take_snapshot(&shared, &mut retention, &mut retained_at, &mut timezone)
                {
                    if let Some((config, state, write_epoch)) = snapshot.due {
                        flush_due_live_state(
                            &shared,
                            &snapshot.storage,
                            &config,
                            &state,
                            write_epoch,
                        );
                    }
                    let error = refresh_driver(
                        &mut driver,
                        &mut renderer,
                        snapshot.desired.as_ref(),
                        snapshot.can_init,
                        snapshot.epoch,
                        dt_ms,
                    );
                    if let Ok(mut app) = shared.lock() {
                        if app.state.config_epoch() == snapshot.epoch {
                            if let Some(error) = error {
                                app.driver_error = Some(error);
                            }
                        }
                        app.heartbeat.fetch_add(1, Ordering::Release);
                    }
                }
                if unsafe { sys::esp_task_wdt_reset() } != sys::ESP_OK {
                    break;
                }
                let sleep_for = Duration::from_millis(40).saturating_sub(frame_start.elapsed());
                if !sleep_for.is_zero() {
                    std::thread::sleep(sleep_for);
                }
            }
            unsafe { sys::esp_task_wdt_delete(ptr::null_mut()) };
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}
