#![cfg(any(target_os = "linux", windows))]
#[path = "support/main_services.rs"]
mod main_services;
#[path = "support/window_main.rs"]
mod window_main;
use window_main::{begin, host, manifest, present, request};
#[test]
fn vsync_preferences_commit_only_on_successful_gestures_in_service_frames() {
    let (mut h, k) = host(&manifest(true));
    assert!(request(&mut h, 10, 0).is_err());
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 9, 1), Ok(true));
    assert_eq!(request(&mut h, 10, 0), Ok(false));
    present(&mut h);
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 10, 0), Ok(true));
    assert_eq!(request(&mut h, 9, 1), Ok(true));
    present(&mut h);
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 9, 0), Ok(true));
    assert_eq!(request(&mut h, 9, 1), Ok(false));
    present(&mut h);
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 10, 1), Ok(true));
    present(&mut h);
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 9, 1), Ok(true));
    present(&mut h);
    let (mut denied, _) = host(&manifest(false));
    assert!(denied.call(40, &[], 40).is_err());
    assert!(request(&mut denied, 10, 0).is_err());
}
#[test]
fn repeated_vsync_preference_reads_still_enforce_execution_deadlines() {
    let (mut h, k) = host(&manifest(true));
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 10, 0), Ok(true));
    assert!(main_services::guest(
        "(loop i32.const 71 i32.const 0 i32.const 8 i32.const 32 i32.const 4 call $call drop br 0)"
    )
    .run(move |op, r, c| h.call(op, r, c))
    .is_err());
}
