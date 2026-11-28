//! Host-owned real-timing callbacks. Only copied numeric facts enter this
//! module: no function pointer, native handle, guest thread or unsafe escape
//! hatch crosses the service boundary. Guest code later sends a logical u32 ID
//! and audited host/generated code dispatches the corresponding local action.
//!
//! One drained record is fixed at 40 bytes:
//! `kind u32, logical_id u32, seq u64, host_ns u64, field_or_sample u64,
//! value0 u32, value1 u32`. Sequence numbers are host-assigned and monotonic.
//! Records whose 1 ms logical-time bucket matches are ordered by kind so a VI
//! retrace is always before a DAC/AI mix.

use super::{Error, Result};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};

/// Bytes in one drained callback record.
pub const CALLBACK_EVENT_BYTES: usize = 40;
/// One GameCube DAC DMA block. Also the largest PCM snapshot.
pub const MAX_DAC_FRAMES: u32 = 560;
/// Default bounded event queue depth.
pub const CALLBACK_CAPACITY: usize = 256;
/// Default bounded PCM snapshot count.
pub const PCM_SNAPSHOT_CAPACITY: usize = 8;

/// Final opcode allocation owned by this work. The protocol/client/header
/// wiring is supplied by the main agent; these constants document the map.
pub const OP_CALLBACK_REGISTER: u32 = 185;
pub const OP_CALLBACK_CAPABILITIES: u32 = 186;
pub const OP_HOST_VI_STATE: u32 = 187;
pub const OP_HOST_AI_STATE: u32 = 188;
pub const OP_CALLBACK_DRAIN: u32 = 189;
pub const OP_CALLBACK_PCM_READ: u32 = 190;
pub const FIRST_OPCODE: u32 = OP_CALLBACK_REGISTER;
pub const LAST_OPCODE: u32 = OP_CALLBACK_PCM_READ;

pub const KIND_VI: u32 = 1;
pub const KIND_DAC: u32 = 2;
pub const KIND_AI: u32 = 3;
pub const KIND_SUBFRAME: u32 = 4;

const SUPPORTED_MASK: u32 =
    (1 << KIND_VI) | (1 << KIND_DAC) | (1 << KIND_AI) | (1 << KIND_SUBFRAME);
const PCM_HEADER_BYTES: usize = 28;
const PCM_FRAME_BYTES: usize = 4; // stereo PCM16LE
const LOGICAL_BUCKET_NS: u64 = 1_000_000;

/// One host observation. All fields survive the wire round trip unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackEvent {
    pub kind: u32,
    pub logical_id: u32,
    pub seq: u64,
    pub host_ns: u64,
    pub field_or_sample: u64,
    pub value0: u32,
    pub value1: u32,
}

