use std::time::Duration;

const DISCONNECTED_LIMIT: Duration = Duration::from_secs(60);
const STALE_LIMIT: Duration = Duration::from_secs(3 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeSource {
    Unknown,
    Ntp,
    RetainedRtcHrt,
    ExternalRtc,
}

impl TimeSource {
    pub fn trustworthy(self) -> bool {
        self != Self::Unknown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetReason {
    QualifiedWarmReset,
    PowerLossOrRtcReset,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultStatus {
    pub wifi_disconnected: bool,
    pub untrustworthy_time: bool,
    pub stale_ntp: bool,
    pub time_source: TimeSource,
    pub ntp_succeeded: bool,
    pub last_ntp_age: Option<Duration>,
}

impl FaultStatus {
    pub fn has_active_fault(&self) -> bool {
        self.wifi_disconnected || self.untrustworthy_time || self.stale_ntp
    }
}

pub struct FaultTracker {
    boot: Duration,
    last_now: Duration,
    wifi_since: Option<Duration>,
    untrustworthy_since: Option<Duration>,
    source: TimeSource,
    ntp_at: Option<Duration>,
    ntp_age_at_baseline: Duration,
}

impl FaultTracker {
    /// A known retained NTP age must be supplied only when its continuity is qualified.
    pub fn new(
        now: Duration,
        wifi_connected: bool,
        source: TimeSource,
        known_ntp_age: Option<Duration>,
    ) -> Self {
        Self {
            boot: now,
            last_now: now,
            wifi_since: (!wifi_connected).then_some(now),
            untrustworthy_since: (!source.trustworthy()).then_some(now),
            source,
            ntp_at: known_ntp_age.map(|_| now),
            ntp_age_at_baseline: known_ntp_age.unwrap_or_default(),
        }
    }

    fn monotonic(&mut self, now: Duration) -> Duration {
        self.last_now = self.last_now.max(now);
        self.last_now
    }

    pub fn update(&mut self, now: Duration, wifi_connected: bool, source: TimeSource) {
        let now = self.monotonic(now);
        if wifi_connected {
            self.wifi_since = None;
        } else {
            self.wifi_since.get_or_insert(now);
        }
        if source.trustworthy() {
            self.untrustworthy_since = None;
        } else {
            self.untrustworthy_since.get_or_insert(now);
        }
        self.source = source;
    }

    /// Called on successful sync; transient SDK state must not clear this latch.
    pub fn ntp_success(&mut self, now: Duration) {
        let now = self.monotonic(now);
        self.ntp_at = Some(now);
        self.ntp_age_at_baseline = Duration::ZERO;
    }

    pub fn status(&mut self, now: Duration) -> FaultStatus {
        let now = self.monotonic(now);
        let age = self.ntp_at.map(|at| {
            self.ntp_age_at_baseline
                .saturating_add(now.saturating_sub(at))
        });
        FaultStatus {
            wifi_disconnected: self
                .wifi_since
                .is_some_and(|since| now.saturating_sub(since) >= DISCONNECTED_LIMIT),
            untrustworthy_time: self
                .untrustworthy_since
                .is_some_and(|since| now.saturating_sub(since) >= DISCONNECTED_LIMIT),
            stale_ntp: age.unwrap_or_else(|| now.saturating_sub(self.boot)) > STALE_LIMIT,
            time_source: self.source,
            ntp_succeeded: self.ntp_at.is_some(),
            last_ntp_age: age,
        }
    }
}
