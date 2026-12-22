#![allow(dead_code)] // Shared test support, used by separate integration targets.
//! Headless service guest harness. A real Wasm service entry uses the very
//! same session dispatcher as a native port; host observations stay private.
use gamepkg::{
    manifest::Manifest,
    port_host::{wasm::Program, Backend, Frame, Result, Session, WindowCommand},
};
#[derive(Default)]
pub struct Output;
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
pub fn session() -> Session<Output> {
    let mut m = Manifest::parse(include_bytes!("../../examples/minimal/manifest.toml")).unwrap();
    m.permissions.input = false;
    Session::new(m.permissions, Output)
}
pub fn guest(body: &str) -> Program {
    let bytes = wat::parse_str(format!(
        r#"(module
        (import "gamepkg" "gamepkg_port_call" (func $call (param i32 i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1 1)
        (func (export "game_service_entry") {body}))"#
    ))
    .unwrap();
    Program::new(&bytes, 65536).unwrap()
}