impl CallbackEvent {
    fn validate(&self) -> Result<()> {
        if !(KIND_VI..=KIND_SUBFRAME).contains(&self.kind) {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    /// Fixed 40-byte wire layout, field order exactly as documented above.
    pub(crate) fn to_wire(self) -> [u8; CALLBACK_EVENT_BYTES] {
        debug_assert!(self.validate().is_ok());
        let mut bytes = [0u8; CALLBACK_EVENT_BYTES];
        bytes[0..4].copy_from_slice(&self.kind.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.logical_id.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.seq.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.host_ns.to_le_bytes());
        bytes[24..32].copy_from_slice(&self.field_or_sample.to_le_bytes());
        bytes[32..36].copy_from_slice(&self.value0.to_le_bytes());
        bytes[36..40].copy_from_slice(&self.value1.to_le_bytes());
        bytes
    }
    #[cfg(test)]
    fn from_wire(bytes: &[u8; CALLBACK_EVENT_BYTES]) -> Self {
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let double = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        Self {
            kind: word(0),
            logical_id: word(4),
            seq: double(8),
            host_ns: double(16),
            field_or_sample: double(24),
            value0: word(32),
            value1: word(36),
        }
    }
    fn logical_bucket(&self) -> u64 {
        self.host_ns / LOGICAL_BUCKET_NS
    }
}

fn kind_priority(kind: u32) -> u8 {
    match kind {
        KIND_VI => 0,
        KIND_DAC => 1,
        KIND_AI => 2,
        KIND_SUBFRAME => 3,
        _ => 4,
    }
}

fn insert_ordered(events: &mut VecDeque<CallbackEvent>, event: CallbackEvent) {
    let key = (event.logical_bucket(), kind_priority(event.kind), event.seq);
    let position = events
        .iter()
        .position(|stored| {
            (
                stored.logical_bucket(),
                kind_priority(stored.kind),
                stored.seq,
            ) > key
        })
        .unwrap_or(events.len());
    events.insert(position, event);
}

/// Bounded interleaved stereo snapshot of mixed PCM. `samples` is PCM16LE
/// host i16 data, two channels per frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcmSnapshot {
    pub seq: u32,
    pub sample_rate_hz: u32,
    pub channels: u32,
    pub frames: u32,
    pub flags: u32,
    pub samples: Vec<i16>,
}

impl PcmSnapshot {
    /// Accepts mono or stereo source frames and always stores stereo PCM.
    pub fn new(
        seq: u32,
        sample_rate_hz: u32,
        channels: u32,
        frames: u32,
        flags: u32,
        samples: &[i16],
    ) -> Result<Self> {
        if !(8_000..=192_000).contains(&sample_rate_hz)
            || !(1..=2).contains(&channels)
            || !(1..=MAX_DAC_FRAMES).contains(&frames)
        {
            return Err(Error::Invalid);
        }
        let expected = frames as usize * channels as usize;
        if samples.len() != expected {
            return Err(Error::Invalid);
        }
        let stereo = if channels == 1 {
            let mut interleaved = Vec::with_capacity(expected * 2);
            for sample in samples {
                interleaved.extend([*sample, *sample]);
            }
            interleaved
        } else {
            samples.to_vec()
        };
        Ok(Self {
            seq,
            sample_rate_hz,
            channels: 2,
            frames,
            flags,
            samples: stereo,
        })
    }
    fn validate(&self) -> Result<()> {
        if self.channels != 2
            || !(1..=MAX_DAC_FRAMES).contains(&self.frames)
            || self.samples.len() != self.frames as usize * 2
            || !(8_000..=192_000).contains(&self.sample_rate_hz)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn read(&self, max_frames: u32) -> Vec<u8> {
        let frames = self.frames.min(max_frames) as usize;
        let mut bytes = Vec::with_capacity(PCM_HEADER_BYTES + frames * PCM_FRAME_BYTES);
        bytes.extend(u64::from(self.seq).to_le_bytes());
        bytes.extend(self.sample_rate_hz.to_le_bytes());
        bytes.extend(self.channels.to_le_bytes());
        bytes.extend((frames as u32).to_le_bytes());
        bytes.extend(self.flags.to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        for sample in &self.samples[..frames * 2] {
            bytes.extend(sample.to_le_bytes());
        }
        bytes
    }
}

/// Host VI facts observed at the actual present site.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViSnapshot {
    pub present_field: u64,
    pub parity: u32,
    pub standard: u32,
    pub present_ns: u64,
    pub source_flags: u32,
}

/// Host AI facts observed at the actual audio mix site.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AiSnapshot {
    pub output_rate_hz: u32,
    pub dac_rate_hz: u32,
    pub running_streams: u32,
    pub flags: u32,
    pub mixed_frames: u64,
    pub consumed_samples: u64,
}

struct QueueState {
    events: VecDeque<CallbackEvent>,
    capacity: usize,
    overflowed: bool,
    next_seq: u64,
    pcm: VecDeque<PcmSnapshot>,
    pcm_capacity: usize,
    next_pcm_seq: u32,
}

/// Events and PCM snapshots accepted together or not at all.
pub struct StagedCallbacks {
    events: Vec<CallbackEvent>,
    pcm: Option<PcmSnapshot>,
}

/// Thread-safe handle used by real-time host sites. It is cloneable and never
/// carries a pointer, handle or reference into the guest.
#[derive(Clone)]
pub struct CallbackQueue(Arc<Mutex<QueueState>>);

/// Alias used where a host timing site only pushes facts.
pub type CallbackSink = CallbackQueue;

impl Default for CallbackQueue {
    fn default() -> Self {
        Self::new(CALLBACK_CAPACITY, PCM_SNAPSHOT_CAPACITY)
    }
}

impl CallbackQueue {
    pub fn new(capacity: usize, pcm_capacity: usize) -> Self {
        Self(Arc::new(Mutex::new(QueueState {
            events: VecDeque::with_capacity(capacity),
            capacity,
            overflowed: false,
            next_seq: 1,
            pcm: VecDeque::with_capacity(pcm_capacity),
            pcm_capacity,
            next_pcm_seq: 1,
        })))
    }
    pub fn sink(&self) -> CallbackSink {
        self.clone()
    }
    /// True when a host timing site was refused by bounded capacity.
    pub fn overflowed(&self) -> bool {
        self.0.lock().map(|state| state.overflowed).unwrap_or(true)
    }
    /// Host-only acknowledgement after the overflow has been reported.
    pub fn clear_overflow(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.overflowed = false;
        }
    }
    /// Non-mutating view of the next PCM sequence, so an event can refer to a
    /// snapshot that is committed atomically with it.
    pub fn peek_pcm_seq(&self) -> u32 {
        self.0.lock().map(|state| state.next_pcm_seq).unwrap_or(0)
    }
    /// Monotonic host clock shared by every real present/audio site.
    pub fn host_ns() -> u64 {
        host_monotonic_ns()
    }
    pub fn stage(
        &self,
        events: Vec<CallbackEvent>,
        pcm: Option<PcmSnapshot>,
    ) -> Result<StagedCallbacks> {
        for event in &events {
            event.validate()?;
        }
        if let Some(snapshot) = &pcm {
            snapshot.validate()?;
        }
        let mut state = self.0.lock().map_err(|_| Error::Failed)?;
        if events.len() > state.capacity.saturating_sub(state.events.len()) {
            state.overflowed = true;
            return Err(Error::Busy);
        }
        if pcm.is_some() && state.next_pcm_seq == u32::MAX {
            state.overflowed = true;
            return Err(Error::Busy);
        }
        Ok(StagedCallbacks { events, pcm })
    }
    /// Commit a previously staged batch. Capacity is rechecked under one
    /// lock; no event, PCM snapshot or sequence counter moves on failure.
    pub fn commit(&self, staged: StagedCallbacks) -> Result<()> {
        for event in &staged.events {
            event.validate()?;
        }
        if let Some(snapshot) = &staged.pcm {
            snapshot.validate()?;
        }
        let mut state = self.0.lock().map_err(|_| Error::Failed)?;
        if staged.events.len() > state.capacity.saturating_sub(state.events.len()) {
            state.overflowed = true;
            return Err(Error::Busy);
        }
        if staged.pcm.is_some() && state.next_pcm_seq == u32::MAX {
            state.overflowed = true;
            return Err(Error::Busy);
        }
        let next = state
            .next_seq
            .checked_add(staged.events.len() as u64)
            .ok_or(Error::Busy)?;
        let base = state.next_seq;
        for (index, mut event) in staged.events.into_iter().enumerate() {
            event.seq = base + index as u64;
            insert_ordered(&mut state.events, event);
        }
        if let Some(mut snapshot) = staged.pcm {
            snapshot.seq = state.next_pcm_seq;
            state.next_pcm_seq = state.next_pcm_seq.saturating_add(1);
            if state.pcm.len() == state.pcm_capacity {
                state.pcm.pop_front();
            }
            state.pcm.push_back(snapshot);
        }
        state.next_seq = next;
        Ok(())
    }
    /// Atomic convenience for a single real-time site.
    pub fn commit_batch(&self, events: &[CallbackEvent], pcm: Option<PcmSnapshot>) -> Result<()> {
        let staged = self.stage(events.to_vec(), pcm)?;
        self.commit(staged)
    }
    pub fn try_push(&self, event: CallbackEvent) -> Result<()> {
        self.commit_batch(&[event], None)
    }
    pub fn try_push_batch(&self, events: &[CallbackEvent]) -> Result<()> {
        self.commit_batch(events, None)
    }
    /// Drain at most `max` records, resolving each kind to a registered
    /// logical ID. Events for kinds with no registration are consumed but not
    /// exposed to the guest. Capacity was prechecked by the caller.
    pub fn drain_resolved<F>(&self, max: usize, resolve: F) -> Vec<[u8; CALLBACK_EVENT_BYTES]>
    where
        F: Fn(u32) -> Option<u32>,
    {
        let Ok(mut state) = self.0.lock() else {
            return Vec::new();
        };
        let count = max.min(state.events.len());
        let mut result = Vec::with_capacity(count);
        for mut event in state.events.drain(..count) {
            if let Some(logical_id) = resolve(event.kind) {
                event.logical_id = logical_id;
                result.push(event.to_wire());
            }
        }
        result
    }
    pub fn pcm_read(&self, seq: u32, max_frames: u32) -> Result<Vec<u8>> {
        if !(1..=MAX_DAC_FRAMES).contains(&max_frames) {
            return Err(Error::Invalid);
        }
        let state = self.0.lock().map_err(|_| Error::Failed)?;
        state
            .pcm
            .iter()
            .find(|snapshot| snapshot.seq == seq)
            .map(|snapshot| snapshot.read(max_frames))
            .ok_or(Error::Denied)
    }
}

