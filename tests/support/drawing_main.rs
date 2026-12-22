#![allow(dead_code)] // Shared test support, used by separate integration targets.
use gamepkg::{
    manifest::Manifest,
    port_host::{wasm::Program, Backend, Frame, Result, Session, WindowCommand},
};
use std::sync::{Arc, Mutex};
pub struct Output(pub Arc<Mutex<Vec<Frame>>>);
impl Backend for Output {
    fn window(&mut self, _: WindowCommand) -> Result<()> {
        Ok(())
    }
    fn present(&mut self, frame: Frame) -> Result<()> {
        self.0.lock().unwrap().push(frame);
        Ok(())
    }
    fn audio(&mut self, _: &[i16], _: u32) -> Result<()> {
        Ok(())
    }
    fn rumble(&mut self, _: u64, _: u16, _: u16, _: u32) -> Result<()> {
        Ok(())
    }
}
pub fn session() -> (Session<Output>, Arc<Mutex<Vec<Frame>>>) {
    let manifest = Manifest::parse(include_bytes!("../../examples/minimal/manifest.toml")).unwrap();
    let frames = Arc::new(Mutex::new(Vec::new()));
    (
        Session::new(manifest.permissions, Output(frames.clone())),
        frames,
    )
}
pub fn run(body: &str, mut host: Session<Output>) -> anyhow::Result<()> {
    let bytes = wat::parse_str(format!(
        r#"(module
    (import "gamepkg" "gamepkg_port_call" (func $call (param i32 i32 i32 i32 i32) (result i32)))
    (memory (export "memory") 1 1)
    (data (i32.const 0) "\01\00\00\00\01\00\00\00\ff\00\00\ff")
    (func (export "game_service_entry") {body}))"#
    ))
    .unwrap();
    Program::new(&bytes, 65536)?.run(move |op, r, c| host.call(op, r, c))
}
pub fn solid_frame(count: usize) -> Vec<u8> {
    let mut packet = 0x102030ffu32.to_le_bytes().to_vec();
    packet.extend((count as u32).to_le_bytes());
    for _ in 0..count {
        packet.extend(0xabcdef12u64.to_le_bytes());
        for word in [10f32, 20., 30., 40.] {
            packet.extend(word.to_le_bytes());
        }
        for word in [0u32, u32::MAX, 8, 0, 0, 0, 0] {
            packet.extend(word.to_le_bytes());
        }
    }
    packet
}
pub fn image_draw(id: u64, shader: u32, linear: bool, x: f32) -> Vec<u8> {
    let mut out = id.to_le_bytes().to_vec();
    for value in [x, 0., 2., 1.] {
        out.extend(value.to_le_bytes());
    }
    out.extend(u32::from(linear).to_le_bytes());
    out.extend(shader.to_le_bytes());
    out
}
