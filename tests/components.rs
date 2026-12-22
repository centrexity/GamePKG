use gamepkg::{hostapi::componentize, port_host::wasm::Program};
fn component(source: &str) -> Vec<u8> {
    componentize(wat::parse_str(source).unwrap()).unwrap()
}
#[test]
fn retired_typed_component_draws_and_trapped_ticks_discard_commands_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module
      (import "gamepkg:engine/host@0.1.0" "draw-rect" (func $rect (param f32 f32 f32 f32 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "tick") (param i32 i64) (result i64)
        f32.const 10 f32.const 20 f32.const 30 f32.const 40 i32.const 0xabcdef12 call $rect drop
        local.get 0 if unreachable end
        local.get 1 i64.const 1 i64.add))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_component_input_permissions_and_deadlines_are_enforced_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module (memory (export "memory") 1)
      (func (export "tick") (param i32 i64) (result i64) local.get 0 i64.extend_i32_u))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
    let bytes = component(
        r#"(module (memory (export "memory") 1)
      (func (export "tick") (param i32 i64) (result i64) (loop $forever br $forever) i64.const 0))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_component_memory_and_unknown_interfaces_are_rejected_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module (memory (export "memory") 257)
      (func (export "tick") (param i32 i64) (result i64) i64.const 0))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
    let bytes = wat::parse_str(
        r#"(component
      (type $f (func)) (import "wasi:cli/run@0.2.0" (func (type $f))))"#,
    )
    .unwrap();
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_canonical_abi_rejects_out_of_bounds_guest_strings_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module
      (import "gamepkg:engine/host@0.1.0" "asset-read" (func $asset (param i32 i32 i32 i32 i32)))
      (memory (export "memory") 1)
      (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 32)
      (func (export "tick") (param i32 i64) (result i64)
        i32.const 70000 i32.const 1 i32.const 0 i32.const 1 i32.const 0 call $asset
        i64.const 0))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_component_recommended_memory_is_advisory_and_hard_limit_stops_growth_cannot_enter_service_runtime(
) {
    let bytes = component(
        r#"(module (memory (export "memory") 2)
      (func (export "tick") (param i32 i64) (result i64) i64.const 42))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
    let bytes = component(
        r#"(module (memory (export "memory") 2)
      (func (export "tick") (param i32 i64) (result i64)
        i32.const 1 memory.grow drop i64.const 0))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_component_user_memory_ceiling_tightens_the_signed_limit_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module (memory (export "memory") 32)
      (func (export "tick") (param i32 i64) (result i64) i64.const 42))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
    let bytes = component(
        r#"(module (memory (export "memory") 16)
      (func (export "tick") (param i32 i64) (result i64) i64.const 42))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_component_sprites_use_the_canonical_pixel_list_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module
      (import "gamepkg:engine/host@0.1.0" "draw-image" (func $image (param f32 f32 f32 f32 i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 1) (data (i32.const 0) "\ff\00\00\ff")
      (func (export "tick") (param i32 i64) (result i64)
        f32.const 0 f32.const 0 f32.const 100 f32.const 100
        i32.const 1 i32.const 1 i32.const 0 i32.const 4 call $image
        i64.extend_i32_u))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_component_sprite_lists_are_bounded_before_host_copy_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module
      (import "gamepkg:engine/host@0.1.0" "draw-image" (func $image (param f32 f32 f32 f32 i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 17)
      (func (export "tick") (param i32 i64) (result i64)
        f32.const 0 f32.const 0 f32.const 100 f32.const 100
        i32.const 512 i32.const 512 i32.const 0 i32.const 1048577 call $image
        i64.extend_i32_u))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn components_cannot_request_filesystem_or_socket_interfaces() {
    for namespace in [
        "wasi:filesystem/types@0.2.0",
        "wasi:sockets/tcp@0.2.0",
        "wasi:sockets/network@0.2.0",
        "gamepkg:engine/filesystem@0.1.0",
    ] {
        let bytes = wat::parse_str(format!(
            r#"(component (type $host (instance)) (import "{namespace}" (instance (type $host))))"#
        ))
        .unwrap();
        assert!(
            Program::new(&bytes, 16 * 1024 * 1024).is_err(),
            "{namespace}"
        );
    }
}
#[test]
fn retired_component_initialization_and_ticks_use_deadlines_without_instruction_budgets_cannot_enter_service_runtime(
) {
    let bytes = component(
        r#"(module (memory (export "memory") 1)
        (func (export "tick") (param i32 i64) (result i64) (local $count i32)
            (loop $again local.get $count i32.const 1 i32.add local.tee $count
                i32.const 1000 i32.lt_u br_if $again) i64.const 42))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
    let bytes = component(
        r#"(module (memory (export "memory") 1)
        (func $start (loop br 0)) (start $start)
        (func (export "tick") (param i32 i64) (result i64) i64.const 0))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}

#[test]
fn retired_unavailable_package_assets_return_none_without_trapping_cannot_enter_service_runtime() {
    let bytes = component(
        r#"(module
        (import "gamepkg:engine/host@0.1.0" "asset-read" (func $read (param i32 i32 i32 i32 i32)))
        (memory (export "memory") 1) (data (i32.const 0) "missing")
        (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32) i32.const 60000)
        (func (export "tick") (param i32 i64) (result i64)
            i32.const 0 i32.const 7 i32.const 0 i32.const 1 i32.const 50000 call $read
            i32.const 50000 i32.load if unreachable end i64.const 42))"#,
    );
    assert!(Program::new(&bytes, 16 * 1024 * 1024).is_err());
}
