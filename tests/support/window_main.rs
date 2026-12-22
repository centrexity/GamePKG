#![allow(dead_code)] // Shared test support, used by separate integration targets.
use gamepkg::{
    manifest::Manifest,
    port_host::{owner, Backend, Frame, Result, Session, WindowCommand, WindowState},
};
#[derive(Default)]
pub struct Output {
    pub windows: Vec<WindowCommand>,
    pub links: Vec<String>,
}
impl Backend for Output {
    fn window(&mut self, c: WindowCommand) -> Result<()> {
        self.windows.push(c);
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
    fn tick_homepage(&mut self, url: String) {
        self.links.push(url);
    }
}
pub fn manifest(input: bool) -> Manifest {
    let mut manifest =
        Manifest::parse(include_bytes!("../../examples/minimal/manifest.toml")).unwrap();
    manifest.permissions.input = input;
    manifest
}
pub fn host(manifest: &Manifest) -> (Session<Output>, u64) {
    let mut host = owner::session(manifest, Output::default(), Default::default()).unwrap();
    host.observe_window(WindowState {
        width: 960,
        height: 720,
        focused: true,
        ..Default::default()
    });
    let keyboard = host.input_backend().connect(1, 1, 123).unwrap();
    host.input_backend().drain(2048);
    (host, keyboard)
}
pub fn begin(host: &mut Session<Output>, keyboard: u64, gesture: bool) {
    if gesture {
        use gamepkg_native_input::Event;
        host.input_backend().submit(Event {
            device: keyboard,
            kind: 2,
            code: 40,
            ..Default::default()
        });
        host.input_backend().submit(Event {
            device: keyboard,
            kind: 1,
            code: 40,
            ..Default::default()
        });
    }
    host.call(40, &[], 40 * 32).unwrap();
}
pub fn present(host: &mut Session<Output>) {
    host.call(70, &[0; 8], 0).unwrap();
}
pub fn request(host: &mut Session<Output>, op: u32, value: u32) -> Result<bool> {
    host.call(71, &[op.to_le_bytes(), value.to_le_bytes()].concat(), 4)
        .map(|b| b == 1u32.to_le_bytes())
}
