use chrono::NaiveDate;
use clock_core::animation::AnimationConfig;
use clock_core::config::{Color, Config, Preset, ScheduleRule};
use clock_core::device_state::{
    save_live_state, BlobError, BlobKey, BlobStore, DeviceState, LiveCommand, PresetCommand,
};
use clock_core::health::{BootHealth, HealthAction, HealthSample, BOOT_WINDOW};
use clock_core::profiles;
use clock_core::render::DisplayRenderer;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Default)]
struct FakeStore {
    blobs: HashMap<u8, Vec<u8>>,
    fail_write: Option<BlobKey>,
    fail_read: Option<BlobKey>,
}

impl FakeStore {
    fn key(key: BlobKey) -> u8 {
        match key {
            BlobKey::DisplayConfig => 1,
            BlobKey::LastLiveState => 2,
        }
    }
}

impl BlobStore for FakeStore {
    fn read(&self, key: BlobKey, limit: usize) -> Result<Option<Vec<u8>>, BlobError> {
        if self.fail_read == Some(key) {
            return Err(BlobError::Io(-1));
        }
        let Some(bytes) = self.blobs.get(&Self::key(key)) else {
            return Ok(None);
        };
        if bytes.len() > limit {
            return Err(BlobError::TooLarge);
        }
        Ok(Some(bytes.clone()))
    }

    fn write(&mut self, key: BlobKey, bytes: &[u8]) -> Result<(), BlobError> {
        if self.fail_write == Some(key) {
            return Err(BlobError::Io(-2));
        }
        self.blobs.insert(Self::key(key), bytes.to_vec());
        Ok(())
    }

    fn erase(&mut self, key: BlobKey) -> Result<(), BlobError> {
        self.blobs.remove(&Self::key(key));
        Ok(())
    }
}

fn color(r: u8, g: u8, b: u8) -> AnimationConfig {
    AnimationConfig::solid(Color::new(r, g, b))
}

fn config() -> Config {
    let mut cfg = profiles::bedroom();
    cfg.calibration_confirmed = true;
    cfg.calibrated_ceiling = 100;
    cfg.presets = vec![
        Preset {
            name: "Day".into(),
            brightness: 50,
            animation: color(255, 255, 255),
        },
        Preset {
            name: "Night".into(),
            brightness: 10,
            animation: color(255, 0, 0),
        },
    ];
    cfg
}

fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, min, 0)
        .unwrap()
        .and_utc()
        .timestamp()
}

fn mst(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    utc(y, m, d, h, min) + 7 * 3600
}

#[test]
fn live_and_saved_brightness_use_one_to_one_hundred() {
    let mut store = FakeStore::default();
    let mut state = DeviceState::load(Some(&store));
    let mut cfg = config();
    cfg.minimum_brightness = 20;
    cfg.calibrated_ceiling = 80;
    let now = utc(2026, 1, 15, 20, 0);
    state.replace_config(&mut store, cfg, Some(now), true).unwrap();

    state.apply_live(
        None,
        LiveCommand::AdHoc { brightness: 1, animation: color(255, 0, 0) },
        Duration::from_secs(1),
        true,
    ).unwrap();
    assert_eq!(state.selection().unwrap().brightness, 1);
    for invalid in [0, 101, 255] {
        assert!(state.apply_live(
            None,
            LiveCommand::AdHoc { brightness: invalid, animation: color(255, 0, 0) },
            Duration::from_secs(2),
            true,
        ).is_err());
        assert_eq!(state.selection().unwrap().brightness, 1);
    }
    state.apply_live(
        Some(&mut store),
        LiveCommand::SaveToPreset { name: "Low".into(), overwrite: false },
        Duration::from_secs(3),
        true,
    ).unwrap();
    let mut rebooted = DeviceState::load(Some(&store));
    rebooted.update_time(Some(now));
    assert_eq!(rebooted.config().unwrap().preset("Low").unwrap().brightness, 1);
    assert_eq!(rebooted.selection().unwrap().brightness, 1);
}

