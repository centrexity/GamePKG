//! Bounded, deterministic JAudio-style DSP/voice controls.
//!
//! The host never interprets gameplay bytecode or loads game-supplied DSP
//! programs. Ports submit reviewed parameter records and drain typed events.

use super::{Error, Result};
use std::collections::VecDeque;

const MAX_VOICES: usize = 32;
const MAX_BUSES: usize = 8;
const MAX_EVENTS: usize = 256;

#[derive(Clone, Debug)]
struct Ramp {
    tick: u64,
    pitch: i32,
    pan: i32,
    volume: u32,
    expression: u32,
    filter: u32,
}

impl Ramp {
    fn point(bytes: &[u8]) -> Result<Self> {
        let mut at = 0usize;
        let mut take = |count: usize| -> Result<&[u8]> {
            let value = bytes.get(at..at + count).ok_or(Error::Invalid)?;
            at += count;
            Ok(value)
        };
        let tick = u64::from_le_bytes(take(8)?.try_into().unwrap());
        let pitch = i32::from_le_bytes(take(4)?.try_into().unwrap());
        let pan = i32::from_le_bytes(take(4)?.try_into().unwrap());
        let volume = u32::from_le_bytes(take(4)?.try_into().unwrap());
        let expression = u32::from_le_bytes(take(4)?.try_into().unwrap());
        let filter = u32::from_le_bytes(take(4)?.try_into().unwrap());
        Ok(Self {
            tick,
            pitch,
            pan,
            volume,
            expression,
            filter,
        })
    }
}

#[derive(Clone, Debug)]
struct Voice {
    priority: u32,
    bus: usize,
    pitch: i32,
    pan: i32,
    volume: u32,
    expression: u32,
    filter: u32,
    ramps: Vec<Ramp>,
}

#[derive(Clone, Debug)]
struct Bus {
    pitch: i32,
    pan: i32,
    volume: u32,
    expression: u32,
    filter: u32,
    route: Option<usize>,
    pan_power: u32,
    pan_switch: u32,
    volume_mode: u32,
    oscillator: u32,
}

