#[path = "support/audio_main.rs"]
mod audio_main;
use audio_main::run;
#[test]
fn audio_permission_and_explicit_service_submission_are_enforced() {
    for allowed in [true, false] {
        let body = format!("i32.const 30 i32.const 0 i32.const 8 i32.const 0 i32.const 0 call $call i32.const {} i32.ne if unreachable end", if allowed {0} else {-4});
        let (result, captured) = run(&body, allowed);
        result.unwrap();
        let captured = captured.lock().unwrap();
        if allowed {
            assert_eq!(*captured, [(1, vec![16384, -16384])]);
        } else {
            assert!(captured.is_empty());
        }
    }
    // A trap before submission must not produce audio. Already accepted audio
    // is immediate on the service ABI, not a speculative tick transaction.
    let (result, captured) = run("unreachable", true);
    assert!(result.is_err());
    assert!(captured.lock().unwrap().is_empty());
}
#[test]
fn invalid_audio_memory_and_total_sample_budget_are_rejected() {
    let (result, captured) = run(
        r#"
        i32.const 30 i32.const -1 i32.const 8 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 65535 i32.const 8 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 0 i32.const 3206 i32.const 0 i32.const 0 call $call i32.const -1 i32.ne if unreachable end
        i32.const 30 i32.const 0 i32.const 3204 i32.const 0 i32.const 0 call $call i32.const 0 i32.ne if unreachable end
    "#,
        true,
    );
    result.unwrap();
    let captured = captured.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].1.len(), 1600);
}
#[test]
fn deadlines_interrupt_infinite_audio_calls() {
    let (result, captured) = run(
        "(loop i32.const 30 i32.const 0 i32.const 4 i32.const 0 i32.const 0 call $call drop br 0)",
        true,
    );
    assert!(result.is_err());
    assert!(captured.lock().unwrap().is_empty());
}
