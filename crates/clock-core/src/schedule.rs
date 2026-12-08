use crate::animation::AnimationConfig;
use crate::config::{
    Config, LastLiveState, Preset, Result, ScheduleRule, ValidatedConfig, DEFAULT_TIMEZONE,
};
use crate::time::{mountain_from_utc, next_mountain_boundary};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub active_preset: Option<String>,
    pub brightness: u8,
    pub animation: AnimationConfig,
}

impl Selection {
    fn preset(preset: &Preset) -> Self {
        Self {
            active_preset: Some(preset.name.clone()),
            brightness: preset.brightness,
            animation: preset.animation.clone(),
        }
    }

    pub fn last_live_state(&self) -> LastLiveState {
        match &self.active_preset {
            Some(name) => LastLiveState::Preset {
                preset: name.clone(),
            },
            None => LastLiveState::AdHoc {
                preset: None,
                brightness: self.brightness,
                animation: self.animation.clone(),
            },
        }
    }
}

pub fn scheduled_rule(rules: &[ScheduleRule], local_minute: u16) -> Option<&ScheduleRule> {
    if local_minute >= 1440 {
        return None;
    }
    rules
        .iter()
        .filter(|r| r.start_minute <= local_minute)
        .max_by_key(|r| r.start_minute)
        .or_else(|| rules.iter().max_by_key(|r| r.start_minute))
}

/// Owns a coherent in-memory snapshot. Clone, persist, then publish it for atomic storage commits.
#[derive(Clone, Debug)]
pub struct Controller {
    config: Arc<ValidatedConfig>,
    pub last_live_state: Option<LastLiveState>,
    pub selection: Option<Selection>,
    now: Option<i64>,
    override_boundary: Option<i64>,
}

impl Controller {
    pub fn new(config: Config, last_live_state: Option<LastLiveState>) -> Result<Self> {
        let validated = Self::validate_config(config)?;
        Ok(Self::from_validated(Arc::new(validated), last_live_state))
    }

    pub fn from_validated(
        config: Arc<ValidatedConfig>,
        last_live_state: Option<LastLiveState>,
    ) -> Self {
        Self {
            config,
            last_live_state,
            selection: None,
            now: None,
            override_boundary: None,
        }
    }

    pub fn validate_config(config: Config) -> Result<ValidatedConfig> {
        let validated = ValidatedConfig::try_new(config)?;
        if !validated.schedule.is_empty() && validated.timezone != DEFAULT_TIMEZONE {
            return Err("Mountain schedule resolver requires the default timezone".into());
        }
        Ok(validated)
    }

    pub fn config(&self) -> &Config {
        self.config.config()
    }

    pub fn validated_config(&self) -> &Arc<ValidatedConfig> {
        &self.config
    }

    pub fn override_boundary(&self) -> Option<i64> {
        self.override_boundary
    }

    fn scheduled_selection(&self, now: i64) -> Result<Selection> {
        let local = mountain_from_utc(now).ok_or("invalid timestamp")?;
        let rule = scheduled_rule(
            &self.config.schedule,
            u16::from(local.hour) * 60 + u16::from(local.minute),
        )
        .ok_or("no schedule")?;
        Ok(Selection::preset(
            self.config.preset(&rule.preset).ok_or("unknown preset")?,
        ))
    }

    fn fallback(&self) -> Selection {
        if let Some(preset) = self
            .config
            .default_preset
            .as_deref()
            .and_then(|name| self.config.preset(name))
        {
            Selection::preset(preset)
        } else {
            Selection {
                active_preset: None,
                brightness: self.config.default_brightness,
                animation: self.config.default_animation.clone(),
            }
        }
    }

    fn restore(&self) -> Selection {
        match self
            .last_live_state
            .as_ref()
            .filter(|s| s.validate(&self.config).is_ok())
        {
            Some(LastLiveState::Preset { preset }) => {
                Selection::preset(self.config.preset(preset).expect("validated preset"))
            }
            Some(LastLiveState::AdHoc {
                brightness,
                animation,
                ..
            }) => Selection {
                active_preset: None,
                brightness: *brightness,
                animation: animation.clone(),
            },
            None => self.fallback(),
        }
    }

