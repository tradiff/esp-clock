use crate::fault::ResetReason;
use std::time::Duration;

const MAGIC: u32 = 0x4553_5043;
const VERSION: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RetainedTime {
    pub magic: u32,
    pub version: u32,
    pub rtc_us: u64,
    pub utc_seconds: i64,
    pub ntp_rtc_us: u64,
    pub crc: u32,
}

impl RetainedTime {
    pub const EMPTY: Self = Self {
        magic: 0,
        version: 0,
        rtc_us: 0,
        utc_seconds: 0,
        ntp_rtc_us: 0,
        crc: 0,
    };

    pub fn new(rtc_us: u64, utc_seconds: i64, ntp_rtc_us: Option<u64>) -> Self {
        let mut record = Self {
            magic: MAGIC,
            version: VERSION,
            rtc_us,
            utc_seconds,
            ntp_rtc_us: ntp_rtc_us.unwrap_or(0),
            crc: 0,
        };
        record.crc = record.checksum();
        record
    }

    fn checksum(&self) -> u32 {
        let bytes = self
            .magic
            .to_le_bytes()
            .into_iter()
            .chain(self.version.to_le_bytes())
            .chain(self.rtc_us.to_le_bytes())
            .chain(self.utc_seconds.to_le_bytes())
            .chain(self.ntp_rtc_us.to_le_bytes());
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        !crc
    }

    /// The outer option represents qualified time; the inner option is known NTP age.
    pub fn recover(
        &self,
        reason: ResetReason,
        rtc_us: u64,
        utc_seconds: i64,
    ) -> Option<Option<Duration>> {
        if reason != ResetReason::QualifiedWarmReset
            || self.magic != MAGIC
            || self.version != VERSION
            || self.checksum() != self.crc
            || self.ntp_rtc_us > self.rtc_us
        {
            return None;
        }
        let elapsed = rtc_us.checked_sub(self.rtc_us)?;
        let expected = self
            .utc_seconds
            .checked_add(i64::try_from(elapsed / 1_000_000).ok()?)?;
        if utc_seconds.abs_diff(expected) > 5 {
            return None;
        }
        let ntp_age = if self.ntp_rtc_us == 0 {
            None
        } else {
            Some(Duration::from_micros(rtc_us.checked_sub(self.ntp_rtc_us)?))
        };
        Some(ntp_age)
    }
}
