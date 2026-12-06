use crate::config::{
    deserialize_colon, Colon, Color, Config, Digit, PixelRange, Strip, ValidatedConfig,
    MAX_JSON_BYTES,
};
use crate::render::OFF;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

pub const TEST_DURATION: Duration = Duration::from_secs(10);
pub const MAX_MAPPING_BYTES: usize = 2 * MAX_JSON_BYTES + 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub digits: [Digit; 4],
    #[serde(deserialize_with = "deserialize_colon")]
    pub colon: Colon,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingUpdate {
    pub expected_strip: Strip,
    pub mapping: Mapping,
}

impl MappingUpdate {
    pub fn candidate(&self, current: &ValidatedConfig) -> Result<Config, String> {
        if self.expected_strip != current.strip {
            return Err("mapping changed on the Device; reload before continuing".into());
        }
        let mut candidate = current.config().clone();
        candidate.strip.digits = self.mapping.digits.clone();
        candidate.strip.colon = self.mapping.colon.clone();
        candidate.validate()?;
        Ok(candidate)
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestMode {
    Solid,
    Dot,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum TestCommand {
    Start {
        owner: String,
        update: Box<MappingUpdate>,
        group: usize,
        range: Option<usize>,
        mode: TestMode,
    },
    Stop {
        owner: String,
    },
    Renew {
        owner: String,
    },
    Resume {
        owner: String,
    },
}

struct Session {
    owner: String,
    config: Arc<ValidatedConfig>,
    ranges: Vec<PixelRange>,
    mode: TestMode,
    started: Duration,
    expires: Duration,
    frame: Arc<Vec<Color>>,
    frame_step: Option<u128>,
}

/// A timed, RAM-only override owned by the display task. Expiry leaves output off.
#[derive(Default)]
pub struct MappingTest {
    session: Option<Session>,
}

impl MappingTest {
    pub fn paused(&self) -> bool {
        self.session.is_some()
    }

    pub fn remaining(&self, now: Duration) -> Duration {
        self.session
            .as_ref()
            .map_or(Duration::ZERO, |s| s.expires.saturating_sub(now))
    }

    pub fn elapsed(&self, now: Duration) -> Duration {
        self.session
            .as_ref()
            .map_or(Duration::ZERO, |s| now.saturating_sub(s.started))
    }

    fn check_owner(&self, owner: &str, now: Duration) -> Result<(), String> {
        if owner.is_empty()
            || owner.len() > 64
            || !owner
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err("invalid mapping test owner".into());
        }
        if self
            .session
            .as_ref()
            .is_some_and(|s| now < s.expires && s.owner != owner)
        {
            return Err(
                "another browser is testing the mapping; wait for its test to expire".into(),
            );
        }
        Ok(())
    }

    pub fn apply(
        &mut self,
        command: TestCommand,
        current: &Arc<ValidatedConfig>,
        now: Duration,
    ) -> Result<(), String> {
        match command {
            TestCommand::Start {
                owner,
                update,
                group,
                range,
                mode,
            } => {
                self.check_owner(&owner, now)?;
                let config = Arc::new(ValidatedConfig::try_new(update.candidate(current)?)?);
                let ranges = if group < 28 {
                    config.strip.digits[group / 7].segments()[group % 7]
                } else if group < 30 {
                    config.strip.colon[group - 28].as_slice()
                } else {
                    return Err("invalid mapping group".into());
                };
                let ranges = match range {
                    Some(index) => vec![*ranges.get(index).ok_or("invalid mapping range")?],
                    None => ranges.to_vec(),
                };
                if ranges.is_empty() {
                    return Err("mapping segment has no ranges".into());
                }
                self.session = Some(Session {
                    owner,
                    frame: Arc::new(vec![OFF; usize::from(config.strip.pixel_count)]),
                    frame_step: None,
                    config,
                    ranges,
                    mode,
                    started: now,
                    expires: now.saturating_add(TEST_DURATION),
                });
            }
            TestCommand::Stop { owner } => {
                self.check_owner(&owner, now)?;
                if let Some(session) = &mut self.session {
                    session.expires = now;
                }
            }
            TestCommand::Renew { owner } => {
                self.check_owner(&owner, now)?;
                let session = self.session.as_mut().ok_or("no mapping test to renew")?;
                if session.owner != owner || now >= session.expires {
                    return Err("mapping test expired; start a new test".into());
                }
                session.expires = now.saturating_add(TEST_DURATION);
            }
            TestCommand::Resume { owner } => {
                self.check_owner(&owner, now)?;
                self.session = None;
            }
        }
        Ok(())
    }

    pub fn frame(&mut self, now: Duration) -> Option<(Arc<ValidatedConfig>, Arc<Vec<Color>>)> {
        let session = self.session.as_mut()?;
        let step = if now >= session.expires {
            u128::MAX
        } else if matches!(session.mode, TestMode::Solid) {
            0
        } else {
            now.saturating_sub(session.started).as_millis() / 300
        };
        if session.frame_step != Some(step) {
            let frame = Arc::make_mut(&mut session.frame);
            frame.fill(OFF);
            if now < session.expires {
                for range in &session.ranges {
                    let red = Color::new(session.config.raw_brightness(50), 0, 0);
                    match session.mode {
                        TestMode::Solid => {
                            let bounds = range.bounds();
                            frame[usize::from(*bounds.start())..=usize::from(*bounds.end())]
                                .fill(red);
                        }
                        TestMode::Dot => {
                            let offset = (step % range.pixel_count() as u128) as u16;
                            let index = if range.start > range.end {
                                range.start - offset
                            } else {
                                range.start + offset
                            };
                            frame[usize::from(index)] = red;
                        }
                    }
                }
            }
            session.frame_step = Some(step);
        }
        Some((session.config.clone(), session.frame.clone()))
    }
}
