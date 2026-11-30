use clock_core::config::{LastLiveState, Preset};
use clock_core::{live_journal, profiles};

#[test]
fn interrupted_rename_restores_the_matching_state() {
    let mut old = profiles::bedroom();
    old.calibration_confirmed = true;
    old.presets.push(Preset {
        name: "Old".into(),
        brightness: 2,
        animation: old.default_animation.clone(),
    });
    let mut new = old.clone();
    new.presets[0].name = "New".into();
    let before = LastLiveState::Preset {
        preset: "Old".into(),
    };
    let after = LastLiveState::Preset {
        preset: "New".into(),
    };
    let bytes = live_journal::transition(Some(&old), Some(&before), &new, Some(&after)).unwrap();
    assert_eq!(live_journal::resolve(&bytes, &old).unwrap(), Some(before));
    assert_eq!(live_journal::resolve(&bytes, &new).unwrap(), Some(after));
    let mut unrelated = old.clone();
    unrelated.hostname = "different".into();
    assert!(live_journal::resolve(&bytes, &unrelated).is_err());
}

#[test]
fn interrupted_import_keeps_old_state_or_clears_it_with_new_config() {
    let mut old = profiles::bedroom();
    old.calibration_confirmed = true;
    let mut new = old.clone();
    new.hostname = "another".into();
    let state = LastLiveState::AdHoc {
        preset: None,
        brightness: 2,
        animation: old.default_animation.clone(),
    };
    let bytes = live_journal::transition(Some(&old), Some(&state), &new, None).unwrap();
    assert_eq!(live_journal::resolve(&bytes, &old).unwrap(), Some(state));
    assert_eq!(live_journal::resolve(&bytes, &new).unwrap(), None);
}
