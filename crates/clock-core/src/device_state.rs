use crate::animation::AnimationConfig;
use crate::config::{
    Config, LastLiveState, LiveStateWriter, Preset, Result, ValidatedConfig,
    DEFAULT_LIVE_STATE_DEBOUNCE, MAX_JSON_BYTES,
};
use crate::live_journal;
use crate::schedule::{Controller, Selection};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

pub const MAX_LIVE_STATE_BYTES: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobKey {
    DisplayConfig,
    LastLiveState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobError {
    Io(i32),
    Invalid,
    TooLarge,
}

impl std::fmt::Display for BlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(code) => write!(f, "NVS error {code}"),
            Self::Invalid => f.write_str("invalid stored data"),
            Self::TooLarge => f.write_str("stored data too large"),
        }
    }
}

pub trait BlobStore {
    fn read(&self, key: BlobKey, limit: usize) -> std::result::Result<Option<Vec<u8>>, BlobError>;
    fn write(&mut self, key: BlobKey, bytes: &[u8]) -> std::result::Result<(), BlobError>;
    fn erase(&mut self, key: BlobKey) -> std::result::Result<(), BlobError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveCommand {
    SelectPreset {
        preset: String,
    },
    AdHoc {
        brightness: u8,
        animation: AnimationConfig,
    },
    ResumeSchedule,
    SaveToPreset {
        name: String,
        overwrite: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PresetCommand {
    Put { preset: Preset, overwrite: bool },
    Rename { old: String, new: String },
    Delete { name: String },
}

pub struct DeviceState {
    controller: Option<Controller>,
    config_error: Option<String>,
    writer: LiveStateWriter,
    live_retry_at: Duration,
    config_epoch: u64,
}

impl DeviceState {
    pub fn load(store: Option<&dyn BlobStore>) -> Self {
        let mut config_error = None;
        let mut last = None;
        let controller = match store {
            Some(store) => match load_config(store) {
                Ok(Some(validated)) => {
                    last = load_live_state(store, validated.config()).ok().flatten();
                    Some(Controller::from_validated(
                        Arc::new(validated),
                        last.clone(),
                    ))
                }
                Ok(None) => None,
                Err(error) => {
                    config_error = Some(format!("configuration unavailable: {error}"));
                    None
                }
            },
            None => {
                config_error = Some("NVS unavailable".into());
                None
            }
        };
        Self {
            controller,
            config_error,
            writer: LiveStateWriter::new(last, DEFAULT_LIVE_STATE_DEBOUNCE),
            live_retry_at: Duration::ZERO,
            config_epoch: 0,
        }
    }

    pub fn config(&self) -> Option<&Config> {
        self.controller.as_ref().map(Controller::config)
    }

    pub fn validated_config(&self) -> Option<&Arc<ValidatedConfig>> {
        self.controller.as_ref().map(Controller::validated_config)
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.controller.as_ref().and_then(|c| c.selection.as_ref())
    }

    pub fn override_boundary(&self) -> Option<i64> {
        self.controller
            .as_ref()
            .and_then(Controller::override_boundary)
    }

    pub fn config_error(&self) -> Option<&str> {
        self.config_error.as_deref()
    }

    pub fn set_config_error(&mut self, error: String) {
        self.config_error = Some(error);
    }

    pub fn config_epoch(&self) -> u64 {
        self.config_epoch
    }

    pub fn update_time(&mut self, utc: Option<i64>) {
        if let Some(controller) = &mut self.controller {
            if controller.update(utc).is_err() {
                self.config_error = Some("could not evaluate configuration".into());
                self.controller = None;
            }
        }
    }

    pub fn due_live_state(
        &self,
        now: Duration,
        writes_allowed: bool,
    ) -> Option<(Arc<ValidatedConfig>, LastLiveState, u64)> {
        let state = self
            .writer
            .due(now)
            .filter(|_| writes_allowed && now >= self.live_retry_at)?;
        Some((
            self.validated_config()?.clone(),
            state.clone(),
            self.config_epoch,
        ))
    }

    pub fn finish_live_write(
        &mut self,
        state: &LastLiveState,
        epoch: u64,
        now: Duration,
        success: bool,
    ) {
        if self.config_epoch == epoch {
            if success {
                self.writer.mark_written(state);
            } else {
                self.live_retry_at = now + Duration::from_secs(5);
            }
        }
    }

    pub fn replace_config(
        &mut self,
        store: &mut dyn BlobStore,
        config: Config,
        utc: Option<i64>,
        writes_allowed: bool,
    ) -> Result<()> {
        if !writes_allowed {
            return Err("configuration writes unavailable during candidate verification".into());
        }
        let previous_config = self.validated_config().cloned();
        let validated = Controller::validate_config(config)?;
        let mut candidate = Controller::from_validated(Arc::new(validated), None);
        candidate.update(utc)?;
        if previous_config.as_deref().map(ValidatedConfig::config) == Some(candidate.config()) {
            store
                .erase(BlobKey::LastLiveState)
                .map_err(|_| "NVS live state clear failed")?;
        } else {
            let previous = match previous_config
                .as_deref()
                .map(|config| load_live_state(store, config.config()))
            {
                Some(Ok(value)) => value,
                Some(Err(BlobError::Invalid | BlobError::TooLarge)) | None => None,
                Some(Err(BlobError::Io(_))) => return Err("NVS live state read failed".into()),
            };
            stage_live_transition(
                store,
                previous_config.as_deref().map(ValidatedConfig::config),
                previous.as_ref(),
                candidate.config(),
                None,
            )
            .map_err(|_| "NVS live state preparation failed")?;
            save_config(store, candidate.validated_config()).map_err(|_| "NVS write failed")?;
        }
        self.writer = LiveStateWriter::new(None, DEFAULT_LIVE_STATE_DEBOUNCE);
        self.controller = Some(candidate);
        self.config_error = None;
        self.config_epoch = self.config_epoch.wrapping_add(1);
        Ok(())
    }

    pub fn apply_live(
        &mut self,
        store: Option<&mut dyn BlobStore>,
        command: LiveCommand,
        now: Duration,
        writes_allowed: bool,
    ) -> Result<()> {
        match command {
            LiveCommand::SelectPreset { preset } => {
                self.controller
                    .as_mut()
                    .ok_or("no valid configuration")?
                    .select_preset(&preset)?;
                self.remember(now);
            }
            LiveCommand::AdHoc {
                brightness,
                animation,
            } => {
                self.controller
                    .as_mut()
                    .ok_or("no valid configuration")?
                    .set_ad_hoc(brightness, animation)?;
                self.remember(now);
            }
            LiveCommand::ResumeSchedule => {
                self.controller
                    .as_mut()
                    .ok_or("no valid configuration")?
                    .resume()?;
                self.remember(now);
            }
            LiveCommand::SaveToPreset { name, overwrite } => {
                if !writes_allowed {
                    return Err(
                        "configuration writes unavailable during candidate verification".into(),
                    );
                }
                let mut candidate = self.controller.clone().ok_or("no valid configuration")?;
                candidate.save_to_preset(&name, overwrite)?;
                let store = store.ok_or("NVS unavailable")?;
                let persisted = self.persist_candidate(store, &candidate, None, true)?;
                self.controller = Some(candidate);
                self.remember(now);
                self.writer.sync_written(persisted);
                self.config_epoch = self.config_epoch.wrapping_add(1);
            }
        }
        Ok(())
    }

    pub fn apply_preset(
        &mut self,
        store: &mut dyn BlobStore,
        command: PresetCommand,
        now: Duration,
        writes_allowed: bool,
    ) -> Result<()> {
        if !writes_allowed {
            return Err("configuration writes unavailable during candidate verification".into());
        }
        let mut candidate = self.controller.clone().ok_or("no valid configuration")?;
        let rename = match &command {
            PresetCommand::Rename { old, new } => Some((old.clone(), new.clone())),
            _ => None,
        };
        let was_active = candidate
            .selection
            .as_ref()
            .is_some_and(|selection| selection.active_preset.is_some());
        match command {
            PresetCommand::Put { preset, overwrite } => candidate.put_preset(preset, overwrite)?,
            PresetCommand::Rename { old, new } => candidate.rename_preset(&old, &new)?,
            PresetCommand::Delete { name } => candidate.delete_preset(&name)?,
        }
        let save_live = was_active
            && candidate
                .selection
                .as_ref()
                .is_some_and(|selection| selection.active_preset.is_none());
        let persisted = self.persist_candidate(
            store,
            &candidate,
            rename
                .as_ref()
                .map(|(old, new)| (old.as_str(), new.as_str())),
            save_live,
        )?;
        self.controller = Some(candidate);
        self.remember(now);
        self.writer.sync_written(persisted);
        self.config_epoch = self.config_epoch.wrapping_add(1);
        Ok(())
    }

    fn remember(&mut self, now: Duration) {
        if let Some(controller) = &self.controller {
            if controller.config().schedule.is_empty() {
                if let Some(state) = &controller.last_live_state {
                    self.writer.update(state.clone(), now);
                }
            }
        }
    }

    fn persist_candidate(
        &self,
        store: &mut dyn BlobStore,
        candidate: &Controller,
        rename: Option<(&str, &str)>,
        save_live: bool,
    ) -> Result<Option<LastLiveState>> {
        let previous_config = self.config().ok_or("no valid configuration")?;
        if previous_config == candidate.config() {
            if save_live && candidate.config().schedule.is_empty() {
                let next = candidate.last_live_state.clone();
                if let Some(state) = &next {
                    save_live_state(store, candidate.config(), state)
                        .map_err(|_| "NVS live state write failed")?;
                }
                return Ok(next);
            }
            return match load_live_state(store, previous_config) {
                Ok(value) => Ok(value),
                Err(BlobError::Invalid | BlobError::TooLarge) => Ok(None),
                Err(BlobError::Io(_)) => Err("NVS live state read failed".into()),
            };
        }
        let previous = match load_live_state(store, previous_config) {
            Ok(value) => value,
            Err(BlobError::Invalid | BlobError::TooLarge) => None,
            Err(BlobError::Io(_)) => return Err("NVS live state read failed".into()),
        };
        let mut next = if save_live && candidate.config().schedule.is_empty() {
            candidate.last_live_state.clone()
        } else {
            previous.clone()
        };
        if let (Some((old, new)), Some(state)) = (rename, &mut next) {
            let canonical = &candidate
                .config()
                .preset(new.trim())
                .ok_or("unknown preset")?
                .name;
            state.rename_preset(old, canonical);
        }
        if next
            .as_ref()
            .is_some_and(|state| state.validate(candidate.config()).is_err())
        {
            next = None;
        }
        stage_live_transition(
            store,
            Some(previous_config),
            previous.as_ref(),
            candidate.config(),
            next.as_ref(),
        )
        .map_err(|_| "NVS live state preparation failed")?;
        save_config(store, candidate.validated_config()).map_err(|_| "NVS write failed")?;
        Ok(next)
    }
}

fn load_config(store: &dyn BlobStore) -> std::result::Result<Option<ValidatedConfig>, BlobError> {
    store
        .read(BlobKey::DisplayConfig, MAX_JSON_BYTES)?
        .map(|bytes| {
            let config = Config::from_json(&bytes).map_err(|_| BlobError::Invalid)?;
            Controller::validate_config(config).map_err(|_| BlobError::Invalid)
        })
        .transpose()
}

fn save_config(
    store: &mut dyn BlobStore,
    config: &ValidatedConfig,
) -> std::result::Result<(), BlobError> {
    let bytes = serde_json::to_vec(config.config()).map_err(|_| BlobError::Invalid)?;
    if bytes.len() > MAX_JSON_BYTES {
        return Err(BlobError::TooLarge);
    }
    store.write(BlobKey::DisplayConfig, &bytes)
}

fn load_live_state(
    store: &dyn BlobStore,
    config: &Config,
) -> std::result::Result<Option<LastLiveState>, BlobError> {
    store
        .read(BlobKey::LastLiveState, MAX_LIVE_STATE_BYTES)?
        .map(|bytes| live_journal::resolve(&bytes, config).map_err(|_| BlobError::Invalid))
        .transpose()
        .map(Option::flatten)
}

fn stage_live_transition(
    store: &mut dyn BlobStore,
    previous_config: Option<&Config>,
    previous: Option<&LastLiveState>,
    next_config: &Config,
    next: Option<&LastLiveState>,
) -> std::result::Result<(), BlobError> {
    let bytes = live_journal::transition(previous_config, previous, next_config, next)
        .map_err(|_| BlobError::Invalid)?;
    if bytes.len() > MAX_LIVE_STATE_BYTES {
        return Err(BlobError::TooLarge);
    }
    store.write(BlobKey::LastLiveState, &bytes)
}

pub fn save_live_state(
    store: &mut dyn BlobStore,
    config: &Config,
    state: &LastLiveState,
) -> Result<()> {
    state.validate(config)?;
    let bytes = serde_json::to_vec(state).map_err(|_| "invalid live state")?;
    if bytes.len() > MAX_LIVE_STATE_BYTES {
        return Err("stored data too large".into());
    }
    store
        .write(BlobKey::LastLiveState, &bytes)
        .map_err(|e| e.to_string())
}
