use gamepkg::{
    manifest::Manifest,
    port_host::{wasm::Program, Backend, Frame, Result, Session, WindowCommand},
};
use std::sync::{Arc, Mutex};
pub type Captured = Arc<Mutex<Vec<(u32, Vec<i16>)>>>;
pub struct Output(pub Captured);
impl Backend for Output {
    fn window(&mut self, _: WindowCommand) -> Result<()> {
        Ok(())
    }
    fn present(&mut self, _: Frame) -> Result<()> {
        Ok(())
    }
    fn audio(&mut self, samples: &[i16], channels: u32) -> Result<()> {
        self.0.lock().unwrap().push((channels, samples.to_vec()));
        Ok(())
    }
    fn rumble(&mut self, _: u64, _: u16, _: u16, _: u32) -> Result<()> {
        Ok(())
    }
}
pub fn run(body: &str, allowed: bool) -> (anyhow::Result<()>, Captured) {
    let mut manifest =
        Manifest::parse(include_bytes!("../../examples/minimal/manifest.toml")).unwrap();
    manifest.permissions.audio = allowed;
    let captured = Captured::default();
    let mut host = Session::new(manifest.permissions, Output(captured.clone()));
    let code = wat::parse_str(format!(
        r#"(module
        (import "gamepkg" "gamepkg_port_call" (func $call (param i32 i32 i32 i32 i32) (result i32)))
        (memory (export "memory") 1 1)
        (data (i32.const 0) "\01\00\00\00\00\40\00\c0")
        (data (i32.const 16) "\02\00\00\00\ff\7f\00\80\00\40\00\c0")
        (func (export "game_service_entry") {body}))"#
    ))
    .unwrap();
    let result = Program::new(&code, 65536)
        .unwrap()
        .run(move |op, bytes, cap| host.call(op, bytes, cap));
    (result, captured)
}
