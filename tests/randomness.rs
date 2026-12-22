#[path = "support/main_services.rs"]
mod main_services;
use main_services::{guest, session};
#[test]
fn service_random_values_preserve_all_64_bits_without_permissions() {
    let samples = std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
    let result = samples.clone();
    let mut host = session();
    guest(
        r#"(local $i i32) (loop $again
        i32.const 68 i32.const 0 i32.const 0 i32.const 8 i32.const 8 call $call
        i32.const 8 i32.ne if unreachable end
        local.get $i i32.const 1 i32.add local.tee $i i32.const 128 i32.lt_u br_if $again)"#,
    )
    .run(move |op, req, cap| {
        let bytes = host.call(op, req, cap)?;
        samples
            .lock()
            .unwrap()
            .insert(u64::from_le_bytes(bytes.as_slice().try_into().unwrap()));
        Ok(bytes)
    })
    .unwrap();
    let samples = result.lock().unwrap();
    assert_eq!(samples.len(), 128);
    assert!(samples.iter().any(|value| value >> 63 != 0));
    assert!(samples.iter().any(|value| value >> 63 == 0));
}
#[test]
fn random_host_calls_remain_subject_to_the_game_deadline() {
    let mut host = session();
    assert!(guest(
        "(loop i32.const 68 i32.const 0 i32.const 0 i32.const 8 i32.const 8 call $call drop br 0)"
    )
    .run(move |op, req, cap| host.call(op, req, cap))
    .is_err());
}
