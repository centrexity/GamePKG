//! Port-facing services. Only the host constructs grants or supplies a backend.
//! `Session::call` accepts copied bytes, not game pointers or OS/GPU handles.
pub mod admission;
pub mod audio_streams;
pub mod audit;
pub mod broker;
mod callbacks;
pub mod capture;
#[cfg(any(target_os = "linux", windows))]
mod coff_exclusions;
#[cfg(target_os = "linux")]
mod compiler_jobs;
#[cfg(feature = "gui")]
pub mod controllers;
#[cfg(feature = "gui")]
pub mod desktop;
pub mod diagnostics;
mod filesystem;
mod font_atlas;
#[cfg(feature = "gui")]
pub mod graphics;
mod jaudio;
#[path = "../../engines/native-services/local_runtime.rs"]
pub mod local_runtime;
mod media;
#[cfg(any(target_os = "linux", windows))]
pub mod owner;
#[cfg(feature = "gui")]
pub(crate) mod physical_key;
#[cfg(all(feature = "gui", any(target_os = "linux", windows)))]
pub mod player;
#[cfg(any(target_os = "linux", windows))]
pub mod preparation;
mod presentation;
#[cfg(any(target_os = "linux", windows))]
pub mod process;
mod protocol;
#[cfg(all(
    feature = "gui",
    any(windows, all(target_os = "linux", target_arch = "x86_64"))
))]
mod sdk_source;
#[cfg(test)]
mod tests;
mod thp;
pub mod timing;
pub mod video;
pub mod wasm;
#[cfg(feature = "gui")]
pub mod winit_input;

