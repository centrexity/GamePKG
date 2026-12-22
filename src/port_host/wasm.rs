//! Service-based core WebAssembly, independent of the retired Tick runtime.
//! The only guest import is the same byte-oriented service ABI as native.
#[cfg(target_os = "linux")]
use anyhow::Context;
use anyhow::{ensure, Result};
use wasmtime::{
    Caller, Config, Engine, ExternType, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    ValType,
};

const MAX_WASM: u64 = 32 * 1024 * 1024;
#[cfg(target_os = "linux")]
const MAX_PIPELINES: u64 = 32 * 1024 * 1024;
const PAGE: usize = 65536;
const FUEL: u64 = 100_000_000;
#[cfg(target_os = "linux")]
const ABI: &str = "gamepkg-service-wasm-v1";

struct State<F> {
    dispatch: F,
    limits: StoreLimits,
    calls_since_yield: u32,
}
pub struct Program {
    engine: Engine,
    module: Module,
    memory_limit: usize,
}
impl Program {
    pub fn new(bytes: &[u8], memory_limit: usize) -> Result<Self> {
        ensure!(bytes.len() as u64 <= MAX_WASM, "Wasm module too large");
        ensure!(
            memory_limit >= PAGE && memory_limit % PAGE == 0,
            "invalid Wasm memory budget"
        );
        // No guest execution during instantiation, shared memory, additional
        // memories, or imported resources. Wasmtime validates every instruction.
        let mut memories = 0;
        for payload in wasmparser::Parser::new(0).parse_all(bytes) {
            match payload? {
                wasmparser::Payload::StartSection { .. } => {
                    anyhow::bail!("Wasm start functions are forbidden")
                }
                wasmparser::Payload::MemorySection(section) => {
                    for memory in section {
                        let memory = memory?;
                        memories += 1;
                        ensure!(
                            !memory.shared
                                && !memory.memory64
                                && memory
                                    .maximum
                                    .is_some_and(|max| max <= (memory_limit / PAGE) as u64),
                            "Wasm memory must have a bounded 32-bit maximum"
                        );
                    }
                }
                _ => {}
            }
        }
        ensure!(memories == 1, "exactly one guest memory is required");
        let mut config = Config::new();
        config.consume_fuel(true);
        config.wasm_simd(true);
        config.wasm_relaxed_simd(false);
        config.cranelift_nan_canonicalization(true);
        config.max_wasm_stack(512 * 1024);
        let engine = Engine::new(&config)?;
        let module = Module::new(&engine, bytes)?;
        let mut imports = 0;
        for import in module.imports() {
            imports += 1;
            ensure!(
                import.module() == "gamepkg" && import.name() == "gamepkg_port_call",
                "unapproved Wasm import {}::{}",
                import.module(),
                import.name()
            );
            let ExternType::Func(function) = import.ty() else {
                anyhow::bail!("invalid service import")
            };
            ensure!(
                function.params().len() == 5
                    && function.params().all(|ty| matches!(ty, ValType::I32))
                    && function.results().len() == 1
                    && function.results().all(|ty| matches!(ty, ValType::I32)),
                "incorrect service import signature"
            );
        }
        ensure!(imports <= 1, "duplicate service import");
        let mut entry = false;
        let mut memory = false;
        for export in module.exports() {
            match (export.name(), export.ty()) {
                ("game_service_entry", ExternType::Func(f))
                    if f.params().len() == 0 && f.results().len() == 0 =>
                {
                    entry = true
                }
                ("memory", ExternType::Memory(_)) => memory = true,
                ("__data_end" | "__heap_base", ExternType::Global(g))
                    if g.mutability() == wasmtime::Mutability::Const => {}
                _ => anyhow::bail!("unapproved Wasm export {}", export.name()),
            }
        }
        ensure!(
            entry && memory,
            "Wasm game_main entry and memory are required"
        );
        Ok(Self {
            engine,
            module,
            memory_limit,
        })
    }

