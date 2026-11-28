//! Deterministic VI/DAC presentation primitives for native ports.
//!
//! GamePKG owns the clock and the callback schedule. Games configure a reviewed
//! VI standard, advance a logical time cursor and drain a bounded event queue.
//! No OS callback, thread handle, interrupt priority or host pointer crosses the
//! service boundary; a port dispatches drained events through its already
//! audited local task table.

use super::{timing, Error, Result};
use std::collections::VecDeque;

/// One fixed-size event record: kind u32, priority u32, samples u32, reserved
/// u32, field u64. The order is part of the protocol.
pub const EVENT_BYTES: usize = 24;
const MAX_PENDING: usize = 256;
const DAC_RATE_HZ: u64 = 32_028;

const KIND_RETRACE: u32 = 1;
const KIND_DAC: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    kind: u32,
    priority: u32,
    samples: u32,
    field: u64,
}

impl Event {
    fn bytes(self) -> Vec<u8> {
        [
            self.kind.to_le_bytes().as_slice(),
            self.priority.to_le_bytes().as_slice(),
            self.samples.to_le_bytes().as_slice(),
            &0u32.to_le_bytes(),
            self.field.to_le_bytes().as_slice(),
        ]
        .concat()
    }
}

/// Session-owned deterministic presentation clock and callback queue.
pub struct Presentation {
    cadence: timing::ViCadence,
    now_ns: u64,
    next_field: u64,
    next_field_ns: u64,
    next_dac_sample: u64,
    retrace_enabled: bool,
    dac_enabled: bool,
    block_samples: u32,
    priority: u32,
    events: VecDeque<Event>,
    emitted: u64,
}

impl Default for Presentation {
    fn default() -> Self {
        Self::new(timing::VI_NTSC)
    }
}

impl Presentation {
    pub fn new(standard: u32) -> Self {
        let cadence = timing::vi_cadence(standard).unwrap_or_else(|| {
            timing::vi_cadence(timing::VI_NTSC).expect("NTSC cadence is always reviewed")
        });
        Self {
            cadence,
            now_ns: 0,
            next_field: 0,
            next_field_ns: cadence.period_ns,
            next_dac_sample: 0,
            retrace_enabled: false,
            dac_enabled: false,
            block_samples: timing::dac_timing(standard)
                .map(|value| value.block_samples)
                .unwrap_or(560),
            priority: 0,
            events: VecDeque::new(),
            emitted: 0,
        }
    }

    fn field_period_ns(&self) -> u64 {
        // `ViCadence::period_ns` is already the exact field deadline used by
        // operation 158. `fields_per_frame` describes interlace, not a further
        // division of this reviewed period.
        self.cadence.period_ns
    }

    fn sample_time_ns(sample: u64) -> u64 {
        ((sample as u128 * 1_000_000_000) / u128::from(DAC_RATE_HZ)) as u64
    }

    /// Configure the reviewed standard and callback channels. Operation 160.
    pub fn configure(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let standard = r.u32()?;
        let flags = r.u32()?;
        let block_samples = r.u32()?;
        let priority = r.u32()?;
        r.end()?;
        if flags > 3 || priority > 7 || !(1..=4096).contains(&block_samples) {
            return Err(Error::Invalid);
        }
        let dac = timing::dac_timing(standard).ok_or(Error::Unsupported)?;
        if block_samples != dac.block_samples {
            return Err(Error::Unsupported);
        }
        let mut next = Self::new(standard);
        next.retrace_enabled = flags & 1 != 0;
        next.dac_enabled = flags & 2 != 0;
        next.block_samples = block_samples;
        next.priority = priority;
        *self = next;
        Ok(Vec::new())
    }

    /// Report the current reviewed field state. Operation 161.
    pub fn query(&self, capacity: usize) -> Result<Vec<u8>> {
        if capacity < 32 {
            return Err(Error::Invalid);
        }
        let video_type: u32 = match self.cadence.standard {
            timing::VI_NTSC | timing::VI_NTSC_120 => 0,
            timing::VI_PAL => 1,
            _ => return Err(Error::Failed),
        };
        let parity = (self.next_field & 1) as u32;
        Ok([
            self.cadence.standard.to_le_bytes().as_slice(),
            &video_type.to_le_bytes(),
            &self.next_field.to_le_bytes(),
            &parity.to_le_bytes(),
            &self.now_ns.to_le_bytes(),
            &(self.events.len() as u32).to_le_bytes(),
        ]
        .concat())
    }

