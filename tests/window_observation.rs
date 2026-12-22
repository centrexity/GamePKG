#[path = "support/main_services.rs"]
mod main_services;
use gamepkg::port_host::WindowState;
use main_services::{guest, session};
#[test]
fn actual_window_observations_are_scoped_and_not_predicted() {
    let mut host = session();
    for state in [
        WindowState::default(),
        WindowState {
            width: 1280,
            height: 720,
            focused: true,
            fullscreen: true,
            closed: false,
        },
        WindowState {
            width: 640,
            height: 480,
            focused: false,
            fullscreen: false,
            closed: false,
        },
    ] {
        host.observe_window(state);
        let bytes = host.call(11, &[], 12).unwrap();
        assert_eq!(
            bytes,
            [
                state.width.to_le_bytes(),
                state.height.to_le_bytes(),
                (u32::from(state.fullscreen) | (u32::from(state.focused) << 1)).to_le_bytes()
            ]
            .concat()
        );
    }
    let mut other = session();
    assert_eq!(other.call(11, &[], 12).unwrap(), vec![0; 12]);
    host.observe_window(WindowState {
        closed: true,
        ..WindowState::default()
    });
    guest("i32.const 11 i32.const 0 i32.const 0 i32.const 0 i32.const 12 call $call i32.const 12 i32.ne if unreachable end i32.const 8 i32.load i32.const 4 i32.ne if unreachable end")
        .run(move |op,req,cap| host.call(op,req,cap)).unwrap();
}
#[test]
fn readonly_observation_calls_keep_execution_deadlines() {
    let mut host = session();
    assert!(guest(
        "(loop i32.const 11 i32.const 0 i32.const 0 i32.const 0 i32.const 12 call $call drop br 0)"
    )
    .run(move |op, req, cap| host.call(op, req, cap))
    .is_err());
}
#[test]
fn physical_window_size_is_actual_scoped_and_not_truncated_to_legacy_16_bit() {
    let mut host = session();
    for [width, height] in [
        [1280, 720],
        [65535, 65535],
        [1, 1],
        [0, 0],
        [0, 720],
        [1280, 0],
        [65536, 720],
        [1280, u32::MAX],
    ] {
        host.observe_window(WindowState {
            width,
            height,
            ..WindowState::default()
        });
        let bytes = host.call(11, &[], 12).unwrap();
        assert_eq!(
            bytes[..8],
            [width.to_le_bytes(), height.to_le_bytes()].concat()
        );
    }
    // Invalid response capacity must fail without touching the host state.
    assert!(host.call(11, &[], 11).is_err());
    assert_eq!(
        host.call(11, &[], 12).unwrap()[..8],
        [1280u32.to_le_bytes(), u32::MAX.to_le_bytes()].concat()
    );
    assert_eq!(session().call(11, &[], 12).unwrap(), vec![0; 12]);
}