    pub fn run<F>(self, dispatch: F) -> Result<()>
    where
        F: FnMut(u32, &[u8], u32) -> super::Result<Vec<u8>> + Send + 'static,
    {
        let limits = StoreLimitsBuilder::new()
            .memory_size(self.memory_limit)
            .instances(1)
            .memories(1)
            .tables(1)
            .table_elements(65536)
            .build();
        let mut store = Store::new(
            &self.engine,
            State {
                dispatch,
                limits,
                calls_since_yield: 0,
            },
        );
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL)?;
        let mut linker = Linker::<State<F>>::new(&self.engine);
        linker.func_wrap(
            "gamepkg",
            "gamepkg_port_call",
            |mut caller: Caller<'_, State<F>>,
             operation: u32,
             request: u32,
             length: u32,
             reply: u32,
             capacity: u32|
             -> i32 {
                // Bound expensive host crossings independently of Wasm instruction fuel.
                // A guest that never yields cannot keep the host busy indefinitely.
                if caller.data().calls_since_yield >= 65536 {
                    let _ = caller.set_fuel(0);
                    return super::Error::Failed as i32;
                }
                caller.data_mut().calls_since_yield += 1;
                let invalid = super::Error::Invalid as i32;
                if length as usize > super::MAX_MESSAGE || capacity as usize > super::MAX_MESSAGE {
                    return invalid;
                }
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return invalid;
                };
                let size = memory.data_size(&caller);
                let valid = |offset: u32, count: u32| {
                    (offset as usize)
                        .checked_add(count as usize)
                        .is_some_and(|end| end <= size)
                };
                if !valid(request, length) || !valid(reply, capacity) {
                    return invalid;
                }
                let mut bytes = vec![0; length as usize];
                if memory.read(&caller, request as usize, &mut bytes).is_err() {
                    return invalid;
                }
                let started = std::time::Instant::now();
                match (caller.data_mut().dispatch)(operation, &bytes, capacity) {
                    Ok(response) if response.len() <= capacity as usize => {
                        if memory
                            .write(&mut caller, reply as usize, &response)
                            .is_err()
                        {
                            return invalid;
                        }
                        // Ordinary queries must not turn an infinite computation into
                        // an unlimited one. Only accepted presentation or a genuinely
                        // blocking host wait can renew a game-owned frame's budget.
                        if matches!(operation, 22 | 70 | 105 | 109)
                            || (operation == 61
                                && started.elapsed() >= std::time::Duration::from_millis(1))
                        {
                            caller.data_mut().calls_since_yield = 0;
                            if caller.set_fuel(FUEL).is_err() {
                                return super::Error::Failed as i32;
                            }
                        }
                        response.len() as i32
                    }
                    Ok(_) => super::Error::Failed as i32,
                    Err(error) => error as i32,
                }
            },
        )?;
        let instance = linker.instantiate(&mut store, &self.module)?;
        instance
            .get_typed_func::<(), ()>(&mut store, "game_service_entry")?
            .call(&mut store, ())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program(wat: &str) -> Result<Program> {
        Program::new(&wat::parse_str(wat)?, PAGE)
    }
    #[test]
    fn bridges_copied_bytes_and_rejects_bad_ranges_before_dispatch() {
        let p = program(r#"(module
            (import "gamepkg" "gamepkg_port_call" (func $call (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1 1)
            (data (i32.const 4) "ABC")
            (func (export "game_service_entry")
                i32.const 9 i32.const -1 i32.const 3 i32.const 4 i32.const 3 call $call
                i32.const -1 i32.ne if unreachable end
                i32.const 9 i32.const 4 i32.const 3 i32.const 65535 i32.const 3 call $call
                i32.const -1 i32.ne if unreachable end
                i32.const 9 i32.const 4 i32.const 3 i32.const 4 i32.const 3 call $call
                i32.const 3 i32.ne if unreachable end
                i32.const 4 i32.load8_u i32.const 88 i32.ne if unreachable end))"#).unwrap();
        p.run(|op, request, cap| {
            assert_eq!((op, request, cap), (9, &b"ABC"[..], 3));
            Ok(b"XYZ".to_vec())
        })
        .unwrap();
    }
    #[test]
    fn denies_tick_wasi_start_and_unbounded_memory() {
        for input in [
            r#"(module (memory (export "memory") 1 1) (func (export "game_tick")))"#,
            r#"(module (import "wasi_snapshot_preview1" "fd_write" (func)) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") 1 1) (func $init) (start $init) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") 1) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") 1 2) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") 1 1 shared) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") i64 1 1) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") 1 1) (memory 1 1) (func (export "game_service_entry")))"#,
            r#"(module (import "gamepkg" "gamepkg_port_call" (func)) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#,
            r#"(module (import "gamepkg" "gamepkg_port_call" (func (param i32 i32 i32 i32 i32) (result i32))) (import "gamepkg" "gamepkg_port_call" (func (param i32 i32 i32 i32 i32) (result i32))) (memory (export "memory") 1 1) (func (export "game_service_entry")))"#,
            r#"(module (memory (export "memory") 1 1) (func (export "game_service_entry")) (func (export "unexpected")))"#,
            r#"(module (memory (export "memory") 1 1) (func (export "game_service_entry") (param i32)))"#,
        ] {
            assert!(program(input).is_err(), "{input}");
        }
    }
    #[test]
    fn oversized_host_reply_does_not_overwrite_guest_memory() {
        let p = program(r#"(module
            (import "gamepkg" "gamepkg_port_call" (func $call (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1 1)
            (data (i32.const 8) "ABC")
            (func (export "game_service_entry")
                i32.const 9 i32.const 0 i32.const 0 i32.const 8 i32.const 1 call $call
                i32.const -3 i32.ne if unreachable end
                i32.const 8 i32.load8_u i32.const 65 i32.ne if unreachable end
                i32.const 9 i32.const 0 i32.const 0 i32.const 8 i32.const 1 call $call
                i32.const -4 i32.ne if unreachable end
                i32.const 8 i32.load8_u i32.const 65 i32.ne if unreachable end))"#).unwrap();
        let mut calls = 0;
        p.run(move |op, request, cap| {
            assert_eq!((op, request, cap), (9, &[][..], 1));
            calls += 1;
            if calls == 1 {
                Ok(b"XY".to_vec())
            } else {
                Err(super::super::Error::Denied)
            }
        })
        .unwrap();
    }
    #[test]
    fn target_declaration_is_signed_opt_in() {
        let base = include_str!("../../tests/fixtures/legacy-minimal/manifest.toml");
        let parse =
            |prefix: &str| crate::manifest::Manifest::parse(format!("{prefix}\n{base}").as_bytes());
        assert!(!parse("native_services = true")
            .unwrap()
            .supports_wasm_services());
        assert!(
            parse("native_services = true\nruntime_targets = [\"native\", \"wasm32\"]")
                .unwrap()
                .supports_wasm_services()
        );
        for prefix in [
            "runtime_targets = [\"native\", \"wasm32\"]",
            "native_services = true\nruntime_targets = [\"wasm32\"]",
            "native_services = true\nruntime_targets = [\"native\", \"native\"]",
            "native_services = true\nnative_service_entry = \"game_tick\"\nruntime_targets = [\"native\", \"wasm32\"]",
        ] { assert!(parse(prefix).is_err(), "{prefix}"); }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires installed Rust wasm32 target and Linux compiler namespace"]
    fn signed_rust_demo_build_and_receipt_roundtrip() {
        let temp = tempfile::tempdir().unwrap();
        let recipe = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/good/wasm-service-demo");
        let path = temp.path().join("fixture.gamepkg");
        crate::pack::pack(&recipe, &path, &[9; 32]).unwrap();
        let root = temp.path().join("library");
        let manifest = crate::registry::install(&root, &path, true).unwrap();
        build(&root, &manifest.id, false).unwrap();
        let verified = crate::registry::installed_verified(&root, &manifest.id).unwrap();
        let p = verify_program(&root, &verified).unwrap();
        // Exercise one actual game frame then close, including timing.
        let mut windows = 0;
        let mut presented = false;
        p.run(move |op, request, _| match op {
            20 => {
                assert_eq!(request.len(), 12);
                Ok(1u64.to_le_bytes().to_vec())
            }
            11 => {
                windows += 1;
                Ok([
                    640u32.to_le_bytes(),
                    480u32.to_le_bytes(),
                    (if windows == 1 { 0u32 } else { 4 }).to_le_bytes(),
                ]
                .concat())
            }
            22 => {
                assert_eq!(request.len(), 40);
                presented = true;
                Ok(vec![])
            }
            60 => Ok([0u64.to_le_bytes(), 1u64.to_le_bytes()].concat()),
            61 => Ok([
                0u64.to_le_bytes().as_slice(),
                1u64.to_le_bytes().as_slice(),
                0u32.to_le_bytes().as_slice(),
            ]
            .concat()),
            21 => {
                assert!(presented);
                Ok(vec![])
            }
            _ => panic!("unexpected service {op}"),
        })
        .unwrap();
        build(&root, &manifest.id, true).unwrap();
        let _ = verify_program(&root, &verified).unwrap();
        assert!(crate::integrity::check(&root, &manifest.id)
            .unwrap()
            .contains("compiled game verified"));
        let cache = cache(&root, &verified.identity.archive_digest, false).unwrap();
        fs::write(cache.join("game.wasm"), b"tampered").unwrap();
        assert!(verify_program(&root, &verified).is_err());
        assert!(crate::integrity::check(&root, &manifest.id)
            .unwrap_err()
            .to_string()
            .contains("Wasm module changed"));
        crate::integrity::fix(&root, &manifest.id).unwrap();
        assert!(verify_program(&root, &verified).is_ok());
    }

    #[cfg(all(feature = "gui", target_os = "linux", target_arch = "x86_64"))]
    #[test]
    #[ignore = "requires installed Rust wasm32 target and Linux compiler namespace"]
    fn signed_rom_data_and_simd_roundtrip() {
        use crate::port_host::{
            owner::{self, Grants},
            Backend, Frame, WindowCommand,
        };
        struct TestBackend(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Backend for TestBackend {
            fn window(&mut self, _: WindowCommand) -> super::super::Result<()> {
                Ok(())
            }
            fn present(&mut self, _: Frame) -> super::super::Result<()> {
                self.0.store(true, std::sync::atomic::Ordering::Relaxed);
                Ok(())
            }
            fn audio(&mut self, _: &[i16], _: u32) -> super::super::Result<()> {
                Ok(())
            }
            fn rumble(&mut self, _: u64, _: u16, _: u16, _: u32) -> super::super::Result<()> {
                Ok(())
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/good/wasm-service-demo");
        let recipe = temp.path().join("recipe");
        fs::create_dir_all(recipe.join("source/src")).unwrap();
        for name in [
            "CREDITS.md",
            "LICENSE",
            "NOTICE",
            "thumbnail.png",
            "source/Cargo.toml",
            "source/Cargo.lock",
        ] {
            fs::copy(fixture.join(name), recipe.join(name)).unwrap();
        }
        let text = fs::read_to_string(fixture.join("manifest.toml"))
            .unwrap()
            .replace(
                "format_version = 1",
                "format_version = 1\nrequires_rom = true",
            )
            + r#"
[game_data]
title = "Synthetic test installation"
[[game_data.layouts]]
directories = ["data"]
paths = ["data/payload.bin"]
min_bytes = 1
max_bytes = 1024
"#;
        fs::write(recipe.join("manifest.toml"), text).unwrap();
        fs::write(recipe.join("source/src/lib.rs"), r#"
pub fn game_main() {
    let grants = match gamepkg::grants() { Ok(v) => v, Err(_) => return };
    let mut rom = 0;
    let mut data = 0;
    for grant in grants { if grant.kind == 3 { rom = grant.id; } if grant.kind == 6 { data = grant.id; } }
    if rom == 0 || data == 0 { return; }
    let view = match gamepkg::file_rom_view(rom, 0, 16) { Ok(v) => v, Err(_) => return };
    let mut bytes = [0u8; 16];
    if gamepkg::file_read(view, 0, &mut bytes) != Ok(16) { return; }
    let a = [bytes[0] as u32, bytes[1] as u32, bytes[2] as u32, bytes[3] as u32];
    if gamepkg::simd_u32x4_add(a,[u32::MAX, 2, 3, 4]) != [0,4,6,8] { return; }
    let b = gamepkg::simd_f32x4_mul([a[0] as f32, a[1] as f32, a[2] as f32, a[3] as f32], [2.0,3.0,4.0,5.0]);
    if b != [2.0, 6.0, 12.0, 20.0] { return; }
    if gamepkg::simd_f32x4_div(b, [2.0,3.0,4.0,5.0]) != [1.0,2.0,3.0,4.0] { return; }
    if gamepkg::simd_u32x4_xor(a,[1,2,3,4]) != [0,0,0,0] { return; }
    if gamepkg::file_write(view,0,&[0]).is_ok() { return; }
    if gamepkg::file_rom_view(rom, 15, 2).is_ok() { return; }
    if gamepkg::file_open(data, true, "payload.bin").is_ok() { return; }
    if gamepkg::file_open(data, false, "../secret.bin").is_ok() { return; }
    if gamepkg::file_open(data, false, "alias.bin").is_ok() { return; }
    let handle = match gamepkg::file_open(data, false, "payload.bin") { Ok(v) => v, Err(_) => return };
    if gamepkg::file_read(handle, 0, &mut bytes) != Ok(4) || &bytes[..4] != b"DATA" { return; }
    if gamepkg::file_close(handle).is_err() || gamepkg::file_close(view).is_err() { return; }
    let _ = gamepkg::present(0x295277ff, &[]);
}
"#).unwrap();
        let package = temp.path().join("fixture.gamepkg");
        crate::pack::pack(&recipe, &package, &[10; 32]).unwrap();
        let root = temp.path().join("library");
        let manifest = crate::registry::install(&root, &package, true).unwrap();
        let installation = temp.path().join("installation");
        fs::create_dir_all(installation.join("data")).unwrap();
        fs::write(installation.join("data/payload.bin"), b"DATA").unwrap();
        fs::write(installation.join("secret.bin"), b"SECRET").unwrap();
        std::os::unix::fs::symlink("../secret.bin", installation.join("data/alias.bin")).unwrap();
        let rom = temp.path().join("test.rom");
        fs::write(&rom, (1u8..=16).collect::<Vec<_>>()).unwrap();
        assert!(crate::rom_selections::open_selected(&root, &manifest, &[]).is_err());
        crate::rom_selections::save(&root, &manifest, &[rom.to_str().unwrap().into()]).unwrap();
        crate::game_data::remember(&root, &manifest, &installation).unwrap();
        for optimized in [false, true] {
            build(&root, &manifest.id, optimized).unwrap();
            let verified = crate::registry::installed_verified(&root, &manifest.id).unwrap();
            let bytes = checked_bytes(&root, &manifest, &verified.identity).unwrap();
            if optimized {
                let mut saw_simd = false;
                for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
                    if let wasmparser::Payload::CodeSectionEntry(body) = payload.unwrap() {
                        let mut reader = body.get_operators_reader().unwrap();
                        while !reader.eof() {
                            saw_simd |= matches!(
                                reader.read().unwrap(),
                                wasmparser::Operator::I32x4Add
                                    | wasmparser::Operator::F32x4Mul
                                    | wasmparser::Operator::F32x4Div
                                    | wasmparser::Operator::V128Xor
                            );
                        }
                    }
                }
                assert!(
                    saw_simd,
                    "optimized SDK must emit actual Wasm SIMD instructions"
                );
            }
            let presented = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let mut host = owner::session(
                &manifest,
                TestBackend(presented.clone()),
                Grants {
                    roms: crate::rom_selections::open_selected(&root, &manifest, &[]).unwrap(),
                    game_data: crate::game_data::open_native_directories(
                        manifest.game_data.as_ref().unwrap(),
                        &crate::game_data::load(&root, &manifest).unwrap().unwrap(),
                    )
                    .unwrap(),
                    ..Default::default()
                },
            )
            .unwrap();
            Program::new(&bytes, LINEAR_MEMORY)
                .unwrap()
                .run(move |op, req, cap| host.call(op, req, cap))
                .unwrap();
            assert!(
                presented.load(std::sync::atomic::Ordering::Relaxed),
                "guest did not complete all checks"
            );
        }
        assert_eq!(
            fs::read(installation.join("data/payload.bin")).unwrap(),
            b"DATA"
        );
        assert_eq!(fs::read(rom).unwrap(), (1u8..=16).collect::<Vec<_>>());
    }

    #[cfg(all(feature = "gui", target_os = "linux", target_arch = "x86_64"))]
    #[test]
    #[ignore = "requires installed Rust wasm32 target, Linux compiler namespace and pinned Slang"]
    fn signed_graphics_receipt_and_tamper_rejection() {
        let temp = tempfile::tempdir().unwrap();
        let project = Path::new(env!("CARGO_MANIFEST_DIR"));
        let fixture = project.join("examples/good/wasm-service-demo");
        let recipe = temp.path().join("recipe");
        fs::create_dir_all(recipe.join("source/src")).unwrap();
        fs::create_dir_all(recipe.join("shaders")).unwrap();
        for name in [
            "CREDITS.md",
            "LICENSE",
            "NOTICE",
            "thumbnail.png",
            "source/Cargo.toml",
            "source/Cargo.lock",
        ] {
            fs::copy(fixture.join(name), recipe.join(name)).unwrap();
        }
        fs::copy(
            project.join("tests/fixtures/windows_native_indexed.rs"),
            recipe.join("source/src/lib.rs"),
        )
        .unwrap();
        fs::copy(
            project.join("tests/fixtures/windows_native_indexed.slang"),
            recipe.join("shaders/scene.slang"),
        )
        .unwrap();
        let text = fs::read_to_string(fixture.join("manifest.toml"))
            .unwrap()
            .replace(
                "native_services = true",
                "native_services = true\nnative_graphics = \"vertex-color-v1\"",
            )
            + r#"
[[shaders]]
source = "shaders/scene.slang"
entry = "vertexMain"
stage = "vertex"
[[shaders]]
source = "shaders/scene.slang"
entry = "fragmentMain"
stage = "fragment"
"#;
        fs::write(recipe.join("manifest.toml"), text).unwrap();
        let package = temp.path().join("fixture.gamepkg");
        crate::pack::pack(&recipe, &package, &[11; 32]).unwrap();
        let root = temp.path().join("library");
        let manifest = crate::registry::install(&root, &package, true).unwrap();
        build(&root, &manifest.id, true).unwrap();
        let verified = crate::registry::installed_verified(&root, &manifest.id).unwrap();
        let checked = checked_build(&root, &manifest, &verified.identity).unwrap();
        let (metadata, payload) = checked.pipelines.unwrap();
        let decoded: Vec<super::super::graphics::Pipeline> =
            serde_json::from_slice(&payload).unwrap();
        assert_eq!(decoded.len(), 1);
        assert_eq!(
            metadata.hashes,
            vec![decoded[0].identity_with_samples(metadata.samples)]
        );
        assert_eq!(metadata.preparation.len(), 1);
        // A signed, optimized guest must actually submit the expected buffer
        // and draw requests through the shared byte ABI. This does not claim
        // hardware rendering; the graphics backend is tested separately.
        let mut buffers = 0u32;
        let mut presented = false;
        let completed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guest_completed = completed.clone();
        Program::new(&checked.bytes, linear_memory(&manifest))
            .unwrap()
            .run(move |op, request, cap| match op {
                100 => {
                    let kind = u32::from_le_bytes(request[..4].try_into().unwrap());
                    assert_eq!(kind, buffers);
                    assert_eq!(request.len(), [132, 28, 68][kind as usize]);
                    assert_eq!(cap, 8);
                    buffers += 1;
                    Ok((buffers as u64).to_le_bytes().to_vec())
                }
                11 => {
                    if presented {
                        guest_completed.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    Ok([
                        640u32.to_le_bytes(),
                        480u32.to_le_bytes(),
                        (if presented { 4u32 } else { 0 }).to_le_bytes(),
                    ]
                    .concat())
                }
                105 => {
                    assert_eq!(buffers, 3);
                    assert_eq!(cap, 0);
                    assert_eq!(
                        &request[..8],
                        &[640u32.to_le_bytes(), 480u32.to_le_bytes()].concat()
                    );
                    assert_eq!(u32::from_le_bytes(request[16..20].try_into().unwrap()), 1);
                    assert_eq!(
                        &request[24..48],
                        &[1u64.to_le_bytes(), 2u64.to_le_bytes(), 3u64.to_le_bytes()].concat()
                    );
                    presented = true;
                    Ok(Vec::new())
                }
                60 => {
                    assert!(presented);
                    Ok([0u64.to_le_bytes(), 1u64.to_le_bytes()].concat())
                }
                61 => Ok([
                    0u64.to_le_bytes().as_slice(),
                    1u64.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                ]
                .concat()),
                _ => panic!("unexpected graphics guest service {op}"),
            })
            .unwrap();
        assert!(completed.load(std::sync::atomic::Ordering::Relaxed));
        let cached = cache(&root, &verified.identity.archive_digest, false).unwrap();
        fs::write(cached.join("pipelines.json"), b"tampered").unwrap();
        assert!(checked_build(&root, &manifest, &verified.identity).is_err());
    }

    #[test]
    fn signed_memory_budget_scales_without_consuming_host_reserve() {
        let mut manifest = crate::manifest::Manifest::parse(include_bytes!(
            "../../examples/good/wasm-service-demo/manifest.toml"
        ))
        .unwrap();
        assert_eq!(linear_memory(&manifest), LINEAR_MEMORY);
        manifest.limits.hard_memory_bytes = 768 * 1024 * 1024 + 1;
        assert_eq!(linear_memory(&manifest), 320 * 1024 * 1024);
        manifest.limits.hard_memory_bytes = 4 * 1024 * 1024 * 1024;
        assert_eq!(linear_memory(&manifest), MAX_LINEAR_MEMORY);
        for limit in [64, 256, 512, 1024] {
            manifest.limits.hard_memory_bytes = (512 + limit) * 1024 * 1024;
            assert!(
                linear_memory(&manifest) as u64 + (64 + 128 + 216 + 2) * 1024 * 1024
                    <= manifest.limits.hard_memory_bytes
            );
        }
    }
    #[test]
    fn cannot_grow_beyond_signed_memory() {
        let p = program(r#"(module (memory (export "memory") 1 1)
            (func (export "game_service_entry") i32.const 1 memory.grow i32.const -1 i32.ne if unreachable end))"#).unwrap();
        p.run(|_, _, _| unreachable!()).unwrap();
    }
    #[test]
    fn bounds_compute_without_host_calls() {
        let p = program(r#"(module (memory (export "memory") 1 1) (func (export "game_service_entry") (loop $loop br $loop)))"#).unwrap();
        assert!(p.run(|_, _, _| unreachable!()).is_err());
    }
}

#[cfg(target_os = "linux")]
use ed25519_dalek::{Signature, Verifier};
#[cfg(target_os = "linux")]
use ed25519_dalek::{Signer, SigningKey};
#[cfg(target_os = "linux")]
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::{fs, io::Write};

fn require(manifest: &crate::manifest::Manifest) -> Result<()> {
    ensure!(
        manifest.supports_wasm_services(),
        "package has not declared wasm32 service support"
    );
    ensure!(
        manifest
            .native_runtime
            .as_ref()
            .is_none_or(|r| r.memory.is_none() && r.workers.is_empty()),
        "Wasm service v1 does not yet qualify native workers or memory regions"
    );
    ensure!(
        !manifest.has_native_graphics()
            || cfg!(all(
                feature = "gui",
                target_os = "linux",
                target_arch = "x86_64"
            )),
        "Wasm graphics build requires the supported desktop edition"
    );
    ensure!(
        !manifest.permissions.network
            && !manifest.permissions.microphone
            && manifest.permissions.files.is_empty(),
        "Wasm service v1 does not yet qualify network, microphone or external picker grants"
    );
    ensure!(
        manifest.limits.hard_memory_bytes >= 512 * 1024 * 1024,
        "Wasm service v1 requires a signed memory budget of at least 512 MiB"
    );
    Ok(())
}
#[cfg(any(target_os = "linux", test))]
const LINEAR_MEMORY: usize = 64 * 1024 * 1024;
#[cfg(any(target_os = "linux", test))]
const MAX_LINEAR_MEMORY: usize = 1024 * 1024 * 1024;
/// Retain the initial host reserve and use additional signed memory for guest
/// linear memory. This is a maximum, not an eagerly allocated buffer.
#[cfg(any(target_os = "linux", test))]
fn linear_memory(manifest: &crate::manifest::Manifest) -> usize {
    let extra = manifest
        .limits
        .hard_memory_bytes
        .saturating_sub(512 * 1024 * 1024);
    let bytes = (LINEAR_MEMORY as u64 + extra).min(MAX_LINEAR_MEMORY as u64) as usize;
    bytes / PAGE * PAGE
}
#[cfg(target_os = "linux")]
fn key(root: &Path, create: bool) -> Result<SigningKey> {
    let path = root.join(".wasm-service-build-key");
    if create && !path.exists() {
        let mut seed = [0; 32];
        crate::random::fill(&mut seed)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&seed)?;
        file.as_file().sync_all()?;
        match file.persist_noclobber(&path) {
            Ok(_) => {}
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.error.into()),
        }
    }
    let seed = crate::files::read_regular(&path, 32, false)?;
    Ok(SigningKey::from_bytes(
        &seed.try_into().ok().context("invalid Wasm cache key")?,
    ))
}
#[cfg(target_os = "linux")]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    abi: String,
    sdk: String,
    archive: String,
    tree: String,
    module: String,
    compiler: String,
    linear_memory_bytes: usize,
    optimized: bool,
    pipelines: Option<PipelineReceipt>,
}
#[cfg(target_os = "linux")]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PipelineReceipt {
    payload: String,
    hashes: Vec<String>,
    samples: u32,
    preparation: Vec<String>,
}
#[cfg(target_os = "linux")]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    receipt: Receipt,
    signature: String,
}
#[cfg(target_os = "linux")]
fn sdk_identity() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        crate::verify::digest(
            format!(
                "{}:{}:{}",
                ABI,
                super::build_identity(),
                include_str!("wasm.rs")
            )
            .as_bytes(),
        )
    })
    .clone()
}
pub fn supported(manifest: &crate::manifest::Manifest) -> bool {
    cfg!(all(
        feature = "gui",
        target_os = "linux",
        target_arch = "x86_64"
    )) && require(manifest).is_ok()
}

#[cfg(target_os = "linux")]
fn cache(root: &Path, archive: &str, create: bool) -> Result<PathBuf> {
    let dir = root.join("builds");
    let package = dir.join(archive);
    let path = package.join("service-wasm-v1");
    for folder in [&dir, &package, &path] {
        if create {
            match fs::create_dir(folder) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
        }
        let metadata = fs::symlink_metadata(folder)?;
        ensure!(
            metadata.is_dir() && !metadata.file_type().is_symlink(),
            "invalid Wasm cache directory"
        );
    }
    Ok(path)
}
#[cfg(target_os = "linux")]
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("cache parent")?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn compile_sources(
    sources: &super::admission::CheckedSources,
    optimized: bool,
) -> Result<(Vec<u8>, String)> {
    use std::os::unix::process::CommandExt;
    let input = tempfile::tempdir()?;
    let output = tempfile::tempdir()?;
    for (name, bytes) in sources.files() {
        if matches!(name, "source/Cargo.toml" | "source/Cargo.lock") {
            continue;
        }
        let relative = name
            .strip_prefix("source/src/")
            .filter(|name| name.ends_with(".rs"))
            .context("invalid Wasm game source")?;
        ensure!(crate::archive::valid_path(relative), "invalid source path");
        let path = input.path().join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, bytes)?;
    }
    let lib = input.path().join("lib.rs");
    let mut source = fs::read_to_string(&lib)?;
    let client = super::CLIENT_SOURCE;
    let start = client
        .find("/// Safe dependency-free generated Rust binding.")
        .context("missing SDK marker")?;
    let end = client
        .find("#[cfg(all(test, unix))]")
        .context("missing SDK end")?;
    source.push_str("\n#[allow(dead_code)] mod gamepkg {const MAX:usize=16*1024*1024;#[link(wasm_import_module=\"gamepkg\")] unsafe extern \"C\" {fn gamepkg_port_call(operation:u32,request:*const u8,length:u32,reply:*mut u8,capacity:u32)->i32;}\n");
    source.push_str(&client[start..end]);
    source.push_str(include_str!("../../engines/native-services/game_state.rs"));
    source.push_str(include_str!("../../engines/native-services/frame2d.rs"));
    source.push_str("\n}\n#[unsafe(export_name=\"game_service_entry\")] pub extern \"C\" fn __gamepkg_entry(){game_main();}\n");
    fs::write(&lib, source)?;
    let sysroot = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()?;
    ensure!(sysroot.status.success(), "Rust toolchain unavailable");
    let sysroot = PathBuf::from(std::str::from_utf8(&sysroot.stdout)?.trim()).canonicalize()?;
    ensure!(
        sysroot
            .join("lib/rustlib/wasm32-unknown-unknown/lib")
            .is_dir(),
        "install the Rust wasm32-unknown-unknown target first"
    );
    let compiler = std::process::Command::new(sysroot.join("bin/rustc"))
        .arg("-vV")
        .output()?;
    ensure!(
        compiler.status.success(),
        "unable to identify Wasm compiler"
    );
    let jobs = super::compiler_jobs::Jobs::new()?;
    let mut command = crate::compiler::command(MAX_WASM);
    unsafe {
        command.pre_exec(|| {
            if libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.stdin(std::process::Stdio::null());
    command.args([
        "bwrap",
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
    ]);
    for path in [
        "/bin",
        "/lib",
        "/lib64",
        "/lib32",
        "/libx32",
        "/etc/ld.so.cache",
    ] {
        if Path::new(path).exists() {
            command.args(["--ro-bind", path, path]);
        }
    }
    command
        .arg("--ro-bind")
        .arg(&sysroot)
        .arg("/rust")
        .arg("--ro-bind")
        .arg(input.path())
        .arg("/source")
        .arg("--bind")
        .arg(output.path())
        .arg("/output");
    jobs.configure(&mut command);
    command.args([
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--setenv",
        "PATH",
        "/rust/bin:/usr/bin:/bin",
        "--chdir",
        "/source",
        "--",
        "/rust/bin/rustc",
        "--edition=2021",
        "--crate-type=cdylib",
        "--crate-name=game_unit",
        "--target=wasm32-unknown-unknown",
        "-C",
        if optimized {
            "target-feature=+simd128"
        } else {
            "target-feature=-simd128"
        },
        "-C",
        "panic=abort",
        "-C",
        "codegen-units=1",
        "-C",
        if optimized {
            "opt-level=3"
        } else {
            "opt-level=2"
        },
        "-C",
        if optimized { "lto=fat" } else { "lto=thin" },
        "-C",
        &format!(
            "link-arg=--max-memory={}",
            linear_memory(sources.manifest())
        ),
        "-o",
        "/output/game.wasm",
        "/source/lib.rs",
    ]);
    let result = crate::compiler::run(&mut command)?;
    jobs.check_diagnostics(&result.stderr)?;
    ensure!(
        result.status.success(),
        "confined Wasm compilation failed: {}",
        result.stderr
    );
    let bytes = crate::files::read_regular(&output.path().join("game.wasm"), MAX_WASM, false)?;
    Ok((bytes, String::from_utf8(compiler.stdout)?))
}

pub fn build(root: &Path, id: &str, optimized: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let _lock = crate::build::BuildChange::acquire(root, id)?;
        let mut package = crate::registry::installed_verified(root, id)?.package;
        let sources = super::admission::CheckedSources::verify(&mut package)?;
        require(sources.manifest())?;
        let (bytes, compiler) = compile_sources(&sources, optimized)?;
        Program::new(&bytes, linear_memory(sources.manifest()))?;
        #[allow(unused_mut)]
        let mut pipelines: Option<(PipelineReceipt, Vec<u8>)> = None;
        #[cfg(all(feature = "gui", target_arch = "x86_64"))]
        if sources.manifest().has_native_graphics() {
            let prepared = super::graphics::prepare_for_manifest(
                root,
                &sources,
                &package,
                &crate::settings::load()?,
            )?
            .context("missing verified Wasm graphics pipeline")?
            .into_payload(&sources)?;
            ensure!(
                prepared.encoded.len() as u64 <= MAX_PIPELINES,
                "Wasm graphics payload exceeds limit"
            );
            pipelines = Some((
                PipelineReceipt {
                    payload: crate::verify::digest(&prepared.encoded),
                    hashes: prepared.hashes,
                    samples: prepared.samples,
                    preparation: prepared.preparation,
                },
                prepared.encoded,
            ));
        }
        let (pipeline_receipt, pipeline_bytes) = match pipelines {
            Some((receipt, bytes)) => (Some(receipt), Some(bytes)),
            None => (None, None),
        };
        let receipt = Receipt {
            abi: ABI.into(),
            sdk: sdk_identity(),
            archive: sources.archive_digest().into(),
            tree: sources.identity().into(),
            module: crate::verify::digest(&bytes),
            compiler,
            linear_memory_bytes: linear_memory(sources.manifest()),
            optimized,
            pipelines: pipeline_receipt,
        };
        let signature = hex::encode(
            key(root, true)?
                .sign(&serde_json::to_vec(&receipt)?)
                .to_bytes(),
        );
        let path = cache(root, sources.archive_digest(), true)?;
        atomic(&path.join("game.wasm"), &bytes)?;
        if let Some(bytes) = pipeline_bytes {
            atomic(&path.join("pipelines.json"), &bytes)?;
        }
        atomic(
            &path.join("receipt.json"),
            &serde_json::to_vec(&Envelope { receipt, signature })?,
        )?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, id, optimized);
        anyhow::bail!("confined Wasm building is currently available only on Linux")
    }
}
#[cfg(target_os = "linux")]
fn checked_build(
    root: &Path,
    manifest: &crate::manifest::Manifest,
    identity: &crate::registry::VerifiedIdentity,
) -> Result<CheckedBuild> {
    require(manifest)?;
    let path =
        cache(root, &identity.archive_digest, false).context("build the wasm32 target first")?;
    let envelope: Envelope = serde_json::from_slice(&crate::files::read_regular(
        &path.join("receipt.json"),
        65536,
        false,
    )?)?;
    let signature = Signature::from_slice(&hex::decode(&envelope.signature)?)?;
    key(root, false)?
        .verifying_key()
        .verify(&serde_json::to_vec(&envelope.receipt)?, &signature)?;
    let receipt = envelope.receipt;
    ensure!(
        receipt.abi == ABI
            && receipt.sdk == sdk_identity()
            && receipt.archive == identity.archive_digest
            && receipt.tree == identity.tree_identity
            && receipt.linear_memory_bytes == linear_memory(manifest),
        "Wasm build receipt is stale or mismatched; rebuild"
    );
    let bytes = crate::files::read_regular(&path.join("game.wasm"), MAX_WASM, false)?;
    ensure!(
        receipt.module == crate::verify::digest(&bytes),
        "Wasm module changed after build"
    );
    ensure!(
        receipt.pipelines.is_some() == manifest.has_native_graphics(),
        "Wasm pipeline receipt does not match signed graphics declaration"
    );
    let pipelines = receipt
        .pipelines
        .map(|metadata| -> Result<_> {
            let payload =
                crate::files::read_regular(&path.join("pipelines.json"), MAX_PIPELINES, false)?;
            ensure!(
                crate::verify::digest(&payload) == metadata.payload,
                "Wasm pipeline payload changed after build"
            );
            ensure!(
                !metadata.hashes.is_empty()
                    && metadata.hashes.len() <= 256
                    && matches!(metadata.samples, 1 | 2 | 4 | 8),
                "invalid signed Wasm pipeline metadata"
            );
            Ok((metadata, payload))
        })
        .transpose()?;
    Ok(CheckedBuild { bytes, pipelines })
}

#[cfg(target_os = "linux")]
struct CheckedBuild {
    bytes: Vec<u8>,
    pipelines: Option<(PipelineReceipt, Vec<u8>)>,
}

#[cfg(all(test, target_os = "linux"))]
fn checked_bytes(
    root: &Path,
    manifest: &crate::manifest::Manifest,
    identity: &crate::registry::VerifiedIdentity,
) -> Result<Vec<u8>> {
    let checked = checked_build(root, manifest, identity)?;
    assert_eq!(checked.pipelines.is_some(), manifest.has_native_graphics());
    Ok(checked.bytes)
}

#[cfg(all(test, target_os = "linux"))]
fn verify_program(root: &Path, verified: &crate::registry::InstalledVerified) -> Result<Program> {
    Program::new(
        &checked_bytes(root, &verified.manifest, &verified.identity)?,
        linear_memory(&verified.manifest),
    )
}

/// Inspect a cache without treating a damaged receipt as an absent build.
pub(crate) fn cache_present(
    root: &Path,
    identity: &crate::registry::VerifiedIdentity,
) -> Result<bool> {
    #[cfg(target_os = "linux")]
    {
        let path = root
            .join("builds")
            .join(&identity.archive_digest)
            .join("service-wasm-v1");
        match path.symlink_metadata() {
            Ok(_) => {
                cache(root, &identity.archive_digest, false)?;
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, identity);
        Ok(false)
    }
}
pub(crate) fn check_cached(
    root: &Path,
    manifest: &crate::manifest::Manifest,
    identity: &crate::registry::VerifiedIdentity,
) -> Result<bool> {
    #[cfg(target_os = "linux")]
    {
        if !manifest.supports_wasm_services() || !cache_present(root, identity)? {
            return Ok(false);
        }
        let build = checked_build(root, manifest, identity)?;
        // Integrity checks authenticate the exact bytes; admission already
        // validates the module at build time, and launch validates it again.
        ensure!(
            !build.bytes.is_empty() && build.pipelines.is_some() == manifest.has_native_graphics(),
            "invalid Wasm build payload"
        );
        Ok(true)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, manifest, identity);
        Ok(false)
    }
}

#[cfg(feature = "gui")]
pub(crate) fn is_built_verified(
    root: &Path,
    manifest: &crate::manifest::Manifest,
    identity: &crate::registry::VerifiedIdentity,
) -> bool {
    #[cfg(target_os = "linux")]
    {
        supported(manifest) && checked_build(root, manifest, identity).is_ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, manifest, identity);
        false
    }
}

