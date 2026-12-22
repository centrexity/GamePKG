#[path = "support/main_services.rs"]
mod main_services;
use gamepkg::{
    manifest::Manifest,
    port_host::{Session, WindowState},
};
use gamepkg_native_input::Event;
use main_services::{guest, Output};
fn host(allowed: bool) -> (Session<Output>, u64) {
    let mut manifest =
        Manifest::parse(include_bytes!("../examples/minimal/manifest.toml")).unwrap();
    manifest.permissions.input = allowed;
    let mut host = Session::new(manifest.permissions, Output);
    host.observe_window(WindowState {
        focused: true,
        ..Default::default()
    });
    let device = host.input_backend().connect(1, 1, 123).unwrap();
    // Discard the initial focus reset.
    host.input_backend().drain(2048);
    (host, device)
}
#[test]
fn only_the_signed_input_permission_can_deliver_events() {
    for allowed in [false, true] {
        let (mut host, device) = host(allowed);
        assert!(host.input_backend().submit(Event {
            device,
            kind: 1,
            code: 4,
            ..Default::default()
        }));
        let expected = if allowed { 40 } else { -4 };
        let body=format!("i32.const 40 i32.const 0 i32.const 0 i32.const 0 i32.const 40 call $call i32.const {expected} i32.ne if unreachable end");
        guest(&body)
            .run(move |op, r, c| host.call(op, r, c))
            .unwrap();
    }
}
#[test]
fn bad_buffers_never_consume_the_valid_following_record_or_escape_guest_memory() {
    for (pointer, capacity) in [
        (-1, 40),
        (65530, 40),
        (0, 0),
        (0, 39),
        (0, 41),
        (0, 65537),
        (i32::MAX, 40),
    ] {
        let (mut host, device) = host(true);
        assert!(host.input_backend().submit(Event {
            device,
            kind: 17,
            code: 0x1f600,
            ..Default::default()
        }));
        guest(&format!("i32.const 40 i32.const 0 i32.const 0 i32.const {pointer} i32.const {capacity} call $call i32.const -1 i32.ne if unreachable end i32.const 40 i32.const 0 i32.const 0 i32.const 0 i32.const 40 call $call i32.const 40 i32.ne if unreachable end i32.const 16 i32.load i32.const 17 i32.ne if unreachable end i32.const 20 i32.load i32.const 0x1f600 i32.ne if unreachable end"))
            .run(move |op,r,c|host.call(op,r,c)).unwrap();
    }
}
#[test]
fn focus_resets_unread_records_and_unicode_preserves_all_bits() {
    let (mut host, device) = host(true);
    assert!(host.input_backend().submit(Event {
        device,
        kind: 17,
        code: 0x1f600,
        ..Default::default()
    }));
    let bytes = host.call(40, &[], 40).unwrap();
    assert_eq!(
        u32::from_le_bytes(bytes[20..24].try_into().unwrap()),
        0x1f600
    );
    assert!(host.call(40, &[], 40).unwrap().is_empty());
    assert!(host.input_backend().submit(Event {
        device,
        kind: 17,
        code: 65,
        ..Default::default()
    }));
    host.observe_window(WindowState::default());
    let bytes = host.call(40, &[], 80).unwrap();
    let kinds: Vec<_> = bytes
        .chunks_exact(40)
        .map(|b| u32::from_le_bytes(b[16..20].try_into().unwrap()))
        .collect();
    assert_eq!(kinds, [0, 11]);
    assert!(host.call(40, &[], 40).unwrap().is_empty());
}
