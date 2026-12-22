#[path = "support/main_services.rs"]
mod main_services;
use main_services::{guest, session};
#[test]
fn service_clocks_are_per_game_relative_monotonic_and_advance_between_frames() {
    let mut first = session();
    let read = |host: &mut gamepkg::port_host::Session<main_services::Output>| {
        let bytes = host.call(60, &[], 16).unwrap();
        u64::from_le_bytes(bytes[..8].try_into().unwrap())
    };
    let start = read(&mut first);
    std::thread::sleep(std::time::Duration::from_millis(10));
    let elapsed = read(&mut first);
    assert!(elapsed >= start + 10_000_000);
    let mut independent = session();
    assert!(read(&mut independent) < elapsed);
    // The guest can sample time repeatedly, without the former tick-state
    // encoding which froze every reading until the host advanced a tick.
    guest(
        r#"(local $previous i64) (local $i i32)
        (loop $again
            i32.const 60 i32.const 0 i32.const 0 i32.const 0 i32.const 16 call $call
            i32.const 16 i32.ne if unreachable end
            i32.const 0 i64.load local.get $previous i64.lt_u if unreachable end
            i32.const 0 i64.load local.set $previous
            local.get $i i32.const 1 i32.add local.tee $i i32.const 64 i32.lt_u br_if $again)"#,
    )
    .run(move |op, req, cap| first.call(op, req, cap))
    .unwrap();
}
#[test]
fn reading_sampled_time_cannot_disable_execution_deadlines() {
    let mut host = session();
    assert!(guest(
        "(loop i32.const 60 i32.const 0 i32.const 0 i32.const 0 i32.const 16 call $call drop br 0)"
    )
    .run(move |op, req, cap| host.call(op, req, cap))
    .is_err());
}