    /// Advance logical presentation time up to `target_ns`, emitting due
    /// retrace and DAC events in fixed order. Operation 162.
    pub fn advance(&mut self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut r = super::protocol::Request(bytes);
        let target_ns = r.u64()?;
        r.end()?;
        if target_ns < self.now_ns {
            return Err(Error::Invalid);
        }
        let mut field = self.next_field;
        let mut field_ns = self.next_field_ns;
        let mut sample = self.next_dac_sample;
        let mut emitted = 0u64;
        let field_period = self.field_period_ns();
        // Build the whole batch before mutating the session. A full queue must
        // not leave a partially advanced clock or a partially drained schedule.
        let mut batch = Vec::new();
        while emitted < MAX_PENDING as u64 {
            // Choose the earliest due event by logical time. Retrace wins an
            // exact tie so a field boundary is always observed before the mix
            // block that shares its timestamp.
            let retrace_at = self.retrace_enabled.then_some(field_ns);
            let dac_at = self.dac_enabled.then_some(Self::sample_time_ns(sample));
            let retrace_first = match (retrace_at, dac_at) {
                (Some(retrace), Some(dac)) => retrace <= dac,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let due_at = if retrace_first {
                retrace_at.expect("retrace time exists")
            } else {
                dac_at.expect("DAC time exists")
            };
            if due_at > target_ns {
                break;
            }
            if self.events.len() + batch.len() >= MAX_PENDING {
                return Err(Error::Busy);
            }
            if retrace_first {
                batch.push(Event {
                    kind: KIND_RETRACE,
                    priority: 0,
                    samples: 0,
                    field,
                });
                field = field.checked_add(1).ok_or(Error::Busy)?;
                field_ns = field_ns.checked_add(field_period).ok_or(Error::Busy)?;
            } else {
                batch.push(Event {
                    kind: KIND_DAC,
                    priority: self.priority,
                    samples: self.block_samples,
                    field,
                });
                sample = sample
                    .checked_add(u64::from(self.block_samples))
                    .ok_or(Error::Busy)?;
            }
            emitted += 1;
        }
        let new_emitted = self.emitted.checked_add(emitted).ok_or(Error::Busy)?;
        self.events.extend(batch);
        self.now_ns = target_ns;
        self.next_field = field;
        self.next_field_ns = field_ns;
        self.next_dac_sample = sample;
        self.emitted = new_emitted;
        Ok([target_ns.to_le_bytes().as_slice(), &emitted.to_le_bytes()].concat())
    }

    /// Drain pending presentation events. Operation 163.
    pub fn events(&mut self, capacity: usize) -> Result<Vec<u8>> {
        if !capacity.is_multiple_of(EVENT_BYTES) {
            return Err(Error::Invalid);
        }
        let count = (capacity / EVENT_BYTES).min(self.events.len());
        let mut out = Vec::with_capacity(count * EVENT_BYTES);
        for _ in 0..count {
            out.extend(
                self.events
                    .pop_front()
                    .expect("bounded event queue")
                    .bytes(),
            );
        }
        Ok(out)
    }

    /// Clear queued presentation events without changing the clock.
    pub fn clear(&mut self) -> Result<Vec<u8>> {
        self.events.clear();
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configure(p: &mut Presentation, standard: u32, flags: u32) -> Result<()> {
        let request = [standard, flags, 560, 3]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        p.configure(&request).map(|_| ())
    }

    #[test]
    fn vi_field_parity_and_retrace_events_are_deterministic() {
        let mut p = Presentation::default();
        configure(&mut p, timing::VI_NTSC, 1).unwrap();
        let query = p.query(32).unwrap();
        assert_eq!(&query[..4], &0u32.to_le_bytes());
        assert_eq!(&query[4..8], &0u32.to_le_bytes());
        assert_eq!(&query[8..16], &0u64.to_le_bytes());
        assert_eq!(&query[16..20], &0u32.to_le_bytes());
        let before = p.clone_events();
        assert!(before.is_empty());
        let reply = p.advance(&16_683_350u64.to_le_bytes()).unwrap();
        assert_eq!(&reply[8..16], &1u64.to_le_bytes());
        let events = p.events(EVENT_BYTES * 2).unwrap();
        assert_eq!(events.len(), EVENT_BYTES);
        assert_eq!(
            u32::from_le_bytes(events[0..4].try_into().unwrap()),
            KIND_RETRACE
        );
        assert_eq!(u64::from_le_bytes(events[16..24].try_into().unwrap()), 0);
        let query = p.query(32).unwrap();
        assert_eq!(&query[8..16], &1u64.to_le_bytes());
        assert_eq!(&query[16..20], &1u32.to_le_bytes());
    }

    #[test]
    fn dac_events_use_exact_sample_blocks_and_priority() {
        let mut p = Presentation::default();
        configure(&mut p, timing::VI_NTSC_120, 2).unwrap();
        // One 560-sample block is 17.48 ms at 32028 Hz, so a 40 ms cursor
        // covers three due DAC callbacks including the one at time zero.
        p.advance(&40_000_000u64.to_le_bytes()).unwrap();
        let events = p.events(EVENT_BYTES * 4).unwrap();
        assert!(events.len() >= EVENT_BYTES * 2);
        let first = &events[..EVENT_BYTES];
        assert_eq!(
            u32::from_le_bytes(first[0..4].try_into().unwrap()),
            KIND_DAC
        );
        assert_eq!(u32::from_le_bytes(first[4..8].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(first[8..12].try_into().unwrap()), 560);
        p.clear().unwrap();
        assert!(p.clone_events().is_empty());
    }

    #[test]
    fn retrace_and_dac_events_follow_logical_time_order() {
        let mut p = Presentation::default();
        configure(&mut p, timing::VI_NTSC, 3).unwrap();
        p.advance(&40_000_000u64.to_le_bytes()).unwrap();
        let events = p.events(EVENT_BYTES * 5).unwrap();
        let records: Vec<(u32, u64)> = events
            .as_chunks::<EVENT_BYTES>()
            .0
            .iter()
            .map(|record| {
                (
                    u32::from_le_bytes(record[0..4].try_into().unwrap()),
                    u64::from_le_bytes(record[16..24].try_into().unwrap()),
                )
            })
            .collect();
        assert_eq!(
            records,
            vec![
                (KIND_DAC, 0),
                (KIND_RETRACE, 0),
                (KIND_DAC, 1),
                (KIND_RETRACE, 1),
                (KIND_DAC, 2),
            ]
        );
    }

    #[test]
    fn unreviewed_configuration_is_rejected() {
        let mut p = Presentation::default();
        let bad = [9u32, 0, 560, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(p.configure(&bad), Err(Error::Unsupported));
        let bad = [0u32, 0, 561, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(p.configure(&bad), Err(Error::Unsupported));
    }

    impl Presentation {
        fn clone_events(&self) -> Vec<Event> {
            self.events.iter().copied().collect()
        }
    }
}
