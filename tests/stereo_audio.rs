#[path = "support/audio_main.rs"]
mod audio_main;
use audio_main::run;
#[test]
fn stereo_channels_permission_and_session_isolation() {
    let (result, data) = run(
        r#"
        i32.const 30 i32.const 16 i32.const 12 i32.const 0 i32.const 0 call $call i32.const 0 i32.ne if unreachable end
        i32.const 30 i32.const 0 i32.const 8 i32.const 0 i32.const 0 call $call i32.const 0 i32.ne if unreachable end
    "#,
        true,
    );
    result.unwrap();
    assert_eq!(
        *data.lock().unwrap(),
        [
            (2, vec![32767, -32768, 16384, -16384]),
            (1, vec![16384, -16384])
        ]
    );
    let (result, denied) = run("i32.const 30 i32.const 16 i32.const 12 i32.const 0 i32.const 0 call $call i32.const -4 i32.ne if unreachable end", false);
    result.unwrap();
    assert!(denied.lock().unwrap().is_empty());
}
#[test]
fn stereo_uses_bounded_sample_budget() {
    let (result, data) = run(
        r#"
        i32.const 30 i32.const 16 i32.const 6408 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 16 i32.const 6404 i32.const 0 i32.const 0 call $call i32.const 0 i32.ne if unreachable end
    "#,
        true,
    );
    result.unwrap();
    assert_eq!(data.lock().unwrap()[0].1.len(), 3200);
}
#[test]
fn infinite_stereo_calls_keep_deadlines() {
    let (result, data) = run(
        "(loop i32.const 30 i32.const 16 i32.const 4 i32.const 0 i32.const 0 call $call drop br 0)",
        true,
    );
    assert!(result.is_err());
    assert!(data.lock().unwrap().is_empty());
}
#[test]
fn invalid_stereo_is_atomic_and_empty_mono_does_not_select_format() {
    let (result, data) = run(
        r#"
        i32.const 30 i32.const 16 i32.const 10 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 0 i32.const 4 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 16 i32.const 12 i32.const 0 i32.const 0 call $call i32.const 0 i32.ne if unreachable end
    "#,
        true,
    );
    result.unwrap();
    assert_eq!(
        *data.lock().unwrap(),
        [(2, vec![32767, -32768, 16384, -16384])]
    );
}
#[test]
fn invalid_guest_memory_never_publishes_partial_audio() {
    let (result, data) = run(
        r#"
        i32.const 30 i32.const -1 i32.const 12 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 65535 i32.const 12 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
    "#,
        true,
    );
    result.unwrap();
    assert!(data.lock().unwrap().is_empty());
}