use crate::manifest::Permissions;
pub use filesystem::Access;
use gamepkg_native_input::Service as Input;
#[cfg(all(feature = "gui", target_os = "linux", target_arch = "x86_64"))]
mod tick_picker;
mod tick_services;
pub use callbacks::{
    AiSnapshot, CallbackEvent, CallbackQueue, CallbackSink, PcmSnapshot, StagedCallbacks,
    ViSnapshot, CALLBACK_EVENT_BYTES, FIRST_OPCODE, KIND_AI, KIND_DAC, KIND_SUBFRAME, KIND_VI,
    LAST_OPCODE, MAX_DAC_FRAMES, OP_CALLBACK_CAPABILITIES, OP_CALLBACK_DRAIN, OP_CALLBACK_PCM_READ,
    OP_CALLBACK_REGISTER, OP_HOST_AI_STATE, OP_HOST_VI_STATE,
};
pub use media::{Backend, Draw, Frame, Image, WindowCommand, WindowState};
pub use protocol::{serve, ABI, MAX_MESSAGE};
/// The launcher stages these audited bindings after checking game source;
/// packages must not supply replacement copies or Cargo dependencies.
pub const CLIENT_SOURCE: &str = include_str!("../../engines/native-services/client.rs");
pub const C_HEADER: &str = include_str!("../../include/gamepkg_port.h");
/// Include in the native recipe/cache receipt along with compiler, target and
/// host binary identities. Changing a service or binding invalidates old kits.
pub fn build_identity() -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for source in [
        C_HEADER,
        CLIENT_SOURCE,
        include_str!("../../engines/native-services/game_state.rs"),
        include_str!("../../engines/native-services/frame2d.rs"),
        include_str!("../../engines/native-services/local_runtime.rs"),
        include_str!("../../engines/native-services/local_memory.rs"),
        include_str!("../../engines/native-services/performance_clock.rs"),
        include_str!("../../engines/native-services/local_timing.rs"),
        include_str!("../../engines/native-services/local_timing_windows.rs"),
        include_str!("../../engines/native-services/local_bindings.rs"),
        include_str!("mod.rs"),
        include_str!("filesystem.rs"),
        include_str!("filesystem/save_metadata.rs"),
        include_str!("filesystem/windows_replace.rs"),
        include_str!("media.rs"),
        include_str!("audio_streams.rs"),
        include_str!("callbacks.rs"),
        include_str!("jaudio.rs"),
        include_str!("presentation.rs"),
        include_str!("video.rs"),
        include_str!("thp.rs"),
        include_str!("font_atlas.rs"),
        include_str!("capture.rs"),
        include_str!("diagnostics.rs"),
        include_str!("../audio/capture.rs"),
        include_str!("protocol.rs"),
        include_str!("tick_services.rs"),
        include_str!("tick_picker.rs"),
        include_str!("../guest_helpers.rs.txt"),
        include_str!("broker.rs"),
        include_str!("timing.rs"),
        include_str!("timing/platform.rs"),
        include_str!("audit.rs"),
        include_str!("admission.rs"),
        include_str!("preparation.rs"),
        include_str!("preparation_local.rs"),
        include_str!("sdk_source.rs"),
        include_str!("../../examples/maintainer/native_service_runtime.rs"),
        include_str!("compiler_jobs.rs"),
        include_str!("coff_exclusions.rs"),
        include_str!("../windows_compiler.rs"),
        include_str!("../compiler.rs"),
        include_str!("../files.rs"),
        include_str!("../archive.rs"),
        include_str!("../manifest.rs"),
        include_str!("../native_config.rs"),
        include_str!("../game_data.rs"),
        include_str!("../../engines/native-services/windows-runner/src/lib.rs"),
        include_str!("../../engines/native-services/windows-runner/src/rom_grants.rs"),
        include_str!("../../engines/native-services/windows-runner/src/sandbox.rs"),
        include_str!("../../engines/native-services/windows-runner/src/worker_pipe.rs"),
        include_str!("../../engines/native-services/windows-runner/src/worker_process.rs"),
        include_str!("../../engines/native/windows-rust.json"),
        include_str!("../../engines/native/windows-compat-tools.json"),
        include_str!("../../engines/native/windows-auditor.json"),
        include_str!("process.rs"),
        include_str!("process_local.rs"),
        include_str!("process_history.rs"),
        include_str!("process_windows.rs"),
        include_str!("../saves.rs"),
        include_str!("owner.rs"),
        include_str!("../../engines/native-services/lockdown.rs"),
        include_str!("desktop.rs"),
        include_str!("graphics.rs"),
        include_str!("graphics/j3d.rs"),
        include_str!("graphics/retained.rs"),
        include_str!("graphics/state.rs"),
        include_str!("graphics/variants.rs"),
        include_str!("graphics/verified.rs"),
        include_str!("graphics/textured.rs"),
        include_str!("graphics/textured_v1.slang"),
        include_str!("graphics/textured_v2.slang"),
        include_str!("winit_input.rs"),
        include_str!("controllers.rs"),
        include_str!("player.rs"),
        include_str!("physical_key.rs"),
        include_str!("../network.rs"),
        include_str!("../network/interfaces.rs"),
        include_str!("../source.rs"),
        include_str!("../host_simd.rs"),
        include_str!("../../vendor/fearless_simd/Cargo.toml"),
        include_str!("../../vendor/fearless_simd/src/lib.rs"),
        include_str!("../../compat/image/Cargo.toml"),
        include_str!("../../compat/image/src/lib.rs"),
        include_str!("../../compat/font/Cargo.toml"),
        include_str!("../../compat/font/src/lib.rs"),
        include_str!("../../compat/zstd/Cargo.toml"),
        include_str!("../../compat/zstd/src/lib.rs"),
        include_str!("../../compat/deflate/Cargo.toml"),
        include_str!("../../compat/deflate/src/lib.rs"),
        include_str!("../../compat/gzip/Cargo.toml"),
        include_str!("../../compat/gzip/src/lib.rs"),
        include_str!("../../compat/zip/Cargo.toml"),
        include_str!("../../compat/zip/src/lib.rs"),
        include_str!("../launch_options.rs"),
        include_str!("../dependencies.rs"),
        include_str!("../build_policy.rs"),
        include_str!("../shaders.rs"),
        include_str!("../shaders/nv2a.rs"),
        include_str!("../../vendor/naga/src/back/wgsl/writer.rs"),
        include_str!("../gpu_vulkan.rs"),
        include_str!("../audio.rs"),
        include_str!("../audio/pcm.rs"),
        include_str!("../../engines/native-input/src/lib.rs"),
        include_str!("../../Cargo.toml"),
        include_str!("../../Cargo.lock"),
        include_str!("../../vendor/wgpu-hal/src/vulkan/adapter.rs"),
        include_str!("../../vendor/wgpu-hal/src/vulkan/command.rs"),
        include_str!("../../vendor/wgpu-hal/src/vulkan/device.rs"),
        include_str!("../../vendor/wgpu-hal/src/vulkan/instance.rs"),
        include_str!("../../vendor/wgpu-hal/src/vulkan/mod.rs"),
        include_str!("../../vendor/wgpu-hal/src/gles/egl.rs"),
    ] {
        hash.update((source.len() as u64).to_le_bytes());
        hash.update(source.as_bytes());
    }
    hex::encode(hash.finalize())
}
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Error {
    Invalid = -1,
    Busy = -2,
    Failed = -3,
    Denied = -4,
    Unsupported = -5,
    /// Replacement is visible, but the subsequent directory flush failed.
    CommittedNotDurable = -6,
}
pub type Result<T> = std::result::Result<T, Error>;