#[test]
fn interrupted_rename_and_failed_config_write_preserve_recoverable_state() {
    let mut store = FakeStore::default();
    let mut state = DeviceState::load(Some(&store));
    let now = utc(2026, 1, 15, 20, 0);
    state
        .replace_config(&mut store, config(), Some(now), true)
        .unwrap();
    state
        .apply_live(
            None,
            LiveCommand::SelectPreset {
                preset: "Night".into(),
            },
            Duration::from_secs(1),
            true,
        )
        .unwrap();
    let (cfg, live, epoch) = state.due_live_state(Duration::from_secs(5), true).unwrap();
    save_live_state(&mut store, cfg.config(), &live).unwrap();
    state.finish_live_write(&live, epoch, Duration::from_secs(5), true);

    store.fail_write = Some(BlobKey::DisplayConfig);
    assert!(state
        .apply_preset(
            &mut store,
            PresetCommand::Rename {
                old: "Night".into(),
                new: "Evening".into(),
            },
            Duration::from_secs(6),
            true,
        )
        .is_err());

    store.fail_write = None;
    let mut rebooted = DeviceState::load(Some(&store));
    rebooted.update_time(Some(now));
    assert_eq!(
        rebooted.selection().unwrap().active_preset.as_deref(),
        Some("Night")
    );

    rebooted
        .apply_preset(
            &mut store,
            PresetCommand::Rename {
                old: "Night".into(),
                new: "Evening".into(),
            },
            Duration::from_secs(7),
            true,
        )
        .unwrap();
    assert!(rebooted
        .due_live_state(Duration::from_secs(30), true)
        .is_none());
    let mut after_rename = DeviceState::load(Some(&store));
    after_rename.update_time(Some(now));
    assert_eq!(
        after_rename.selection().unwrap().active_preset.as_deref(),
        Some("Evening")
    );
}

#[test]
fn pending_verify_blocks_writes_and_active_preset_cannot_be_deleted_or_stale_on_put() {
    let mut store = FakeStore::default();
    let mut state = DeviceState::load(Some(&store));
    let now = utc(2026, 1, 15, 20, 0);
    assert!(state
        .replace_config(&mut store, config(), Some(now), false)
        .is_err());
    state
        .replace_config(&mut store, config(), Some(now), true)
        .unwrap();
    state
        .apply_live(
            None,
            LiveCommand::SelectPreset {
                preset: "Day".into(),
            },
            Duration::from_secs(1),
            true,
        )
        .unwrap();
    state
        .apply_preset(
            &mut store,
            PresetCommand::Put {
                preset: Preset {
                    name: "Day".into(),
                    brightness: 80,
                    animation: color(0, 255, 0),
                },
                overwrite: true,
            },
            Duration::from_secs(2),
            true,
        )
        .unwrap();
    assert_eq!(state.selection().unwrap().brightness, 80);
    assert!(state
        .apply_preset(
            &mut store,
            PresetCommand::Delete { name: "Day".into() },
            Duration::from_secs(3),
            true,
        )
        .is_err());
    assert!(state
        .due_live_state(Duration::from_secs(10), false)
        .is_none());
    assert!(state
        .apply_preset(
            &mut store,
            PresetCommand::Delete {
                name: "Night".into(),
            },
            Duration::from_secs(10),
            false,
        )
        .is_err());
}

#[test]
fn save_to_preset_persists_live_state_and_renderer_gates_unchanged_frames() {
    let mut store = FakeStore::default();
    let mut state = DeviceState::load(Some(&store));
    let mut zero = config();
    zero.schedule.clear();
    let now = utc(2026, 1, 15, 20, 0);
    state
        .replace_config(&mut store, zero, Some(now), true)
        .unwrap();
    state
        .apply_live(
            None,
            LiveCommand::AdHoc {
                brightness: 42,
                animation: color(0, 0, 255),
            },
            Duration::from_secs(1),
            true,
        )
        .unwrap();
    state
        .apply_live(
            Some(&mut store),
            LiveCommand::SaveToPreset {
                name: "Evening Blue".into(),
                overwrite: false,
            },
            Duration::from_secs(2),
            true,
        )
        .unwrap();
    assert!(state
        .due_live_state(Duration::from_secs(20), true)
        .is_none());
    let mut rebooted = DeviceState::load(Some(&store));
    rebooted.update_time(Some(now));
    assert_eq!(
        rebooted.selection().unwrap().active_preset.as_deref(),
        Some("Evening Blue")
    );
    assert_eq!(rebooted.selection().unwrap().brightness, 42);

    let validated = rebooted.validated_config().unwrap();
    let epoch = rebooted.config_epoch();
    let mut renderer = DisplayRenderer::default();
    assert!(renderer
        .next_frame(
            validated,
            epoch,
            Some((12, 34)),
            rebooted.selection(),
            0,
            false
        )
        .is_some());
    renderer.commit();
    assert!(renderer
        .next_frame(
            validated,
            epoch,
            Some((12, 34)),
            rebooted.selection(),
            40,
            false
        )
        .is_none());
    assert!(renderer
        .next_frame(
            validated,
            epoch,
            Some((12, 35)),
            rebooted.selection(),
            40,
            false
        )
        .is_some());
    renderer.reset();
    assert!(renderer
        .next_frame(
            validated,
            epoch,
            Some((12, 34)),
            rebooted.selection(),
            40,
            false
        )
        .is_some());
}

