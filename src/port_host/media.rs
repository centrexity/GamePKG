use super::{
    callbacks::{AiSnapshot, CallbackSink, ViSnapshot},
    Result,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub focused: bool,
    pub closed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    Fullscreen(bool),
    CursorVisible(bool),
    CursorLocked(bool),
    Resize(u32, u32),
    Close,
}
/// Immutable copied RGBA8 texture. No backend texture, device or surface leaks.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
pub struct Draw {
    pub image: Option<Arc<Image>>,
    pub solid: Option<u32>,
    pub rect: [f32; 4],
    pub linear: bool,
    pub clip: Option<[f32; 4]>,
    pub circle: bool,
    pub straight: bool,
    /// Index in the host's verified compiled shader set, not arbitrary source.
    pub shader: Option<u32>,
}
pub struct Frame {
    pub clear: u32,
    pub draws: Vec<Draw>,
}

/// Implemented only by audited GamePKG backend code. Never by package code.
/// Calls return Busy for backpressure; they must not silently discard audio or
/// present only a prefix of a frame. No callbacks execute inside a global lock.
pub trait Backend {
    fn capture(&mut self, _operation: u32, _request: &[u8], _capacity: usize) -> Result<Vec<u8>> {
        Err(super::Error::Unsupported)
    }
    fn revoke_capture(&mut self) {}
    fn audio_streams(&self) -> Option<super::audio_streams::Mixer> {
        None
    }
    /// Shared host queue for real present/audio timing sites. Default test
    /// backends have none, so all callback state is safely empty.
    fn callback_sink(&self) -> Option<CallbackSink> {
        None
    }
    /// Numeric facts from the actual presented frame path.
    fn host_vi_state(&self) -> Option<ViSnapshot> {
        None
    }
    /// Numeric facts from the actual audio output callback.
    fn host_ai_state(&self) -> Option<AiSnapshot> {
        None
    }
    /// Audited host GPU service; the default cannot accept native 3D commands.
    fn graphics(&mut self, _operation: u32, _request: &[u8], _capacity: usize) -> Result<Vec<u8>> {
        Err(super::Error::Unsupported)
    }
    fn tick_begin(&mut self) -> Result<()> {
        Ok(())
    }
    fn tick_finish(&mut self) -> Result<()> {
        Ok(())
    }
    fn tick_audio(&mut self, _operation: u32, _name: &str, _value: u32) -> bool {
        false
    }
    fn tick_homepage(&mut self, _url: String) {}
    fn texture_limit(&self) -> u32 {
        8192
    }
    fn window(&mut self, command: WindowCommand) -> Result<()>;
    fn shader_count(&self) -> u32 {
        0
    }
    fn present(&mut self, frame: Frame) -> Result<()>;
    /// Interleaved signed PCM16 at 48 kHz; channels is 1 or 2. Output only.
    fn audio(&mut self, samples: &[i16], channels: u32) -> Result<()>;
    /// The selected shared device identity, never a physical XInput slot.
    fn rumble(&mut self, device: u64, low: u16, high: u16, milliseconds: u32) -> Result<()>;
    /// One exact VI-field pulse. The protocol rejects duplicate/out-of-order
    /// frame numbers before reaching the backend. The default backend rounds
    /// only the effect duration; the frame identity itself stays exact.
    fn rumble_frame(&mut self, device: u64, low: u16, high: u16, period_ns: u64) -> Result<()> {
        let milliseconds = period_ns
            .saturating_add(500_000)
            .checked_div(1_000_000)
            .unwrap_or(0)
            .clamp(1, 10_000) as u32;
        self.rumble(device, low, high, milliseconds)
    }
}