pub fn play(
    root: &Path,
    id: &str,
    supplied_roms: &[PathBuf],
    settings: &crate::settings::Settings,
    launch: crate::launch_options::LaunchArgs,
    split: crate::launch_options::SplitArgs,
) -> Result<()> {
    #[cfg(all(feature = "gui", target_os = "linux", target_arch = "x86_64"))]
    {
        use super::{
            owner::{Grants, SaveGrant, VerifiedAssets},
            player,
        };
        settings.validate()?;
        split.validate()?;
        ensure!(
            split.instances() == 1,
            "Wasm split-screen is not yet supported"
        );
        let _lock = crate::build::BuildChange::read(root, id)?;
        let mut verified = crate::registry::installed_authenticated(root, id)?;
        let build = checked_build(root, &verified.manifest, &verified.identity)?;
        let program = Program::new(&build.bytes, linear_memory(&verified.manifest))?;
        let (pipelines, hashes, samples) = match build.pipelines {
            Some((metadata, bytes)) => {
                let pipelines: Vec<super::graphics::Pipeline> = serde_json::from_slice(&bytes)?;
                ensure!(
                    pipelines
                        .iter()
                        .map(|p| p.identity_with_samples(metadata.samples))
                        .eq(metadata.hashes.iter().cloned()),
                    "Wasm pipeline identities differ from signed build"
                );
                (pipelines, metadata.hashes, metadata.samples)
            }
            None => (Vec::new(), Vec::new(), 1),
        };
        let manifest = verified.manifest;
        ensure!(
            manifest.limits.hard_memory_bytes <= settings.memory_ceiling_mib * 1048576,
            "increase the memory ceiling in Settings"
        );
        let assets =
            VerifiedAssets::stage(&mut verified.package, &verified.identity.tree_identity)?;
        let roms = crate::rom_selections::open_selected(root, &manifest, supplied_roms)?;
        let game_data = if let Some(data) = &manifest.game_data {
            let path = crate::game_data::load(root, &manifest)?.context(
                "select the required game-data folder in the library or use --game-data",
            )?;
            crate::game_data::open_native_directories(data, &path)?
        } else {
            Vec::new()
        };
        let grants = Grants {
            roms,
            game_data,
            assets: assets
                .as_ref()
                .map(|a| -> Result<_> {
                    Ok(cap_std::fs::Dir::open_ambient_dir(
                        a.verified_directory(&verified.identity.tree_identity)?,
                        cap_std::ambient_authority(),
                    )?)
                })
                .transpose()?,
            recorded_audio: assets
                .as_ref()
                .and_then(|a| a.recorded_audio())
                .map(|path| crate::archive::Package::open(&path))
                .transpose()?,
            saves: if manifest.permissions.save {
                Some(SaveGrant::open(
                    root,
                    &manifest,
                    manifest.native_save_quota(),
                )?)
            } else {
                None
            },
            ..Default::default()
        };
        let launch = launch.resolved(crate::launch_options::load(root, &manifest)?)?;
        let options = player::Options {
            title: manifest
                .title
                .clone()
                .unwrap_or_else(|| manifest.id.clone()),
            process_memory: linear_memory(&manifest) as u64 + 64 * 1024 * 1024,
            graphics_memory: if pipelines.is_empty() { 64 } else { 128 } * 1024 * 1024,
            samples,
            mute_audio: settings.mute_audio,
            volume: settings.audio_volume,
            fullscreen: launch.fullscreen,
            launch,
            split,
            ..Default::default()
        };
        player::run_local(
            manifest,
            pipelines,
            &hashes,
            grants,
            options,
            || Ok(()),
            move |connection| {
                program.run(move |op, request, cap| connection.call(op, request, cap))
            },
        )?;
        Ok(())
    }
    #[cfg(not(all(feature = "gui", target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = (root, id, supplied_roms, settings, launch, split);
        anyhow::bail!("Wasm desktop play is currently available only on Linux x86_64")
    }
}
