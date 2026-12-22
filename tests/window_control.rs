#![cfg(any(target_os = "linux", windows))]
#[path = "support/main_services.rs"]
mod main_services;
#[path = "support/window_main.rs"]
mod window_main;
use gamepkg::{manifest::UserFile, port_host::WindowCommand};
use window_main::{begin, host, manifest, present, request};
#[test]
fn window_state_is_scoped_and_requires_fresh_actions_for_fullscreen_and_close() {
    let (mut h, k) = host(&manifest(true));
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 0, 0), Ok(true));
    assert_eq!(request(&mut h, 1, 1), Ok(true));
    assert_eq!(request(&mut h, 2, 0), Ok(false));
    present(&mut h);
    assert!(h
        .backend()
        .windows
        .contains(&WindowCommand::CursorVisible(false)));
    assert!(h
        .backend()
        .windows
        .contains(&WindowCommand::CursorLocked(true)));
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 2, 0), Ok(true));
    present(&mut h);
    assert!(h
        .backend()
        .windows
        .contains(&WindowCommand::Fullscreen(true)));
    let count = h.backend().windows.len();
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 2, 0), Ok(false));
    present(&mut h);
    assert_eq!(h.backend().windows.len(), count);
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 3, 0), Ok(true));
    present(&mut h);
    assert!(h.backend().windows.contains(&WindowCommand::Close));
    let (mut denied, _) = host(&manifest(false));
    assert!(denied.call(40, &[], 40).is_err());
    assert!(request(&mut denied, 2, 0).is_err());
    assert!(denied.backend().windows.is_empty());
}
#[test]
fn closing_window_discards_file_requests_before_any_picker_can_open() {
    let mut m = manifest(true);
    m.permissions.files = vec![UserFile {
        id: "files".into(),
        title: "Text".into(),
        extensions: vec!["txt".into()],
        max_bytes: 1024,
        read: true,
        write: false,
    }];
    let (mut h, k) = host(&m);
    h.enable_user_files();
    begin(&mut h, k, true);
    assert!(h.call(74, &[0; 8], 4).is_ok());
    assert_eq!(request(&mut h, 3, 0), Ok(true));
    present(&mut h);
    assert!(h.take_user_file_job().is_none());
    assert!(h.backend().windows.contains(&WindowCommand::Close));
}
#[test]
fn only_edges_authorize_host_window_actions() {
    use gamepkg::input_events::{gesture, Event};
    for held in [0, 1 << 8, 1 << 9, 1 << 20, 1 << 23] {
        assert!(!gesture(&[], held));
    }
    for pressed in [1, 4, 128, 1 << 16, 1 << 19] {
        assert!(gesture(&[], pressed));
    }
    for (kind, code, allowed) in [
        (5, 68, true),
        (5, 68 | 65536, false),
        (9, 113, true),
        (9, 113 | 0x80000000, false),
        (6, 68, false),
        (2, 1, true),
        (1, 1, false),
    ] {
        assert_eq!(
            gesture(
                &[Event {
                    kind,
                    x: 0.0,
                    y: 0.0,
                    code
                }],
                0
            ),
            allowed
        );
    }
}

#[test]
fn homepage_requests_use_only_declared_urls_fresh_gestures_and_presentations() {
    let mut m = manifest(true);
    m.homepage = Some("https://example.org/project".into());
    let (mut h, k) = host(&m);
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 4, 0), Ok(false));
    present(&mut h);
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 4, 0), Ok(true));
    assert!(h.backend().links.is_empty());
    present(&mut h);
    assert_eq!(h.backend().links, [m.homepage.unwrap()]);
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 4, 0), Ok(false));
    present(&mut h);
    assert_eq!(h.backend().links.len(), 1);
    let (mut no_url, k) = host(&manifest(true));
    begin(&mut no_url, k, true);
    assert_eq!(request(&mut no_url, 4, 0), Ok(false));
    present(&mut no_url);
    assert!(no_url.backend().links.is_empty());
}
#[test]
fn resolution_commands_commit_only_on_accepted_service_frames() {
    let (mut h, k) = host(&manifest(true));
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 5, 1280 | 720 << 16), Ok(false));
    present(&mut h);
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 5, 1280 | 720 << 16), Ok(true));
    assert!(h.backend().windows.is_empty());
    present(&mut h);
    assert_eq!(h.backend().windows, [WindowCommand::Resize(1280, 720)]);
    begin(&mut h, k, false);
    assert_eq!(request(&mut h, 8, 0), Ok(true));
    assert_eq!(request(&mut h, 6, 0), Ok(true));
    present(&mut h);
    assert_eq!(
        h.backend().windows.last(),
        Some(&WindowCommand::Resize(960, 720))
    );
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 5, 1280 | 720 << 16), Ok(true));
    present(&mut h);
    begin(&mut h, k, true);
    assert_eq!(request(&mut h, 7, 0), Ok(true));
    present(&mut h);
    for _ in 0..302 {
        begin(&mut h, k, false);
        present(&mut h);
    }
    assert_eq!(
        h.backend().windows.last(),
        Some(&WindowCommand::Resize(1280, 720))
    );
    begin(&mut h, k, false);
    assert!(main_services::guest(
        "(loop i32.const 71 i32.const 0 i32.const 8 i32.const 32 i32.const 4 call $call drop br 0)"
    )
    .run(move |op, r, c| h.call(op, r, c))
    .is_err());
}