/// One game process, one session. Drop revokes all grants and resources.
/// This object and its backend are never made available to game source.
pub struct Session<B: Backend> {
    backend: B,
    permissions: Permissions,
    files: Arc<std::sync::Mutex<filesystem::Files>>,
    input: Input,
    network: Arc<std::sync::Mutex<crate::network::Service>>,
    images: BTreeMap<u64, Arc<Image>>,
    image_bytes: usize,
    window: WindowState,
    timing: timing::Clock,
    streams: Option<audio_streams::Mixer>,
    jaudio: jaudio::JAudio,
    leases: Vec<Arc<std::fs::File>>,
    diagnostics: diagnostics::Diagnostics,
    launch_options: Option<[u8; 8]>,
    vi_cadence: timing::ViCadence,
    presentation: presentation::Presentation,
    /// Last accepted exact frame number for each logical player.
    rumble_frames: [Option<u64>; 4],
    tick: Option<tick_services::Services>,
    callbacks: CallbackQueue,
    /// One logical u32 ID per callback kind. IDs are globally unique within
    /// the session; zero is never registered.
    callback_ids: [Option<u32>; 5],
    /// Host facts committed transactionally with callback batches. Live
    /// backends may supply more recent snapshots.
    host_vi: Option<ViSnapshot>,
    host_ai: Option<AiSnapshot>,
    /// Bounded host-owned read-ahead workers. Chunk handles never escape.
    thp_streams: thp::Streams,
    /// Host-copied guest atlases with bounds-checked metrics and kerning.
    font_atlases: font_atlas::Atlases,
}
impl<B: Backend> Session<B> {
    pub fn new(permissions: Permissions, backend: B) -> Self {
        let streams = backend.audio_streams();
        let callbacks = backend.callback_sink().unwrap_or_default();
        let files = Arc::new(std::sync::Mutex::new(filesystem::Files::default()));
        let reader: Arc<dyn thp::ReaderFactory> =
            Arc::new(thp::FilesReaderFactory::new(files.clone()));
        let thp_streams = thp::Streams::new(reader);
        Self {
            network: Arc::new(std::sync::Mutex::new(crate::network::Service::new(
                permissions.clone(),
            ))),
            permissions,
            backend,
            files,
            input: Input::new(),
            images: BTreeMap::new(),
            image_bytes: 0,
            window: WindowState::default(),
            timing: timing::Clock::new(),
            streams,
            jaudio: jaudio::JAudio::default(),
            leases: Vec::new(),
            diagnostics: diagnostics::Diagnostics::default(),
            launch_options: None,
            vi_cadence: timing::vi_cadence(timing::VI_NTSC).unwrap(),
            presentation: presentation::Presentation::default(),
            rumble_frames: [None; 4],
            tick: None,
            callbacks,
            callback_ids: [None; 5],
            host_vi: None,
            host_ai: None,
            thp_streams,
            font_atlases: font_atlas::Atlases::default(),
        }
    }
    /// Host-only capability grant. Paths never cross the game-facing protocol.
    /// Writable roots require the signed save permission.
    pub fn grant_directory(&mut self, directory: cap_std::fs::Dir, access: Access) -> Result<u64> {
        if matches!(access, Access::Save | Access::PreviousSave) && !self.permissions.save {
            return Err(Error::Denied);
        }
        self.files
            .lock()
            .map_err(|_| Error::Failed)?
            .grant_directory(directory, access)
    }
    /// An already opened, user-selected regular ROM. Reads stay in place and
    /// use 64-bit offsets. No path, writable operation or image copy is exposed.
    pub fn grant_rom(&mut self, file: std::fs::File) -> Result<u64> {
        self.files
            .lock()
            .map_err(|_| Error::Failed)?
            .grant_rom(file)
    }
    /// Host-only Linux disposable RAM cache, separately charged before launch.
    /// No persistent path, directory traversal or game-side allocation request.
    pub fn grant_volatile_cache(&mut self, bytes: u64) -> Result<u64> {
        self.files
            .lock()
            .map_err(|_| Error::Failed)?
            .grant_volatile(bytes)
    }
    /// Revoke a mount and every open handle derived from it.
    pub fn revoke(&mut self, grant: u64) -> Result<()> {
        self.files.lock().map_err(|_| Error::Failed)?.revoke(grant)
    }
    /// Host policy revocation stops capture and discards pending microphone
    /// data. Output audio/network permissions do not confer capture access.
    pub fn revoke_microphone(&mut self) {
        self.permissions.microphone = false;
        self.backend.revoke_capture();
    }
    pub fn grant_save_quota(&mut self, directory: cap_std::fs::Dir, bytes: u64) -> Result<u64> {
        if !self.permissions.save {
            return Err(Error::Denied);
        }
        self.files
            .lock()
            .map_err(|_| Error::Failed)?
            .grant_save_quota(directory, bytes)
    }
    /// Trusted device adapters feed the existing shared service per session.
    /// Games can only query snapshots/events through the protocol.
    pub fn input_backend(&mut self) -> &mut Input {
        &mut self.input
    }
    /// Observations come from the actual host window, never from a game request.
    pub fn observe_window(&mut self, state: WindowState) {
        self.input.focus(state.focused && !state.closed);
        if state.closed {
            if let Some(frame) = self.tick.as_mut() {
                frame.files.shutdown();
            }
            self.timing.close();
            self.backend.revoke_capture();
            if let Some(streams) = &self.streams {
                streams.close();
            }
        } else if state != self.window {
            let _ = self.timing.wake();
        }
        self.window = state;
    }
    /// Host-only drain of this session's numeric events and count evicted since
    /// the previous drain. No game API reads host logs or other sessions.
    pub fn take_diagnostics(&mut self) -> (Vec<diagnostics::Event>, u64) {
        self.diagnostics.take()
    }
    /// Read-only bounded numeric summary for existing host error reporting.
    pub fn diagnostic_summary(&self) -> String {
        self.diagnostics.summary()
    }

