//! Session-owned PCM streams. Device consumption is distinct from physical
//! playback; cancellation cannot recall samples already handed to a driver.
use super::{
    callbacks::{self, host_monotonic_ns, CallbackEvent, CallbackSink, PcmSnapshot},
    identifier, Error, Result,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};
pub(crate) const MIX_RATE: u32 = 48_000;
/// One bounded subframe callback every 1/240 s of real mixed audio.
const SUBFRAME_DIVISOR: u64 = MIX_RATE as u64 / 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Mono,
    Stereo,
    Surround51,
}
impl Layout {
    pub fn channels(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
            Self::Surround51 => 6,
        }
    }
    fn decode(value: u32) -> Result<Self> {
        match value {
            0 => Ok(Self::Mono),
            1 => Ok(Self::Stereo),
            2 => Ok(Self::Surround51),
            _ => Err(Error::Unsupported),
        }
    }
}
struct Stream {
    layout: Layout,
    rate: u32,
    phase: i32,
    current: [i16; 6],
    queue: VecDeque<[i16; 6]>,
    capacity: usize,
    charge: u64,
    running: bool,
    gain: u32,
    submitted: u64,
    consumed: u64,
    cancelled: u64,
}
impl Stream {
    fn frame(&mut self) -> [i16; 6] {
        // Hold each source frame for its duration on the 48 kHz mixer clock.
        // Carry fractional timing across ticks without rounding to whole frames.
        if self.phase <= 0 {
            let Some(frame) = self.queue.pop_front() else {
                self.phase = 0;
                return [0; 6];
            };
            self.current = frame;
            self.consumed += 1;
            self.phase += MIX_RATE as i32;
        }
        self.phase -= self.rate as i32;
        self.current
    }
}
struct State {
    closed: bool,
    used: u64,
    streams: BTreeMap<u64, Stream>,
    recording: Option<Recording>,
    callback: Option<CallbackSink>,
    device_rate: u32,
    mixed_frames: u64,
    subframe_ticks: u64,
    subframes: u64,
    dac_stage: Vec<i16>,
}
struct Recording {
    id: u64,
    capacity: usize,
    charge: u64,
    queue: VecDeque<[i16; 2]>,
    overflowed: bool,
}
#[derive(Clone)]
pub struct Mixer {
    state: Arc<Mutex<State>>,
    layout: Layout,
    budget: u64,
}
impl Mixer {
    /// Output layout is a HOST declaration of actual speaker order, never
    /// inferred from a game's request or merely from device channel count.
    /// 5.1 order: FL,FR,FC,LFE,BL,BR. No implicit 5.1-to-stereo downmix.
    pub fn new(layout: Layout, budget: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                closed: false,
                used: 0,
                streams: BTreeMap::new(),
                recording: None,
                callback: None,
                device_rate: MIX_RATE,
                mixed_frames: 0,
                subframe_ticks: 0,
                subframes: 0,
                dac_stage: Vec::with_capacity(callbacks::MAX_DAC_FRAMES as usize * 2),
            })),
            layout,
            budget,
        }
    }
    pub fn layout(&self) -> Layout {
        self.layout
    }
    /// Host-only attachment of the audited callback sink. No guest op can
    /// supply a sink, pointer or native handle.
    pub fn set_callback_sink(&self, sink: CallbackSink) {
        if let Ok(mut state) = self.state.lock() {
            state.callback = Some(sink);
        }
    }
    /// Host audio callback declares the rate actually used by the device.
    pub fn set_device_rate(&self, rate: u32) {
        if !(8_000..=192_000).contains(&rate) {
            return;
        }
        if let Ok(mut state) = self.state.lock() {
            state.device_rate = rate;
        }
    }
    /// `(device_rate, running_streams, mixed_frames, consumed_samples)`.
    pub fn timing_status(&self) -> (u32, u32, u64, u64) {
        let Ok(state) = self.state.lock() else {
            return (MIX_RATE, 0, 0, 0);
        };
        let running = state
            .streams
            .values()
            .filter(|stream| stream.running)
            .count() as u32;
        let consumed = state.streams.values().map(|stream| stream.consumed).sum();
        (state.device_rate, running, state.mixed_frames, consumed)
    }
    pub fn call(&self, operation: u32, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let mut state = self.state.lock().map_err(|_| Error::Failed)?;
        if state.closed {
            return Err(Error::Denied);
        }
        match operation {
            130 => {
                if capacity < 8 {
                    return Err(Error::Invalid);
                }
                let format = r.u32()?;
                let rate = r.u32()?;
                let layout = Layout::decode(r.u32()?)?;
                let frames = r.u32()? as usize;
                r.end()?;
                if format != 0 || !matches!(rate, 22_050 | 24_000 | 32_000 | 44_100 | MIX_RATE) {
                    return Err(Error::Unsupported);
                }
                if frames == 0 || frames > 48000 {
                    return Err(Error::Invalid);
                }
                if layout == Layout::Surround51 && self.layout != Layout::Surround51 {
                    return Err(Error::Unsupported);
                }
                if self.layout == Layout::Mono && layout != Layout::Mono {
                    return Err(Error::Unsupported);
                }
                let charge = frames as u64 * 12 + 256;
                if state.streams.len() >= 16 || charge > self.budget.saturating_sub(state.used) {
                    return Err(Error::Busy);
                }
                let id = identifier()?;
                state.streams.insert(
                    id,
                    Stream {
                        layout,
                        rate,
                        phase: 0,
                        current: [0; 6],
                        queue: VecDeque::with_capacity(frames),
                        capacity: frames,
                        charge,
                        running: false,
                        gain: 128,
                        submitted: 0,
                        consumed: 0,
                        cancelled: 0,
                    },
                );
                state.used += charge;
                Ok(id.to_le_bytes().to_vec())
            }
            131 => {
                let id = r.u64()?;
                let stream = state.streams.get_mut(&id).ok_or(Error::Denied)?;
                let channels = stream.layout.channels();
                if r.0.is_empty()
                    || !r.0.len().is_multiple_of(2 * channels)
                    || r.0.len() > 1600 * channels * 2
                {
                    return Err(Error::Invalid);
                }
                let frames = r.0.len() / (channels * 2);
                if frames > stream.capacity - stream.queue.len() {
                    return Err(Error::Busy);
                }
                let submitted = stream
                    .submitted
                    .checked_add(frames as u64)
                    .ok_or(Error::Busy)?;
                for frame in r.0.chunks_exact(channels * 2) {
                    let mut sample = [0; 6];
                    for (index, value) in frame.as_chunks::<2>().0.iter().enumerate() {
                        sample[index] = i16::from_le_bytes(*value);
                    }
                    if stream.layout == Layout::Mono && self.layout != Layout::Mono {
                        sample[1] = sample[0];
                    }
                    stream.queue.push_back(sample);
                }
                stream.submitted = submitted;
                Ok(Vec::new())
            }
            132 => {
                if capacity < 40 {
                    return Err(Error::Invalid);
                }
                let id = r.u64()?;
                r.end()?;
                let s = state.streams.get(&id).ok_or(Error::Denied)?;
                let mut result = Vec::new();
                for value in [s.submitted, s.consumed, s.cancelled, s.queue.len() as u64] {
                    result.extend(value.to_le_bytes());
                }
                result.extend(u32::from(s.running).to_le_bytes());
                result.extend((s.layout.channels() as u32).to_le_bytes());
                Ok(result)
            }
            133 => {
                let id = r.u64()?;
                let action = r.u32()?;
                r.end()?;
                if action > 3 {
                    return Err(Error::Invalid);
                }
                let s = state.streams.get_mut(&id).ok_or(Error::Denied)?;
                if action >= 2 {
                    s.cancelled += s.queue.len() as u64;
                    s.queue.clear();
                    s.phase = 0;
                }
                match action {
                    0 | 3 => s.running = false,
                    1 => s.running = true,
                    _ => (),
                };
                Ok(Vec::new())
            }
            134 => {
                let id = r.u64()?;
                r.end()?;
                let s = state.streams.remove(&id).ok_or(Error::Denied)?;
                state.used -= s.charge;
                Ok(Vec::new())
            }
            136 => {
                let id = r.u64()?;
                let gain = r.u32()?;
                r.end()?;
                if gain > 128 {
                    return Err(Error::Invalid);
                }
                state.streams.get_mut(&id).ok_or(Error::Denied)?.gain = gain;
                Ok(Vec::new())
            }
            137 => {
                let frames = r.u32()? as usize;
                r.end()?;
                if capacity < 8 || !(1..=48000).contains(&frames) {
                    return Err(Error::Invalid);
                }
                if self.layout == Layout::Surround51 {
                    return Err(Error::Unsupported);
                }
                let charge = frames as u64 * 4 + 256;
                if state.recording.is_some() || charge > self.budget.saturating_sub(state.used) {
                    return Err(Error::Busy);
                }
                let id = identifier()?;
                state.recording = Some(Recording {
                    id,
                    capacity: frames,
                    charge,
                    queue: VecDeque::with_capacity(frames),
                    overflowed: false,
                });
                state.used += charge;
                Ok(id.to_le_bytes().to_vec())
            }
            138 => {
                let id = r.u64()?;
                let frames = r.u32()? as usize;
                r.end()?;
                if !(1..=1600).contains(&frames) || capacity < frames * 4 {
                    return Err(Error::Invalid);
                }
                let recording = state
                    .recording
                    .as_mut()
                    .filter(|tap| tap.id == id)
                    .ok_or(Error::Denied)?;
                if recording.overflowed {
                    return Err(Error::Failed);
                }
                let count = frames.min(recording.queue.len());
                if count == 0 {
                    return Err(Error::Busy);
                }
                let mut result = Vec::with_capacity(count * 4);
                for frame in recording.queue.drain(..count) {
                    for sample in frame {
                        result.extend(sample.to_le_bytes());
                    }
                }
                Ok(result)
            }
            139 => {
                let id = r.u64()?;
                r.end()?;
                if state.recording.as_ref().is_none_or(|tap| tap.id != id) {
                    return Err(Error::Denied);
                }
                if let Some(tap) = state.recording.take() {
                    state.used -= tap.charge;
                }
                Ok(Vec::new())
            }
            _ => Err(Error::Unsupported),
        }
    }
    /// Called only by the host audio callback at the 48 kHz mixer rate.
    /// Saturate after summing all independent streams; a paused stream keeps
    /// its queue, counters and resampling position.
    pub fn frame(&self) -> [i16; 6] {
        let Ok(mut state) = self.state.lock() else {
            return [0; 6];
        };
        if state.closed {
            return [0; 6];
        }
        let mut mixed = [0i64; 6];
        for s in state.streams.values_mut() {
            if s.running {
                for (to, from) in mixed.iter_mut().zip(s.frame()) {
                    *to += i64::from(from) * i64::from(s.gain) / 128;
                }
            }
        }
        let frame = mixed.map(|v| v.clamp(i16::MIN.into(), i16::MAX.into()) as i16);
        if let Some(recording) = state.recording.as_mut().filter(|tap| !tap.overflowed) {
            if recording.queue.len() == recording.capacity {
                recording.queue.clear();
                recording.overflowed = true;
            } else {
                let right = if self.layout == Layout::Mono {
                    frame[0]
                } else {
                    frame[1]
                };
                recording.queue.push_back([frame[0], right]);
            }
        }
        // Real mixer counters drive both callback kinds. Emitting only at a
        // whole DAC block and at a fixed subframe divisor keeps the host queue
        // bounded even though the device callback runs at 48 kHz.
        let sink = state.callback.clone();
        let mut events = Vec::new();
        let mut pcm = None;
        if let Some(sink) = &sink {
            let running = state
                .streams
                .values()
                .filter(|stream| stream.running)
                .count() as u32;
            let flags = u32::from(running != 0);
            let right = if self.layout == Layout::Mono {
                frame[0]
            } else {
                frame[1]
            };
            state.dac_stage.extend([frame[0], right]);
            state.mixed_frames = state.mixed_frames.saturating_add(1);
            if state.dac_stage.len() >= callbacks::MAX_DAC_FRAMES as usize * 2 {
                let samples = std::mem::take(&mut state.dac_stage);
                let pcm_seq = sink.peek_pcm_seq();
                let host_ns = host_monotonic_ns();
                let consumed: u64 = state.streams.values().map(|stream| stream.consumed).sum();
                events.push(CallbackEvent {
                    kind: callbacks::KIND_DAC,
                    logical_id: 0,
                    seq: 0,
                    host_ns,
                    field_or_sample: state.mixed_frames,
                    value0: running,
                    value1: pcm_seq,
                });
                // AI/DSP mix is the same real device boundary, reported from
                // the audited mixer counters with deterministic priority after
                // the DAC record at equal logical time.
                events.push(CallbackEvent {
                    kind: callbacks::KIND_AI,
                    logical_id: 0,
                    seq: 0,
                    host_ns,
                    field_or_sample: state.mixed_frames,
                    value0: running,
                    value1: consumed.min(u64::from(u32::MAX)) as u32,
                });
                pcm = PcmSnapshot::new(
                    pcm_seq,
                    state.device_rate,
                    2,
                    callbacks::MAX_DAC_FRAMES,
                    flags,
                    &samples,
                )
                .ok();
            }
            state.subframe_ticks = state.subframe_ticks.saturating_add(1);
            if state.subframe_ticks >= SUBFRAME_DIVISOR {
                state.subframe_ticks = 0;
                state.subframes = state.subframes.saturating_add(1);
                events.push(CallbackEvent {
                    kind: callbacks::KIND_SUBFRAME,
                    logical_id: 0,
                    seq: 0,
                    host_ns: host_monotonic_ns(),
                    field_or_sample: state.subframes,
                    value0: running,
                    value1: state.mixed_frames.min(u64::from(u32::MAX)) as u32,
                });
            }
        }
        drop(state);
        if let Some(sink) = sink {
            if !events.is_empty() || pcm.is_some() {
                let _ = sink.commit_batch(&events, pcm);
            }
        }
        frame
    }
    pub fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            state.streams.clear();
            state.recording = None;
            state.used = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn create(m: &Mixer, layout: u32, frames: u32) -> Result<u64> {
        create_with_rate(m, MIX_RATE, layout, frames)
    }
    fn create_with_rate(m: &Mixer, rate: u32, layout: u32, frames: u32) -> Result<u64> {
        let request = [0u32, rate, layout, frames]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        Ok(u64::from_le_bytes(
            m.call(130, &request, 8)?.try_into().unwrap(),
        ))
    }
    fn action(m: &Mixer, id: u64, action: u32) {
        m.call(
            133,
            &[id.to_le_bytes().as_slice(), &action.to_le_bytes()].concat(),
            0,
        )
        .unwrap();
    }
    #[test]
    fn gain_changes_already_queued_frames_without_rewriting_them() {
        let mixer = Mixer::new(Layout::Stereo, 4096);
        let stream = create(&mixer, 1, 3).unwrap();
        let other = create(&mixer, 1, 3).unwrap();
        push(&mixer, stream, &[400, -400, 300, -300, 200, -200]).unwrap();
        push(&mixer, other, &[50, -50, 50, -50, 50, -50]).unwrap();
        action(&mixer, stream, 1);
        action(&mixer, other, 1);
        let set_gain = |gain: u32| {
            mixer.call(
                136,
                &[stream.to_le_bytes().as_slice(), &gain.to_le_bytes()].concat(),
                0,
            )
        };
        set_gain(64).unwrap();
        assert_eq!(mixer.frame()[..2], [250, -250]);
        assert_eq!(set_gain(129), Err(Error::Invalid));
        set_gain(0).unwrap();
        assert_eq!(mixer.frame()[..2], [50, -50]);
        set_gain(128).unwrap();
        assert_eq!(mixer.frame()[..2], [250, -250]);
    }
    #[test]
    fn gain_and_recording_include_held_source_frames() {
        let mixer = Mixer::new(Layout::Stereo, 4096);
        let id = create_with_rate(&mixer, 24_000, 0, 1).unwrap();
        push(&mixer, id, &[400]).unwrap();
        action(&mixer, id, 1);
        let tap = mixer.call(137, &2u32.to_le_bytes(), 8).unwrap();
        assert_eq!(mixer.frame()[..2], [400, 400]);
        let gain = [id.to_le_bytes().as_slice(), &64u32.to_le_bytes()].concat();
        mixer.call(136, &gain, 0).unwrap();
        assert_eq!(mixer.frame()[..2], [200, 200]);
        assert_eq!(counts(&mixer, id), [1, 1, 0, 0]);
        let request = [tap.as_slice(), &2u32.to_le_bytes()].concat();
        let expected = [400i16, 400, 200, 200].map(i16::to_le_bytes).concat();
        assert_eq!(mixer.call(138, &request, 8).unwrap(), expected);
    }
    #[test]
    fn record_tap_copies_only_mixed_session_output_and_fails_on_overflow() {
        let mixer = Mixer::new(Layout::Stereo, 4096);
        let first = create(&mixer, 1, 2).unwrap();
        let second = create(&mixer, 0, 2).unwrap();
        push(&mixer, first, &[300, -400]).unwrap();
        push(&mixer, second, &[50]).unwrap();
        action(&mixer, first, 1);
        action(&mixer, second, 1);
        let create_tap = || mixer.call(137, &2u32.to_le_bytes(), 8);
        let tap = create_tap().unwrap();
        assert_eq!(create_tap(), Err(Error::Busy));
        let request = [tap.as_slice(), &2u32.to_le_bytes()].concat();
        assert_eq!(mixer.call(138, &request, 8), Err(Error::Busy));
        assert_eq!(mixer.frame()[..2], [350, -350]);
        assert_eq!(mixer.frame()[..2], [0, 0]);
        assert_eq!(mixer.call(138, &request, 7), Err(Error::Invalid));
        let expected = [350i16, -350, 0, 0].map(i16::to_le_bytes).concat();
        assert_eq!(mixer.call(138, &request, 8).unwrap(), expected);
        for _ in 0..3 {
            mixer.frame();
        }
        assert_eq!(mixer.call(138, &request, 8), Err(Error::Failed));
        mixer.call(139, &tap, 0).unwrap();
        assert_eq!(mixer.call(138, &request, 8), Err(Error::Denied));
        assert_ne!(create_tap().unwrap(), tap);
    }
    fn push(m: &Mixer, id: u64, samples: &[i16]) -> Result<Vec<u8>> {
        let mut bytes = id.to_le_bytes().to_vec();
        bytes.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        m.call(131, &bytes, 0)
    }
    fn counts(m: &Mixer, id: u64) -> [u64; 4] {
        let status = m.call(132, &id.to_le_bytes(), 40).unwrap();
        std::array::from_fn(|i| u64::from_le_bytes(status[i * 8..][..8].try_into().unwrap()))
    }
    #[test]
    fn streams_start_paused_mix_independently_cancel_and_account_exactly() {
        let m = Mixer::new(Layout::Stereo, 65536);
        let a = create(&m, 1, 2).unwrap();
        let b = create(&m, 0, 2).unwrap();
        push(&m, a, &[100, 200, 300, 400]).unwrap();
        push(&m, b, &[10, 20]).unwrap();
        assert_eq!(m.frame(), [0; 6]);
        assert_eq!(push(&m, a, &[1, 2]), Err(Error::Busy));
        action(&m, a, 1);
        action(&m, b, 1);
        assert_eq!(m.frame(), [110, 210, 0, 0, 0, 0]);
        action(&m, a, 3);
        assert_eq!(m.frame(), [20, 20, 0, 0, 0, 0]);
        assert_eq!(counts(&m, a), [2, 1, 1, 0]);
        m.call(134, &a.to_le_bytes(), 0).unwrap();
        assert_eq!(push(&m, a, &[1, 2]), Err(Error::Denied));
        m.close();
        assert_eq!(m.frame(), [0; 6]);
        assert_eq!(create(&m, 1, 1), Err(Error::Denied));
    }
    #[test]
    fn rates_play_at_source_speed_and_count_only_source_frames() {
        let m = Mixer::new(Layout::Stereo, 2 * 1024 * 1024);
        for rate in [0, 11_025, 96_000, u32::MAX] {
            assert_eq!(create_with_rate(&m, rate, 0, 1), Err(Error::Unsupported));
        }
        for rate in [22_050, 24_000, 32_000, 44_100, 48_000] {
            let id = create_with_rate(&m, rate, 0, rate).unwrap();
            let samples: Vec<_> = (0..rate).map(|i| (i % 1000 + 1) as i16).collect();
            for chunk in samples.chunks(1600) {
                push(&m, id, chunk).unwrap();
            }
            action(&m, id, 1);
            for tick in 0..MIX_RATE {
                let expected = samples[(tick * rate / MIX_RATE) as usize];
                assert_eq!(m.frame(), [expected, expected, 0, 0, 0, 0]);
            }
            assert_eq!(m.frame(), [0; 6]);
            assert_eq!(counts(&m, id), [rate.into(), rate.into(), 0, 0]);
            m.call(134, &id.to_le_bytes(), 0).unwrap();
        }
    }
    #[test]
    fn mixed_rates_pause_resume_and_flush_independently() {
        let m = Mixer::new(Layout::Stereo, 65536);
        let slow = create_with_rate(&m, 32_000, 0, 2).unwrap();
        let fast = create(&m, 0, 4).unwrap();
        push(&m, slow, &[10, 20]).unwrap();
        push(&m, fast, &[1, 2, 3, 4]).unwrap();
        action(&m, slow, 1);
        action(&m, fast, 1);
        assert_eq!(m.frame()[0], 11);
        action(&m, slow, 0);
        assert_eq!(m.frame()[0], 2);
        assert_eq!(counts(&m, slow), [2, 1, 0, 1]);
        action(&m, slow, 1);
        assert_eq!(m.frame()[0], 13);
        // At this phase the next source frame would otherwise be held for
        // less time. Flush removes it and starts fresh without pausing.
        action(&m, slow, 2);
        assert_eq!(counts(&m, slow), [2, 1, 1, 0]);
        push(&m, slow, &[40]).unwrap();
        assert_eq!(m.frame()[0], 44);
        assert_eq!(m.frame()[0], 40);
        assert_eq!(m.frame(), [0; 6]);
        assert_eq!(counts(&m, slow), [3, 2, 1, 0]);
        push(&m, slow, &[50]).unwrap();
        assert_eq!(m.frame()[0], 50);
        assert_eq!(m.frame()[0], 50);
        assert_eq!(m.frame(), [0; 6]);
        assert_eq!(counts(&m, slow), [4, 3, 1, 0]);
    }
    #[test]
    fn callback_pcm_captures_playback_time_gain_on_held_source_frames() {
        use super::super::{CallbackQueue, MAX_DAC_FRAMES};
        let queue = CallbackQueue::new(32, 4);
        let mixer = Mixer::new(Layout::Stereo, 64 * 1024);
        mixer.set_callback_sink(queue.sink());
        let id = create(&mixer, 0, MAX_DAC_FRAMES * 2).unwrap();
        let samples: Vec<i16> = (0..MAX_DAC_FRAMES as usize * 2)
            .map(|index| if index % 2 == 0 { 400 } else { -400 })
            .collect();
        push(&mixer, id, &samples).unwrap();
        action(&mixer, id, 1);
        for _ in 0..MAX_DAC_FRAMES {
            mixer.frame();
        }
        let drain = || queue.drain_resolved(32, |_| Some(1));
        let kind = |record: &[u8; callbacks::CALLBACK_EVENT_BYTES]| {
            u32::from_le_bytes(record[0..4].try_into().unwrap())
        };
        let pcm_seq = |record: &[u8; callbacks::CALLBACK_EVENT_BYTES]| {
            u32::from_le_bytes(record[36..40].try_into().unwrap())
        };
        let records = drain();
        assert!(records
            .iter()
            .any(|record| kind(record) == callbacks::KIND_AI));
        let first = records
            .iter()
            .find(|record| kind(record) == callbacks::KIND_DAC)
            .map(pcm_seq)
            .unwrap();
        let first_pcm = queue.pcm_read(first, 1).unwrap();
        assert_eq!(&first_pcm[28..30], &400i16.to_le_bytes());
        // Op 136 changes gain while the same source frames are still held at
        // the mixer; no queued PCM is rewritten.
        mixer
            .call(
                136,
                &[id.to_le_bytes().as_slice(), &64u32.to_le_bytes()].concat(),
                0,
            )
            .unwrap();
        for _ in 0..MAX_DAC_FRAMES {
            mixer.frame();
        }
        let records = drain();
        assert!(records
            .iter()
            .any(|record| kind(record) == callbacks::KIND_AI));
        let second = records
            .iter()
            .find(|record| kind(record) == callbacks::KIND_DAC)
            .map(pcm_seq)
            .unwrap();
        assert_ne!(second, first);
        let second_pcm = queue.pcm_read(second, 1).unwrap();
        assert_eq!(&second_pcm[28..30], &200i16.to_le_bytes());
        let (rate, running, mixed, consumed) = mixer.timing_status();
        assert_eq!(rate, MIX_RATE);
        assert_eq!(running, 1);
        assert_eq!(mixed, u64::from(MAX_DAC_FRAMES * 2));
        assert_eq!(consumed, u64::from(MAX_DAC_FRAMES * 2));
    }

    #[test]
    fn layouts_channels_saturation_limits_handles_and_malformed_packets() {
        let m = Mixer::new(Layout::Surround51, 65536);
        let id = create(&m, 2, 2).unwrap();
        push(&m, id, &[1, 2, 3, 4, 5, 6]).unwrap();
        action(&m, id, 1);
        assert_eq!(m.frame(), [1, 2, 3, 4, 5, 6]);
        assert_eq!(push(&m, id, &[1, 2]), Err(Error::Invalid));
        assert_eq!(m.call(132, &id.to_le_bytes(), 39), Err(Error::Invalid));
        let stereo = Mixer::new(Layout::Stereo, 65536);
        assert_eq!(create(&stereo, 2, 1), Err(Error::Unsupported));
        assert_eq!(create(&stereo, 9, 1), Err(Error::Unsupported));
        assert_eq!(create(&stereo, 1, 0), Err(Error::Invalid));
        assert_eq!(push(&stereo, id, &[1, 2]), Err(Error::Denied));
        assert_eq!(
            create(&Mixer::new(Layout::Stereo, 1), 1, 1),
            Err(Error::Busy)
        );
        for _ in 0..16 {
            create(&stereo, 1, 1).unwrap();
        }
        assert_eq!(create(&stereo, 1, 1), Err(Error::Busy));
        let saturation = Mixer::new(Layout::Stereo, 65536);
        for _ in 0..2 {
            let id = create(&saturation, 1, 1).unwrap();
            push(&saturation, id, &[30000, -30000]).unwrap();
            action(&saturation, id, 1);
        }
        assert_eq!(saturation.frame(), [32767, -32768, 0, 0, 0, 0]);
    }
}
