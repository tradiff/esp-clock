use std::time::Duration;

pub const BOOT_WINDOW: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootHealthState {
    Checking,
    Passed,
    Failed,
}

impl BootHealthState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HealthSample {
    pub elapsed: Duration,
    pub heartbeat: u32,
    pub watchdog_ok: bool,
    pub local_ok: bool,
    pub state_known: bool,
    pub pending_verify: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthAction {
    Continue,
    MarkResult { passed: bool },
    ConfirmOta,
    RollbackAndReboot,
    Restart,
}

pub struct BootHealth {
    previous_heartbeat: u32,
    progress: u32,
    stalled: u32,
    healthy: bool,
    checked: bool,
}

impl BootHealth {
    pub fn new(watchdog_registered: bool) -> Self {
        Self {
            previous_heartbeat: 0,
            progress: 0,
            stalled: 0,
            healthy: watchdog_registered,
            checked: false,
        }
    }

    pub fn step(&mut self, sample: HealthSample) -> HealthAction {
        if !sample.watchdog_ok {
            self.healthy = false;
        }
        if sample.heartbeat != self.previous_heartbeat {
            self.progress = self.progress.saturating_add(1);
            self.stalled = 0;
            self.previous_heartbeat = sample.heartbeat;
        } else {
            self.stalled = self.stalled.saturating_add(1);
        }
        if self.stalled >= 3 {
            self.healthy = false;
        }
        if self.stalled >= 5 {
            return if sample.state_known && sample.pending_verify {
                HealthAction::RollbackAndReboot
            } else {
                HealthAction::Restart
            };
        }
        if !self.checked && sample.elapsed >= BOOT_WINDOW {
            self.checked = true;
            let passed =
                self.healthy && self.progress >= 3 && sample.local_ok && sample.state_known;
            if !sample.state_known || !sample.pending_verify {
                return HealthAction::MarkResult { passed };
            }
            return if passed {
                HealthAction::ConfirmOta
            } else {
                HealthAction::RollbackAndReboot
            };
        }
        HealthAction::Continue
    }
}