    /// Host-only registration of a logical callback ID. Opcode 185 is wired
    /// later by the main agent; guests never supply pointers or handles.
    ///
    /// `kind` must be 1 (VI retrace), 2 (DAC mix), 3 (AI/DSP mix) or 4
    /// (subframe). `logical_id` must be nonzero and globally unique in this
    /// session: an ID already registered for a different kind is rejected with
    /// `Busy`. Re-registering the same `(kind, logical_id)` is idempotent.
    pub fn register_callback(&mut self, kind: u32, logical_id: u32) -> Result<()> {
        if !(callbacks::KIND_VI..=callbacks::KIND_SUBFRAME).contains(&kind) || logical_id == 0 {
            return Err(Error::Invalid);
        }
        if self
            .callback_ids
            .iter()
            .enumerate()
            .any(|(other, registered)| other != kind as usize && *registered == Some(logical_id))
        {
            return Err(Error::Busy);
        }
        self.callback_ids[kind as usize] = Some(logical_id);
        Ok(())
    }

    /// Opcode 186 reply: `supported_mask u32, active_mask u32,
    /// max_dac_frames u32, reserved u32`. `reserved` bit 0 reports queue
    /// overflow; all other bits are zero.
    pub fn callback_capabilities(&self) -> [u8; 16] {
        let mut active = 0u32;
        for kind in callbacks::KIND_VI..=callbacks::KIND_SUBFRAME {
            if self.callback_ids[kind as usize].is_some() {
                active |= 1 << kind;
            }
        }
        let reserved = u32::from(self.callbacks.overflowed());
        [
            callbacks::supported_mask().to_le_bytes(),
            active.to_le_bytes(),
            MAX_DAC_FRAMES.to_le_bytes(),
            reserved.to_le_bytes(),
        ]
        .concat()
        .try_into()
        .unwrap()
    }