    /// Call with UTC seconds, or None while the source is not trustworthy.
    pub fn update(&mut self, now: Option<i64>) -> Result<()> {
        let Some(now) = now else {
            self.now = None;
            self.selection = None;
            self.override_boundary = None;
            return Ok(());
        };
        mountain_from_utc(now).ok_or("invalid timestamp")?;
        let starting = self.now.is_none();
        let backwards = self.now.is_some_and(|previous| now < previous);
        if self.config.schedule.is_empty() {
            if starting {
                self.selection = Some(self.restore());
            }
            self.override_boundary = None;
        } else {
            if backwards && self.override_boundary.is_some() {
                self.override_boundary = Some(
                    next_mountain_boundary(&self.config.schedule, now)
                        .ok_or("no future boundary")?,
                );
            }
            if starting
                || self.override_boundary.is_none()
                || self
                    .override_boundary
                    .is_some_and(|boundary| now >= boundary)
            {
                self.selection = Some(self.scheduled_selection(now)?);
                self.override_boundary = None;
            }
        }
        self.now = Some(now);
        Ok(())
    }

    fn start_override(&mut self) -> Result<()> {
        let now = self.now.ok_or("time is not trustworthy")?;
        if !self.config.schedule.is_empty() {
            self.override_boundary = Some(
                next_mountain_boundary(&self.config.schedule, now).ok_or("no future boundary")?,
            );
        }
        Ok(())
    }

    fn remember(&mut self) {
        if self.config.schedule.is_empty() {
            self.last_live_state = self.selection.as_ref().map(Selection::last_live_state);
        }
    }

    pub fn select_preset(&mut self, name: &str) -> Result<()> {
        let selection = Selection::preset(self.config.preset(name).ok_or("unknown preset")?);
        self.start_override()?;
        self.selection = Some(selection);
        self.remember();
        Ok(())
    }

    pub fn set_ad_hoc(&mut self, brightness: u8, animation: AnimationConfig) -> Result<()> {
        self.config.validate_settings(brightness, &animation)?;
        self.start_override()?;
        self.selection = Some(Selection {
            active_preset: None,
            brightness,
            animation,
        });
        self.remember();
        Ok(())
    }

    pub fn resume(&mut self) -> Result<()> {
        let now = self.now.ok_or("time is not trustworthy")?;
        if !self.config.schedule.is_empty() {
            self.selection = Some(self.scheduled_selection(now)?);
            self.override_boundary = None;
        }
        Ok(())
    }

    pub fn save_to_preset(&mut self, name: &str, overwrite: bool) -> Result<()> {
        let selection = self.selection.as_ref().ok_or("time is not trustworthy")?;
        let preset = Preset {
            name: name.into(),
            brightness: selection.brightness,
            animation: selection.animation.clone(),
        };
        let mut candidate = self.config.config().clone();
        candidate.put_preset(preset, overwrite)?;
        let validated = Self::validate_config(candidate)?;
        let selected = Selection::preset(validated.preset(name.trim()).ok_or("unknown preset")?);
        let boundary = if !validated.schedule.is_empty() && self.override_boundary.is_none() {
            Some(
                next_mountain_boundary(
                    &validated.schedule,
                    self.now.ok_or("time is not trustworthy")?,
                )
                .ok_or("no future boundary")?,
            )
        } else {
            self.override_boundary
        };
        self.config = Arc::new(validated);
        self.selection = Some(selected);
        self.override_boundary = boundary;
        self.remember();
        Ok(())
    }

    pub fn put_preset(&mut self, preset: Preset, overwrite: bool) -> Result<()> {
        let name = preset.name.trim().to_owned();
        let mut candidate = self.config.config().clone();
        candidate.put_preset(preset, overwrite)?;
        let validated = Self::validate_config(candidate)?;
        if let Some(selection) = &mut self.selection {
            if selection
                .active_preset
                .as_deref()
                .is_some_and(|active| crate::config::same_name(active, &name))
            {
                let definition = validated.preset(&name).ok_or("unknown preset")?;
                selection.brightness = definition.brightness;
                selection.animation = definition.animation.clone();
            }
        }
        self.config = Arc::new(validated);
        Ok(())
    }

    pub fn rename_preset(&mut self, old: &str, new: &str) -> Result<()> {
        let mut active = self
            .selection
            .as_ref()
            .and_then(|s| s.active_preset.clone());
        let mut candidate = self.config.config().clone();
        candidate.rename_preset(old, new, &mut active, &mut self.last_live_state)?;
        let validated = Self::validate_config(candidate)?;
        self.config = Arc::new(validated);
        if let Some(selection) = &mut self.selection {
            selection.active_preset = active;
        }
        Ok(())
    }

    pub fn delete_preset(&mut self, name: &str) -> Result<()> {
        let mut candidate = self.config.config().clone();
        candidate.delete_preset(name)?;
        let validated = Self::validate_config(candidate)?;
        self.config = Arc::new(validated);
        if let Some(selection) = &mut self.selection {
            if selection
                .active_preset
                .take_if(|active| crate::config::same_name(active, name))
                .is_some()
            {
                self.remember();
            }
        }
        Ok(())
    }
}