/// Shared monotonic host nanoseconds. No wall-clock read and no guest clock.
pub fn host_monotonic_ns() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(Instant::now);
    start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
}

pub(crate) fn supported_mask() -> u32 {
    SUPPORTED_MASK
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: u32, host_ns: u64, field: u64) -> CallbackEvent {
        CallbackEvent {
            kind,
            logical_id: 0,
            seq: 0,
            host_ns,
            field_or_sample: field,
            value0: 1,
            value1: 2,
        }
    }

    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn wire_record_is_40_bytes_and_preserves_every_field() {
        assert_eq!(CALLBACK_EVENT_BYTES, 40);
        let original = CallbackEvent {
            kind: KIND_VI,
            logical_id: u32::MAX,
            seq: u64::MAX,
            host_ns: u64::MAX,
            field_or_sample: u64::MAX,
            value0: 0x12345678,
            value1: 0x9abcdef0,
        };
        assert_eq!(original.validate(), Ok(()));
        let bytes = original.to_wire();
        assert_eq!(bytes.len(), 40);
        assert_eq!(CallbackEvent::from_wire(&bytes), original);
        for bad in [0, 5, u32::MAX] {
            assert_eq!(
                CallbackEvent {
                    kind: bad,
                    ..original
                }
                .validate(),
                Err(Error::Invalid)
            );
        }
        assert_send_sync::<CallbackEvent>();
        assert_send_sync::<CallbackQueue>();
        assert_send_sync::<PcmSnapshot>();
    }

    #[test]
    fn equal_logical_time_places_retrace_before_mix_and_keeps_sequence() {
        let queue = CallbackQueue::new(8, 2);
        // Deliberately push the later-priority event first.
        queue.try_push(event(KIND_DAC, 10_500_000, 3)).unwrap();
        queue.try_push(event(KIND_VI, 10_900_000, 4)).unwrap();
        queue.try_push(event(KIND_AI, 11_000_000, 5)).unwrap();
        let drained = queue.drain_resolved(8, |kind| Some(kind + 100));
        let kinds = drained
            .iter()
            .map(|bytes| u32::from_le_bytes(bytes[0..4].try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(kinds, [KIND_VI, KIND_DAC, KIND_AI]);
        let ids = drained
            .iter()
            .map(|bytes| u32::from_le_bytes(bytes[4..8].try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(ids, [101, 102, 103]);
        let mut seqs = drained
            .iter()
            .map(|bytes| u64::from_le_bytes(bytes[8..16].try_into().unwrap()))
            .collect::<Vec<_>>();
        seqs.sort_unstable();
        assert_eq!(seqs, [1, 2, 3]);
        let fields = drained
            .iter()
            .map(|bytes| u64::from_le_bytes(bytes[24..32].try_into().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(fields, [4, 3, 5]);
    }

    #[test]
    fn overflow_is_explicit_and_a_refused_batch_advances_nothing() {
        let queue = CallbackQueue::new(2, 1);
        assert!(!queue.overflowed());
        assert_eq!(
            queue.try_push_batch(&[
                event(KIND_VI, 1, 1),
                event(KIND_DAC, 2, 2),
                event(KIND_AI, 3, 3),
            ]),
            Err(Error::Busy)
        );
        assert!(queue.overflowed());
        assert!(queue.drain_resolved(8, Some).is_empty());
        queue.clear_overflow();
        queue.try_push(event(KIND_VI, 4, 4)).unwrap();
        queue.try_push(event(KIND_DAC, 5, 5)).unwrap();
        assert_eq!(queue.try_push(event(KIND_AI, 6, 6)), Err(Error::Busy));
        let drained = queue.drain_resolved(8, Some);
        assert_eq!(drained.len(), 2);
        assert_eq!(u64::from_le_bytes(drained[0][8..16].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(drained[1][8..16].try_into().unwrap()), 2);
    }

    #[test]
    fn pcm_snapshots_are_stereo_bounded_and_seq_scoped() {
        let queue = CallbackQueue::new(4, 2);
        let first = queue.peek_pcm_seq();
        let snapshot = PcmSnapshot::new(first, 48_000, 1, 2, 3, &[100, -100]).unwrap();
        assert_eq!(snapshot.channels, 2);
        assert_eq!(snapshot.samples, [100, 100, -100, -100]);
        let event = CallbackEvent {
            kind: KIND_DAC,
            logical_id: 0,
            seq: 0,
            host_ns: host_monotonic_ns(),
            field_or_sample: 2,
            value0: 1,
            value1: first,
        };
        queue.commit_batch(&[event], Some(snapshot)).unwrap();
        let bytes = queue.pcm_read(first, 2).unwrap();
        assert_eq!(bytes.len(), 28 + 2 * 4);
        assert_eq!(&bytes[0..8], &u64::from(first).to_le_bytes());
        assert_eq!(&bytes[8..12], &48_000u32.to_le_bytes());
        assert_eq!(&bytes[12..16], &2u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &2u32.to_le_bytes());
        assert_eq!(&bytes[20..24], &3u32.to_le_bytes());
        assert_eq!(&bytes[28..30], &100i16.to_le_bytes());
        assert_eq!(&bytes[30..32], &100i16.to_le_bytes());
        assert_eq!(&bytes[32..34], &(-100i16).to_le_bytes());
        assert_eq!(&bytes[34..36], &(-100i16).to_le_bytes());
        assert_eq!(queue.pcm_read(first, 1).unwrap().len(), 28 + 4);
        assert_eq!(queue.pcm_read(first.wrapping_sub(1), 2), Err(Error::Denied));
        assert_eq!(queue.pcm_read(first, 0), Err(Error::Invalid));
        assert_eq!(
            queue.pcm_read(first, MAX_DAC_FRAMES + 1),
            Err(Error::Invalid)
        );

        let second = queue.peek_pcm_seq();
        queue
            .commit_batch(
                &[],
                Some(PcmSnapshot::new(second, 48_000, 2, 1, 0, &[7, -7]).unwrap()),
            )
            .unwrap();
        let third = queue.peek_pcm_seq();
        queue
            .commit_batch(
                &[],
                Some(PcmSnapshot::new(third, 48_000, 2, 1, 0, &[8, -8]).unwrap()),
            )
            .unwrap();
        assert_eq!(queue.pcm_read(first, 2), Err(Error::Denied));
        assert!(queue.pcm_read(second, 1).is_ok());
        assert!(queue.pcm_read(third, 1).is_ok());
    }

    #[test]
    fn staged_facts_move_only_after_the_whole_batch_is_accepted() {
        let queue = CallbackQueue::new(2, 1);
        let staged = queue
            .stage(
                vec![event(KIND_VI, 1, 1), event(KIND_DAC, 2, 2)],
                Some(PcmSnapshot::new(9, 48_000, 2, 1, 0, &[1, 2]).unwrap()),
            )
            .unwrap();
        // A competing push fills the queue before the staged commit.
        queue.try_push(event(KIND_AI, 3, 3)).unwrap();
        assert_eq!(queue.commit(staged), Err(Error::Busy));
        assert_eq!(queue.drain_resolved(8, Some).len(), 1);
        assert_eq!(queue.peek_pcm_seq(), 1);
        assert!(queue.overflowed());
    }
}