    /// Opcode 187 reply: `present_field u64, parity u32, standard u32,
    /// present_ns u64, source_flags u32, reserved u32`.
    pub fn host_vi_state(&self) -> [u8; 32] {
        let mut snapshot = self
            .host_vi
            .or_else(|| self.backend.host_vi_state())
            .unwrap_or_default();
        if snapshot.standard == 0 {
            snapshot.standard = self.vi_cadence.standard;
        }
        let mut reply = Vec::with_capacity(32);
        reply.extend_from_slice(&snapshot.present_field.to_le_bytes());
        reply.extend_from_slice(&snapshot.parity.to_le_bytes());
        reply.extend_from_slice(&snapshot.standard.to_le_bytes());
        reply.extend_from_slice(&snapshot.present_ns.to_le_bytes());
        reply.extend_from_slice(&snapshot.source_flags.to_le_bytes());
        reply.extend_from_slice(&0u32.to_le_bytes());
        reply.try_into().unwrap()
    }

    /// Opcode 188 reply: `output_rate_hz u32, dac_rate_hz u32,
    /// running_streams u32, flags u32, mixed_frames u64, consumed_samples u64`.
    pub fn host_ai_state(&self) -> [u8; 32] {
        let mut snapshot = self
            .host_ai
            .or_else(|| self.backend.host_ai_state())
            .unwrap_or_default();
        if snapshot.dac_rate_hz == 0 {
            snapshot.dac_rate_hz = timing::dac_timing(self.vi_cadence.standard)
                .map(|timing| timing.sample_rate)
                .unwrap_or(32_028);
        }
        let mut reply = Vec::with_capacity(32);
        reply.extend_from_slice(&snapshot.output_rate_hz.to_le_bytes());
        reply.extend_from_slice(&snapshot.dac_rate_hz.to_le_bytes());
        reply.extend_from_slice(&snapshot.running_streams.to_le_bytes());
        reply.extend_from_slice(&snapshot.flags.to_le_bytes());
        reply.extend_from_slice(&snapshot.mixed_frames.to_le_bytes());
        reply.extend_from_slice(&snapshot.consumed_samples.to_le_bytes());
        reply.try_into().unwrap()
    }

    /// Host-derived VI field and DAC sample cursor for THP read-ahead headers.
    pub(super) fn thp_timing(&self) -> (u64, u64) {
        let vi = self.host_vi_state();
        let ai = self.host_ai_state();
        let field = u64::from_le_bytes(vi[..8].try_into().unwrap());
        let dac_sample = u64::from_le_bytes(ai[24..32].try_into().unwrap());
        (field, dac_sample)
    }

    /// Opcode 189 reply: zero or more fixed 40-byte records. `capacity` is a
    /// byte budget; insufficient capacity or `max_records == 0` is rejected
    /// before any record is removed. Kinds with no registered logical ID are
    /// consumed but not exposed. VI precedes DAC/AI at equal logical time.
    pub fn callback_drain(&mut self, max_records: u32, capacity: usize) -> Result<Vec<u8>> {
        if max_records == 0 || capacity < CALLBACK_EVENT_BYTES {
            return Err(Error::Invalid);
        }
        let limit = (capacity / CALLBACK_EVENT_BYTES).min(max_records as usize);
        let ids = self.callback_ids;
        let records = self
            .callbacks
            .drain_resolved(limit, |kind| ids.get(kind as usize).copied().flatten());
        let mut reply = Vec::with_capacity(records.len() * CALLBACK_EVENT_BYTES);
        for record in records {
            reply.extend_from_slice(&record);
        }
        Ok(reply)
    }