impl Default for Bus {
    fn default() -> Self {
        Self {
            pitch: 0,
            pan: 0,
            volume: 128,
            expression: 128,
            filter: 0,
            route: None,
            pan_power: 1,
            pan_switch: 0,
            volume_mode: 0,
            oscillator: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Rate,
    PlayState,
    SampleCount,
    Subframe,
    LogicalChannel,
}

impl EventKind {
    fn code(self) -> u32 {
        match self {
            Self::Rate => 1,
            Self::PlayState => 2,
            Self::SampleCount => 3,
            Self::Subframe => 4,
            Self::LogicalChannel => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioEvent {
    pub kind: EventKind,
    pub channel: u32,
    pub value: u32,
    pub tick: u64,
}

/// Session-owned JAudio-style control surface.
pub struct JAudio {
    voices: Vec<Option<Voice>>,
    buses: Vec<Bus>,
    tick: u64,
    last_subframe: u64,
    events: VecDeque<AudioEvent>,
    disc_paused: bool,
    disc_prepared: u32,
}

impl Default for JAudio {
    fn default() -> Self {
        Self {
            voices: vec![None; MAX_VOICES],
            buses: vec![Bus::default(); MAX_BUSES],
            tick: 0,
            last_subframe: 0,
            events: VecDeque::new(),
            disc_paused: false,
            disc_prepared: 0,
        }
    }
}

fn validate_params(pitch: i32, pan: i32, volume: u32, expression: u32, filter: u32) -> Result<()> {
    if !(-1024..=1024).contains(&pitch)
        || !(-128..=128).contains(&pan)
        || volume > 128
        || expression > 128
        || filter > 128
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

impl JAudio {
    #[cfg(test)]
    fn voice(&self, id: u32) -> Result<&Voice> {
        self.voices
            .get(id as usize)
            .and_then(Option::as_ref)
            .ok_or(Error::Invalid)
    }

    fn voice_mut(&mut self, id: u32) -> Result<&mut Voice> {
        self.voices
            .get_mut(id as usize)
            .and_then(Option::as_mut)
            .ok_or(Error::Invalid)
    }

    fn bus(&self, id: u32) -> Result<&Bus> {
        self.buses.get(id as usize).ok_or(Error::Invalid)
    }

    fn push_event(&mut self, kind: EventKind, channel: u32, value: u32) -> Result<()> {
        if self.events.len() >= MAX_EVENTS {
            return Err(Error::Busy);
        }
        self.events.push_back(AudioEvent {
            kind,
            channel,
            value,
            tick: self.tick,
        });
        Ok(())
    }

    /// Allocate a voice, stealing the lowest-priority active voice on pressure.
    /// The logical ID is an index into the host-owned table, not a handle.
    pub fn allocate(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let priority = r.u32()?;
        let bus = r.u32()?;
        let pitch = r.u32()?;
        let pan = r.u32()?;
        let volume = r.u32()?;
        let expression = r.u32()?;
        let filter = r.u32()?;
        r.end()?;
        let pitch = pitch as i32;
        let pan = pan as i32;
        validate_params(pitch, pan, volume, expression, filter)?;
        self.bus(bus)?;
        if priority > 255 {
            return Err(Error::Invalid);
        }
        let free = self.voices.iter().position(Option::is_none);
        let (index, stolen_bus) = match free {
            Some(index) => (index, None),
            None => {
                let candidate = self
                    .voices
                    .iter()
                    .enumerate()
                    .filter_map(|(index, voice)| {
                        voice.as_ref().map(|voice| (index, voice.priority))
                    })
                    .min_by_key(|&(_, priority)| priority)
                    .ok_or(Error::Busy)?;
                if candidate.1 >= priority {
                    return Err(Error::Busy);
                }
                let stolen_bus = self.voices[candidate.0]
                    .as_ref()
                    .expect("candidate voice is active")
                    .bus as u32;
                (candidate.0, Some(stolen_bus))
            }
        };
        // A free-slot allocation emits one event; a steal emits a logical
        // channel event plus the new play-state event. Reject before mutation.
        let needed = if stolen_bus.is_some() { 2 } else { 1 };
        if self.events.len() + needed > MAX_EVENTS {
            return Err(Error::Busy);
        }
        self.voices[index] = Some(Voice {
            priority,
            bus: bus as usize,
            pitch,
            pan,
            volume,
            expression,
            filter,
            ramps: Vec::new(),
        });
        if let Some(bus) = stolen_bus {
            self.push_event(EventKind::LogicalChannel, index as u32, bus)?;
        }
        self.push_event(EventKind::PlayState, index as u32, 1)?;
        Ok((index as u32).to_le_bytes().to_vec())
    }

    /// Force-stop one voice or all voices. The logical ID is the host table
    /// index; a stopped slot becomes available for a later allocation and a
    /// play-state event records the stop.
    pub fn stop(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let selector = r.u32()?;
        r.end()?;
        if selector == u32::MAX {
            let active = self.voices.iter().filter(|voice| voice.is_some()).count();
            if self.events.len() + active > MAX_EVENTS {
                return Err(Error::Busy);
            }
            let stopped: Vec<u32> = self
                .voices
                .iter_mut()
                .enumerate()
                .filter_map(|(index, voice)| voice.take().map(|_| index as u32))
                .collect();
            for index in stopped {
                self.push_event(EventKind::PlayState, index, 0)?;
            }
        } else {
            self.voices
                .get(selector as usize)
                .and_then(Option::as_ref)
                .ok_or(Error::Invalid)?;
            if self.events.len() >= MAX_EVENTS {
                return Err(Error::Busy);
            }
            self.voices[selector as usize] = None;
            self.push_event(EventKind::PlayState, selector, 0)?;
        }
        Ok(Vec::new())
    }

    /// Voice parameter record: id u32, pitch/pan i32, volume/expression/filter
    /// u32. Parameters are clamped to reviewed ranges.
    pub fn voice_params(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let id = r.u32()?;
        let pitch = r.u32()? as i32;
        let pan = r.u32()? as i32;
        let volume = r.u32()?;
        let expression = r.u32()?;
        let filter = r.u32()?;
        r.end()?;
        validate_params(pitch, pan, volume, expression, filter)?;
        let voice = self.voice_mut(id)?;
        voice.pitch = pitch;
        voice.pan = pan;
        voice.volume = volume;
        voice.expression = expression;
        voice.filter = filter;
        Ok(Vec::new())
    }

    /// Add a deterministic timed parameter point. Points are sorted by tick.
    pub fn voice_automation(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let id = r.u32()?;
        let count = r.u32()? as usize;
        if count == 0 || count > 16 {
            return Err(Error::Invalid);
        }
        let mut points = Vec::with_capacity(count);
        for _ in 0..count {
            points.push(Ramp::point(r.bytes(28)?)?);
        }
        r.end()?;
        for point in &points {
            validate_params(
                point.pitch,
                point.pan,
                point.volume,
                point.expression,
                point.filter,
            )?;
        }
        let voice = self.voice_mut(id)?;
        if voice.ramps.len() + points.len() > 32 {
            return Err(Error::Busy);
        }
        for point in points {
            match voice
                .ramps
                .binary_search_by_key(&point.tick, |ramp| ramp.tick)
            {
                Ok(index) => voice.ramps[index] = point,
                Err(index) => voice.ramps.insert(index, point),
            }
        }
        Ok(Vec::new())
    }

    /// Bus parameter record: bus u32, pitch/pan i32, volume/expression/filter/
    /// pan-power/pan-switch/volume-mode/oscillator u32, optional route u32
    /// (0xffff_ffff means no route).
    pub fn bus_params(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let id = r.u32()?;
        let pitch = r.u32()? as i32;
        let pan = r.u32()? as i32;
        let volume = r.u32()?;
        let expression = r.u32()?;
        let filter = r.u32()?;
        let pan_power = r.u32()?;
        let pan_switch = r.u32()?;
        let volume_mode = r.u32()?;
        let oscillator = r.u32()?;
        let route = r.u32()?;
        r.end()?;
        validate_params(pitch, pan, volume, expression, filter)?;
        if pan_power == 0 || pan_power > 4 || pan_switch > 2 || volume_mode > 2 || oscillator > 2 {
            return Err(Error::Invalid);
        }
        let route = if route == u32::MAX {
            None
        } else {
            let route = route as usize;
            self.buses.get(route).ok_or(Error::Invalid)?;
            if route == id as usize {
                return Err(Error::Invalid);
            }
            Some(route)
        };
        let bus = self.buses.get_mut(id as usize).ok_or(Error::Invalid)?;
        bus.pitch = pitch;
        bus.pan = pan;
        bus.volume = volume;
        bus.expression = expression;
        bus.filter = filter;
        bus.pan_power = pan_power;
        bus.pan_switch = pan_switch;
        bus.volume_mode = volume_mode;
        bus.oscillator = oscillator;
        bus.route = route;
        Ok(Vec::new())
    }

    /// Advance the reviewed automation tick, applying due voice ramps.
    pub fn advance(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let tick = r.u64()?;
        r.end()?;
        if tick < self.tick {
            return Err(Error::Invalid);
        }
        // Check the whole batch before changing the tick or applying ramps so
        // a full event queue can be retried without losing automation state.
        const SUBFRAME_TICKS: u64 = 537;
        let due_subframes = tick.saturating_sub(self.last_subframe) / SUBFRAME_TICKS;
        if due_subframes > (MAX_EVENTS - self.events.len()) as u64 {
            return Err(Error::Busy);
        }
        self.tick = tick;
        for voice in self.voices.iter_mut().flatten() {
            while voice.ramps.first().is_some_and(|ramp| ramp.tick <= tick) {
                let ramp = voice.ramps.remove(0);
                voice.pitch = ramp.pitch;
                voice.pan = ramp.pan;
                voice.volume = ramp.volume;
                voice.expression = ramp.expression;
                voice.filter = ramp.filter;
            }
        }
        for _ in 0..due_subframes {
            self.last_subframe = self.last_subframe.saturating_add(SUBFRAME_TICKS);
            self.push_event(EventKind::Subframe, 0, self.last_subframe as u32)?;
        }
        Ok(Vec::new())
    }

    /// Audio-callback style notification. The guest supplies only reviewed
    /// values; no callback pointer crosses the ABI.
    pub fn notify(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let kind = r.u32()?;
        let channel = r.u32()?;
        let value = r.u32()?;
        r.end()?;
        if channel >= MAX_VOICES as u32 || value > 96_000 {
            return Err(Error::Invalid);
        }
        let kind = match kind {
            1 => EventKind::Rate,
            2 => EventKind::PlayState,
            3 => EventKind::SampleCount,
            4 => EventKind::Subframe,
            5 => EventKind::LogicalChannel,
            _ => return Err(Error::Invalid),
        };
        self.push_event(kind, channel, value)?;
        Ok(Vec::new())
    }

    /// Disc-stream pause/prepare hook. Zero preparation marks the stream
    /// unprepared; any other value records a reviewed generation number.
    pub fn disc_stream(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let pause = r.u32()?;
        let prepared = r.u32()?;
        r.end()?;
        if pause > 1 || prepared > 4096 {
            return Err(Error::Invalid);
        }
        self.disc_paused = pause != 0;
        self.disc_prepared = prepared;
        Ok(Vec::new())
    }

    pub(crate) fn call(&mut self, op: u32, bytes: &[u8]) -> Result<Vec<u8>> {
        match op {
            167 => self.stop(bytes),
            168 => self.voice_params(bytes),
            169 => self.voice_automation(bytes),
            170 => self.bus_params(bytes),
            171 => self.advance(bytes),
            172 => self.notify(bytes),
            173 => self.disc_stream(bytes),
            _ => Err(Error::Unsupported),
        }
    }

    /// Drain typed audio events. Caller supplies a multiple of 24 bytes.
    pub fn events(&mut self, capacity: usize) -> Result<Vec<u8>> {
        if !capacity.is_multiple_of(24) {
            return Err(Error::Invalid);
        }
        let count = (capacity / 24).min(self.events.len());
        let mut out = Vec::with_capacity(count * 24);
        for _ in 0..count {
            let event = self.events.pop_front().expect("bounded event queue");
            out.extend(
                [
                    event.kind.code().to_le_bytes().as_slice(),
                    event.channel.to_le_bytes().as_slice(),
                    event.value.to_le_bytes().as_slice(),
                    &0u32.to_le_bytes(),
                    event.tick.to_le_bytes().as_slice(),
                ]
                .concat(),
            );
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn parameters_and_automation_are_bounded() {
        let mut audio = JAudio::default();
        let id = audio
            .allocate(&request(&[3, 0, 0, 0, 128, 128, 0]))
            .unwrap();
        assert_eq!(u32::from_le_bytes(id.try_into().unwrap()), 0);
        audio
            .voice_params(&request(&[0, 512, (-64i32) as u32, 100, 96, 64]))
            .unwrap();
        let mut automation = request(&[0, 2]);
        // Each point is tick u64, then pitch/pan i32 and volume/expression/
        // filter u32: seven little-endian words, not six.
        automation.extend(request(&[10, 0, 900, 0, 64, 64, 32]));
        automation.extend(request(&[20, 0, -900i32 as u32, 0, 32, 32, 16]));
        audio.voice_automation(&automation).unwrap();
        audio.advance(&10u64.to_le_bytes()).unwrap();
        let voice = audio.voice(0).unwrap();
        assert_eq!((voice.pitch, voice.volume, voice.filter), (900, 64, 32));
    }

    #[test]
    fn priority_allocation_force_stop_and_events() {
        let mut audio = JAudio::default();
        // Free table slots are used first. Stealing happens only under
        // pressure and always replaces the lowest-priority active voice.
        for _ in 0..32 {
            audio
                .allocate(&request(&[10, 0, 0, 0, 128, 128, 0]))
                .unwrap();
        }
        assert_eq!(
            audio.allocate(&request(&[1, 0, 0, 0, 128, 128, 0])),
            Err(Error::Busy)
        );
        let id = audio
            .allocate(&request(&[255, 0, 0, 0, 128, 128, 0]))
            .unwrap();
        assert_eq!(id, 0u32.to_le_bytes().to_vec());
        let events = audio.events(24 * 256).unwrap();
        assert!(events.len() >= 34 * 24);
        // A single force-stop frees that logical slot for reallocation.
        audio.stop(&id).unwrap();
        assert!(audio.voices[0].is_none());
        let reused = audio
            .allocate(&request(&[1, 0, 0, 0, 128, 128, 0]))
            .unwrap();
        assert_eq!(reused, id);
        audio.stop(&request(&[u32::MAX])).unwrap();
        assert!(audio.voices.iter().all(Option::is_none));
    }

    #[test]
    fn bus_routing_and_disc_stream_are_validated() {
        let mut audio = JAudio::default();
        audio
            .bus_params(&request(&[0, 0, 0, 128, 128, 64, 2, 1, 1, 0, 1]))
            .unwrap();
        assert_eq!(audio.bus(0).unwrap().route, Some(1));
        assert_eq!(audio.disc_stream(&request(&[1, 7])), Ok(Vec::new()));
        assert!(audio.disc_paused);
        assert_eq!(audio.disc_prepared, 7);
    }
}
