#![cfg(any(target_os = "linux", windows))]
#[path = "support/main_services.rs"]
mod main_services;
#[path = "support/window_main.rs"]
mod window_main;
use gamepkg::manifest::UserFile;
use window_main::{begin, host, manifest, present};
fn file_manifest(grant: bool) -> gamepkg::manifest::Manifest {
    let mut m = manifest(true);
    if grant {
        m.permissions.files = vec![UserFile {
            id: "patterns".into(),
            title: "Pattern".into(),
            extensions: vec!["txt".into()],
            max_bytes: 1024,
            read: true,
            write: true,
        }];
    }
    m
}
#[test]
fn raw_abi_checks_memory_before_consuming_a_player_gesture() {
    let (mut h, k) = host(&file_manifest(true));
    begin(&mut h, k, true);
    assert!(h.call(74, &[0; 8], 4).is_err());
    present(&mut h);
    h.enable_user_files();
    begin(&mut h, k, false);
    assert!(h.call(74, &[0; 8], 4).is_err());
    present(&mut h);
    begin(&mut h, k, true);
    // Malformed/undersized output can't consume the gesture.
    assert!(h.call(74, &[0; 8], 3).is_err());
    assert_eq!(h.call(74, &[0; 8], 4).unwrap(), 1u32.to_le_bytes());
    assert!(h.take_user_file_job().is_none());
    present(&mut h);
    assert_eq!(h.take_user_file_job().unwrap().policy.id, "patterns");
    assert!(h.take_user_file_job().is_none());
}
#[test]
fn trapping_guest_never_commits_staged_file_dialogs() {
    let (mut h, k) = host(&file_manifest(true));
    h.enable_user_files();
    begin(&mut h, k, true);
    assert!(h.call(74, &[0; 8], 4).is_ok());
    assert!(h.take_user_file_job().is_none());
    assert!(main_services::guest("unreachable")
        .run(move |op, r, c| h.call(op, r, c))
        .is_err());
    let (mut h, k) = host(&file_manifest(true));
    h.enable_user_files();
    begin(&mut h, k, true);
    assert!(h.call(74, &[0; 8], 4).is_ok());
    present(&mut h);
    assert_eq!(h.take_user_file_job().unwrap().handle, 1);
}
#[test]
fn unsigned_file_access_is_denied_even_after_host_enablement() {
    let (mut h, k) = host(&file_manifest(false));
    h.enable_user_files();
    begin(&mut h, k, true);
    assert!(h.call(74, &[0; 8], 4).is_err());
    present(&mut h);
    assert!(h.take_user_file_job().is_none());
}
