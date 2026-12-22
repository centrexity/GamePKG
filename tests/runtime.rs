//! Regression tests against the service-based guest entry, not the retired
//! host-dispatched tick ABI. Raw modules stand in for untrusted compiled games.
use gamepkg::port_host::{
    wasm::Program, Backend, Frame, Result, Session, WindowCommand, WindowState,
};
const PAGE: usize = 65536;
const IMPORT: &str = r#"(import "gamepkg" "gamepkg_port_call" (func $call (param i32 i32 i32 i32 i32) (result i32)))"#;
fn program(body: &str, pages: usize, limit: usize) -> anyhow::Result<Program> {
    Program::new(&wat::parse_str(format!(r#"(module {IMPORT} (memory (export "memory") {pages} {pages}) (func (export "game_service_entry") {body}))"#)).unwrap(), limit)
}
fn no_calls(_: u32, _: &[u8], _: u32) -> Result<Vec<u8>> {
    panic!("unexpected host call")
}
#[derive(Default)]
struct Output;
impl Backend for Output {
    fn window(&mut self, _: WindowCommand) -> Result<()> {
        Ok(())
    }
    fn present(&mut self, _: Frame) -> Result<()> {
        Ok(())
    }
    fn audio(&mut self, _: &[i16], _: u32) -> Result<()> {
        Ok(())
    }
    fn rumble(&mut self, _: u64, _: u16, _: u16, _: u32) -> Result<()> {
        Ok(())
    }
}
#[test]
fn executes_service_guest_and_enforces_input_permission() {
    for allowed in [true, false] {
        let mut permissions =
            gamepkg::manifest::Manifest::parse(include_bytes!("../examples/minimal/manifest.toml"))
                .unwrap()
                .permissions;
        permissions.input = allowed;
        let mut session = Session::new(permissions, Output);
        session.observe_window(WindowState {
            focused: true,
            ..Default::default()
        });
        let keyboard = session.input_backend().connect(1, 1, 123).unwrap();
        assert!(session.input_backend().submit(gamepkg_native_input::Event {
            device: keyboard,
            kind: 1,
            code: 4,
            ..Default::default()
        }));
        let body = format!("i32.const 40 i32.const 0 i32.const 0 i32.const 16 i32.const 80 call $call i32.const {} if unreachable end", if allowed { "0 i32.le_s" } else { "-4 i32.ne" });
        program(&body, 1, PAGE)
            .unwrap()
            .run(move |op, req, cap| session.call(op, req, cap))
            .unwrap();
    }
}
#[test]
fn rejects_ambient_imports_and_missing_entrypoints() {
    for namespace in ["wasi_snapshot_preview1", "env", "network"] {
        let bytes = wat::parse_str(format!(r#"(module (import "{namespace}" "fd_write" (func)) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#)).unwrap();
        assert!(Program::new(&bytes, PAGE).is_err());
    }
    let bytes = wat::parse_str(r#"(module (memory (export "memory") 1 1))"#).unwrap();
    assert!(Program::new(&bytes, PAGE).is_err());
}
#[test]
fn deadlines_stop_infinite_guest_loops_and_start_functions() {
    assert!(program("(loop br 0)", 1, PAGE)
        .unwrap()
        .run(no_calls)
        .is_err());
    let bytes = wat::parse_str(r#"(module (memory (export "memory") 1 1) (func $start (loop br 0)) (start $start) (func (export "game_service_entry")))"#).unwrap();
    assert!(Program::new(&bytes, PAGE).is_err());
}
#[test]
fn memory_limits_reject_initial_and_growing_memory() {
    assert!(program("", 2, PAGE).is_err());
    // Wasm memory.grow reports failure without mapping additional memory.
    program("i32.const 1 memory.grow i32.const -1 i32.ne if unreachable end memory.size i32.const 1 i32.ne if unreachable end", 1, PAGE).unwrap().run(no_calls).unwrap();
}
#[test]
fn successful_query_loops_cannot_renew_execution_budget() {
    let start = std::time::Instant::now();
    let result = program(
        "(loop i32.const 60 i32.const 0 i32.const 0 i32.const 0 i32.const 16 call $call drop br 0)",
        1,
        PAGE,
    )
    .unwrap()
    .run(|op, _, _| {
        assert_eq!(op, 60);
        Ok(vec![0; 16])
    });
    assert!(result.is_err());
    assert!(start.elapsed().as_secs() < 10);
}
#[test]
fn recommended_memory_does_not_reduce_the_enforced_hard_limit() {
    let manifest =
        gamepkg::manifest::Manifest::parse(include_bytes!("fixtures/legacy-minimal/manifest.toml"))
            .unwrap();
    let hard = manifest.limits.hard_memory_bytes as usize;
    let pages = hard / PAGE;
    program("", pages, hard).unwrap().run(no_calls).unwrap();
    assert!(program("", pages + 1, hard).is_err());
}
#[test]
fn user_memory_ceiling_and_execution_budget_are_enforced() {
    let settings = gamepkg::settings::Settings {
        memory_ceiling_mib: 1,
        ..Default::default()
    };
    let ceiling = settings.memory_ceiling_mib as usize * 1048576;
    assert!(program("", 32, ceiling).is_err());
    program("", 1, ceiling).unwrap().run(no_calls).unwrap();
    assert!(program("(loop br 0)", 1, ceiling)
        .unwrap()
        .run(no_calls)
        .is_err());
}
#[test]
fn scoped_service_import_checks_guest_ranges_and_rejects_unknown_api() {
    program("i32.const 2 i32.const -1 i32.const 1 i32.const 0 i32.const 1 call $call i32.const -1 i32.ne if unreachable end i32.const 2 i32.const 65535 i32.const 1024 i32.const 0 i32.const 1 call $call i32.const -1 i32.ne if unreachable end i32.const 2 i32.const 0 i32.const 1 i32.const 2147483647 i32.const 65536 call $call i32.const -1 i32.ne if unreachable end", 1, PAGE).unwrap().run(no_calls).unwrap();
    for operation in ["open_file", "asset_read"] {
        let bytes = wat::parse_str(format!(r#"(module (import "gamepkg" "{operation}" (func)) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#)).unwrap();
        assert!(Program::new(&bytes, PAGE).is_err());
    }
}
#[test]
fn filesystem_and_network_imports_are_denied_before_guest_start() {
    for (namespace, operation) in [
        ("wasi_snapshot_preview1", "path_open"),
        ("wasi_snapshot_preview1", "fd_read"),
        ("wasi_snapshot_preview1", "sock_open"),
        ("wasi_snapshot_preview1", "sock_connect"),
        ("env", "open"),
        ("env", "connect"),
        ("gamepkg", "fs_read"),
        ("gamepkg", "network_connect"),
        ("gamepkg", "path_open"),
    ] {
        let bytes = wat::parse_str(format!(r#"(module (import "{namespace}" "{operation}" (func)) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#)).unwrap();
        assert!(
            Program::new(&bytes, PAGE).is_err(),
            "{namespace}/{operation}"
        );
    }
    for resource in ["(memory 1)", "(global i32)", "(table 1 funcref)"] {
        let bytes = wat::parse_str(format!(r#"(module (import "gamepkg" "asset_read" {resource}) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#)).unwrap();
        assert!(Program::new(&bytes, PAGE).is_err(), "{resource}");
    }
}
#[test]
fn old_instruction_budget_is_ignored_and_new_manifests_omit_it() {
    let mut manifest =
        gamepkg::manifest::Manifest::parse(include_bytes!("../examples/minimal/manifest.toml"))
            .unwrap();
    manifest.limits.legacy_execution_budget = Some(1);
    program("(local $i i32) (loop $again local.get $i i32.const 1 i32.add local.tee $i i32.const 1000 i32.lt_u br_if $again) local.get $i i32.const 1000 i32.ne if unreachable end", 1, PAGE).unwrap().run(no_calls).unwrap();
    assert!(!toml::to_string(&manifest).unwrap().contains("fuel"));
}
