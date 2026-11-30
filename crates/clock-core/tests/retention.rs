use clock_core::fault::ResetReason;
use clock_core::retention::RetainedTime;
use std::time::Duration;

#[test]
fn retention_requires_matching_provenance_and_continuity() {
    let record = RetainedTime::new(10_000_000, 1000, Some(5_000_000));
    assert_eq!(
        record.recover(ResetReason::QualifiedWarmReset, 12_000_000, 1002),
        Some(Some(Duration::from_secs(7)))
    );
    assert_eq!(
        record.recover(ResetReason::PowerLossOrRtcReset, 12_000_000, 1002),
        None
    );
    assert_eq!(
        record.recover(ResetReason::QualifiedWarmReset, 9_000_000, 1002),
        None
    );
    assert_eq!(
        record.recover(ResetReason::QualifiedWarmReset, 12_000_000, 1010),
        None
    );
    let mut corrupt = record;
    corrupt.utc_seconds += 1;
    assert_eq!(
        corrupt.recover(ResetReason::QualifiedWarmReset, 12_000_000, 1002),
        None
    );
    let unknown_age = RetainedTime::new(10_000_000, 1000, None);
    assert_eq!(
        unknown_age.recover(ResetReason::QualifiedWarmReset, 12_000_000, 1002),
        Some(None)
    );
}