#[test]
fn scheduled_import_and_rename_do_not_queue_stale_live_writes() {
    let mut store = FakeStore::default();
    let mut state = DeviceState::load(Some(&store));
    let morning = mst(2026, 1, 15, 8, 0);
    let mut scheduled = config();
    scheduled.schedule = vec![
        ScheduleRule {
            start_minute: 420,
            preset: "Day".into(),
        },
        ScheduleRule {
            start_minute: 1320,
            preset: "Night".into(),
        },
    ];
    state
        .replace_config(&mut store, scheduled.clone(), Some(morning), true)
        .unwrap();
    state
        .apply_live(
            None,
            LiveCommand::SelectPreset {
                preset: "Night".into(),
            },
            Duration::from_secs(1),
            true,
        )
        .unwrap();
    assert_eq!(
        state.selection().unwrap().active_preset.as_deref(),
        Some("Night")
    );

    scheduled.schedule[0].preset = "Night".into();
    scheduled.schedule[1].preset = "Day".into();
    state
        .replace_config(&mut store, scheduled.clone(), Some(morning), true)
        .unwrap();
    assert_eq!(
        state.selection().unwrap().active_preset.as_deref(),
        Some("Night")
    );
    assert_eq!(state.override_boundary(), None);

    let mut invalid = scheduled.clone();
    invalid.schedule[0].preset = "missing".into();
    assert!(state
        .replace_config(&mut store, invalid, Some(morning), true)
        .is_err());
    assert_eq!(state.config().unwrap().schedule[0].preset, "Night");

    state
        .apply_preset(
            &mut store,
            PresetCommand::Rename {
                old: "Night".into(),
                new: "Late".into(),
            },
            Duration::from_secs(2),
            true,
        )
        .unwrap();
    assert!(state
        .due_live_state(Duration::from_secs(30), true)
        .is_none());
}

#[test]
fn boot_health_confirms_rolls_back_and_restarts_correctly() {
    let sample = |elapsed, heartbeat, local_ok, pending_verify| HealthSample {
        elapsed,
        heartbeat,
        watchdog_ok: true,
        local_ok,
        state_known: true,
        pending_verify,
    };

    let mut health = BootHealth::new(true);
    for tick in 1..=3 {
        assert_eq!(
            health.step(sample(Duration::from_secs(tick), tick as u32, true, true)),
            HealthAction::Continue
        );
    }
    assert_eq!(
        health.step(sample(BOOT_WINDOW, 4, true, true)),
        HealthAction::ConfirmOta
    );
    assert_eq!(
        health.step(sample(BOOT_WINDOW + Duration::from_secs(1), 5, true, false)),
        HealthAction::Continue
    );

    let mut failing = BootHealth::new(true);
    for tick in 1..=3 {
        failing.step(sample(Duration::from_secs(tick), tick as u32, false, true));
    }
    assert_eq!(
        failing.step(sample(BOOT_WINDOW, 4, false, true)),
        HealthAction::RollbackAndReboot
    );

    let mut stalled_pending = BootHealth::new(true);
    for tick in 1..=4 {
        assert_eq!(
            stalled_pending.step(sample(Duration::from_secs(tick), 0, true, true)),
            HealthAction::Continue
        );
    }
    assert_eq!(
        stalled_pending.step(sample(Duration::from_secs(5), 0, true, true)),
        HealthAction::RollbackAndReboot
    );

    let mut stalled_confirmed = BootHealth::new(true);
    for tick in 1..=4 {
        assert_eq!(
            stalled_confirmed.step(sample(Duration::from_secs(tick), 0, true, false)),
            HealthAction::Continue
        );
    }
    assert_eq!(
        stalled_confirmed.step(sample(Duration::from_secs(5), 0, true, false)),
        HealthAction::Restart
    );
}