    /// Opcode 190 reply: 28-byte header `{seq u64, sample_rate u32,
    /// channels u32, frames u32, flags u32, reserved u32}` followed by
    /// interleaved stereo PCM16LE. Unknown/expired sequence is `Denied`.
    pub fn callback_pcm_read(&self, seq: u32, max_frames: u32, capacity: usize) -> Result<Vec<u8>> {
        if !(1..=MAX_DAC_FRAMES).contains(&max_frames) {
            return Err(Error::Invalid);
        }
        let needed = 28usize
            .checked_add((max_frames as usize).checked_mul(4).ok_or(Error::Busy)?)
            .ok_or(Error::Busy)?;
        if capacity < needed {
            return Err(Error::Invalid);
        }
        self.callbacks.pcm_read(seq, max_frames)
    }

    /// Host-only overflow acknowledgement for the capability bit.
    pub fn callback_overflow(&self) -> bool {
        self.callbacks.overflowed()
    }

    /// Stage host facts and callback events locally, precheck capacity, then
    /// commit queue/PCM state and session-visible snapshots only as one batch.
    /// A refused commit leaves the queue, PCM store and session counters intact.
    pub fn commit_callbacks(
        &mut self,
        events: Vec<CallbackEvent>,
        pcm: Option<PcmSnapshot>,
        vi: Option<ViSnapshot>,
        ai: Option<AiSnapshot>,
    ) -> Result<()> {
        let staged = self.callbacks.stage(events, pcm)?;
        self.callbacks.commit(staged)?;
        if let Some(vi) = vi {
            self.host_vi = Some(vi);
        }
        if let Some(ai) = ai {
            self.host_ai = Some(ai);
        }
        Ok(())
    }

    /// The trusted launcher enables file picking only when it has a picker
    /// provider. The guest cannot enable this capability itself.
    pub fn enable_user_files(&mut self) {
        if let Some(frame) = self.tick.as_mut() {
            frame.files.enable();
        }
    }
    /// Host-only retrieval after successful presentation.
    pub fn take_user_file_job(&mut self) -> Option<crate::user_files::Job> {
        self.tick.as_mut()?.files.take_job()
    }
    /// Host-only committed achievement indices, delivered once per session.
    #[cfg(feature = "gui")]
    pub fn take_achievements(&mut self) -> Vec<u32> {
        self.tick
            .as_mut()
            .map_or_else(Vec::new, |frame| frame.take_achievements())
    }
    pub fn backend(&mut self) -> &mut B {
        &mut self.backend
    }
    /// Clone for the private connection worker and host event-loop wakeups.
    pub fn timing(&self) -> timing::Clock {
        self.timing.clone()
    }
    pub fn worker_services(&self) -> broker::Services {
        broker::Services {
            timing: self.timing.clone(),
            files: self.files.clone(),
            network: (self.network.clone(), self.permissions.network),
            leases: self.leases.clone(),
        }
    }
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    pub(super) fn hold_lease(&mut self, file: Arc<std::fs::File>) {
        self.leases.push(file);
    }
    pub fn call(&mut self, operation: u32, request: &[u8], capacity: u32) -> Result<Vec<u8>> {
        if request.len() > MAX_MESSAGE || capacity as usize > MAX_MESSAGE {
            return Err(Error::Invalid);
        }
        let reply = protocol::dispatch(self, operation, request, capacity as usize)?;
        if reply.len() > capacity as usize {
            return Err(Error::Failed);
        }
        Ok(reply)
    }
}

// IDs are not reused by another resource/session in this host process. No
// generation wraparound can turn a stale file or texture handle into a new one.
#[allow(deprecated)] // Rust 1.89 has fetch_update, before the try_update rename.
fn identifier() -> Result<u64> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |id| id.checked_add(1),
    )
    .map_err(|_| Error::Failed)
}
impl<B: Backend> Drop for Session<B> {
    fn drop(&mut self) {
        self.timing.close();
        self.backend.revoke_capture();
        if let Some(streams) = &self.streams {
            streams.close();
        }
    }
}
