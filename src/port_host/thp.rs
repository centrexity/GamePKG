//! Host-owned threaded read-ahead for guest-decoded THP streams. The worker
//! copies bounded encoded chunks from a reviewed read-only file grant; no
//! thread handle, callback, native handle or pointer crosses the guest
//! boundary, and decoding stays guest-side.
//!
//! Exact wire layouts (all integers little-endian; capacity is checked before
//! any reply is produced or state is consumed):
//!
//! * Op 191 `thp_read_stream_create` request: `grant u64, start u64,
//!   length u64, chunk u32, slots u32, name_len u32`, then `name_len` path
//!   bytes. Reply: `stream_id u64` (8 bytes). `chunk <= 65536`, `slots` in
//!   `2..=4`, `length <= 64 MiB`, and the grant must be a reviewed kind-1
//!   asset mount. `start + length` is checked for overflow and file bounds.
//! * Op 192 `thp_read_chunk` request: `stream u64, max_bytes u32,
//!   capacity u32` (16 bytes). Reply: `seq u64, offset u64, bytes u32,
//!   flags u32, field u64, dac_sample u64, reserved u32` (44 bytes), then
//!   `bytes` encoded chunk bytes. `max_bytes` must be at least the stream's
//!   chunk size and capacity must be at least `44 + bytes`. With no ready
//!   chunk the call returns `Busy` without consuming anything. `field` and
//!   `dac_sample` are host-derived VI/DAC timeline values supplied by the
//!   `Session` wrapper as arguments to [`Streams::chunk`]; this module copies
//!   them verbatim. `offset` is the absolute byte offset in the grant file.
//! * Op 193 `thp_read_status` request: `stream u64` (8 bytes). Reply:
//!   `stream u64, total u64, consumed u64, queued u32, flags u32, field u64,
//!   dac_sample u64` (48 bytes). Flags: bit 0 recorded worker error, bit 1
//!   read-ahead backpressure (ring full, worker waiting for space), bit 2 EOF.
//! * Op 194 `thp_read_release` request: `stream u64` (8 bytes). Reply empty.
//!   Release is **not** idempotent: an unknown or already-released stream
//!   returns `Denied`. It stops and joins the worker before closing storage.
//!
//! The bounded ring never overwrites or drops bytes: when all slots are full
//! the worker blocks on a condition variable until a chunk is taken or the
//! stream is released. A worker read failure is recorded once; queued chunks
//! are still handed out in order, and the error is returned by `chunk` once
//! the queue drains (status reports it in flags immediately).

use super::{identifier, protocol::Request, Error, Result};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::JoinHandle,
};

pub const CHUNK_HEADER_LEN: usize = 44;
pub const STATUS_LEN: usize = 48;
pub const MAX_CHUNK: u32 = 65_536;
pub const MIN_SLOTS: u32 = 2;
pub const MAX_SLOTS: u32 = 4;
pub const MAX_TOTAL: u64 = 64 * 1024 * 1024;
pub const MAX_NAME: usize = 4096;
pub const MAX_STREAMS: usize = 32;
pub const FLAG_ERROR: u32 = 1;
pub const FLAG_BACKPRESSURE: u32 = 2;
pub const FLAG_EOF: u32 = 4;

fn room(capacity: usize, needed: usize) -> Result<()> {
    if capacity >= needed {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}

/// Minimal byte source for the worker. Implemented by the GamePKG-owned file
/// service adapter; tests supply an in-memory implementation. No type from
/// this trait is ever exposed to guest code.
pub trait ChunkReader: Send + Sync {
    fn read_at(&self, offset: u64, length: usize) -> Result<Vec<u8>>;
    /// Host cleanup. Implementations must make repeated calls harmless.
    fn close(&self) -> Result<()> {
        Ok(())
    }
}

/// Host-only factory used once per stream creation. It validates the grant,
/// path and bounds before any worker exists.
pub trait ReaderFactory: Send + Sync {
    fn open(
        &self,
        grant: u64,
        start: u64,
        length: u64,
        name: &[u8],
    ) -> Result<Arc<dyn ChunkReader>>;
}

struct FilesChunkReader {
    files: Arc<Mutex<super::filesystem::Files>>,
    handle: u64,
    start: u64,
    end: u64,
    closed: AtomicBool,
}

impl ChunkReader for FilesChunkReader {
    fn read_at(&self, offset: u64, length: usize) -> Result<Vec<u8>> {
        let end = offset.checked_add(length as u64).ok_or(Error::Invalid)?;
        if offset < self.start || end > self.end {
            return Err(Error::Invalid);
        }
        let mut files = self.files.lock().map_err(|_| Error::Failed)?;
        let bytes = files.read(self.handle, offset, length)?;
        if bytes.len() != length {
            return Err(Error::Failed);
        }
        Ok(bytes)
    }

    fn close(&self) -> Result<()> {
        if self.closed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        self.files
            .lock()
            .map_err(|_| Error::Failed)?
            .close(self.handle)
    }
}

/// Adapter over the existing session-owned `Arc<Mutex<Files>>`. Its
/// constructor is host-visible inside `port_host` only; guest calls carry just
/// a grant ID and copied path bytes.
pub struct FilesReaderFactory {
    files: Arc<Mutex<super::filesystem::Files>>,
}

impl FilesReaderFactory {
    pub(super) fn new(files: Arc<Mutex<super::filesystem::Files>>) -> Self {
        Self { files }
    }
}

impl ReaderFactory for FilesReaderFactory {
    fn open(
        &self,
        grant: u64,
        start: u64,
        length: u64,
        name: &[u8],
    ) -> Result<Arc<dyn ChunkReader>> {
        let mut files = self.files.lock().map_err(|_| Error::Failed)?;
        if !files.grants().contains(&(grant, 1)) {
            return Err(Error::Denied);
        }
        super::filesystem::path(name, false)?;
        let handle = files.open(grant, 0, name)?;
        let created = (|| {
            let size = files.size(handle)?;
            let end = start.checked_add(length).ok_or(Error::Invalid)?;
            if end > size {
                return Err(Error::Invalid);
            }
            Ok(Arc::new(FilesChunkReader {
                files: self.files.clone(),
                handle,
                start,
                end,
                closed: AtomicBool::new(false),
            }) as Arc<dyn ChunkReader>)
        })();
        if created.is_err() {
            let _ = files.close(handle);
        }
        created
    }
}

struct Chunk {
    seq: u64,
    offset: u64,
    bytes: Vec<u8>,
}

struct Stream {
    start: u64,
    length: u64,
    chunk: usize,
    slots: usize,
    reader: Arc<dyn ChunkReader>,
    queue: VecDeque<Chunk>,
    next_seq: u64,
    next_offset: u64,
    consumed: u64,
    error: Option<Error>,
    stopping: bool,
    releasing: bool,
    backpressure: bool,
    eof: bool,
    worker: Option<JoinHandle<()>>,
}

struct State {
    streams: BTreeMap<u64, Stream>,
}

/// Session-owned registry of read-ahead streams. All mutable state, including
/// worker progress, lives behind this single mutex and its condition variable.
pub struct Streams {
    state: Arc<Mutex<State>>,
    ready: Arc<Condvar>,
    factory: Arc<dyn ReaderFactory>,
}

impl Streams {
    pub fn new(factory: Arc<dyn ReaderFactory>) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                streams: BTreeMap::new(),
            })),
            ready: Arc::new(Condvar::new()),
            factory,
        }
    }

    /// Op 191. Validates all fixed fields, opens a reviewed grant reader, then
    /// starts one bounded internal worker. IDs are never reused.
    pub fn create(&self, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        room(capacity, 8)?;
        let request = decode_create(bytes)?;
        if request.chunk == 0
            || request.chunk > MAX_CHUNK
            || !(MIN_SLOTS..=MAX_SLOTS).contains(&request.slots)
            || request.length == 0
            || request.length > MAX_TOTAL
            || request.name.is_empty()
            || request.name.len() > MAX_NAME
            || request.start.checked_add(request.length).is_none()
        {
            return Err(Error::Invalid);
        }
        let reader =
            self.factory
                .open(request.grant, request.start, request.length, request.name)?;
        let id = identifier()?;
        let spawned = {
            let mut state = self.state.lock().map_err(|_| Error::Failed)?;
            if state.streams.len() >= MAX_STREAMS {
                Err(Error::Busy)
            } else {
                state.streams.insert(
                    id,
                    Stream {
                        start: request.start,
                        length: request.length,
                        chunk: request.chunk as usize,
                        slots: request.slots as usize,
                        reader: reader.clone(),
                        queue: VecDeque::with_capacity(request.slots as usize),
                        next_seq: 0,
                        next_offset: 0,
                        consumed: 0,
                        error: None,
                        stopping: false,
                        releasing: false,
                        backpressure: false,
                        eof: false,
                        worker: None,
                    },
                );
                Ok(())
            }
        };
        if let Err(error) = spawned {
            let _ = reader.close();
            return Err(error);
        }
        let worker = std::thread::Builder::new()
            .name("gamepkg-thp-read".into())
            .spawn({
                let state = self.state.clone();
                let ready = self.ready.clone();
                move || worker(state, ready, id)
            })
            .map_err(|_| Error::Failed);
        match worker {
            Ok(worker) => {
                let mut state = self.state.lock().map_err(|_| Error::Failed)?;
                state.streams.get_mut(&id).ok_or(Error::Failed)?.worker = Some(worker);
                Ok(id.to_le_bytes().to_vec())
            }
            Err(error) => {
                let mut state = self.state.lock().map_err(|_| Error::Failed)?;
                state.streams.remove(&id);
                let _ = reader.close();
                Err(error)
            }
        }
    }

    /// Op 192. Returns the 44-byte header plus one encoded chunk. The host
    /// timeline values are copied into the reply without interpretation.
    pub fn chunk(
        &self,
        bytes: &[u8],
        capacity: usize,
        field: u64,
        dac_sample: u64,
    ) -> Result<Vec<u8>> {
        let request = decode_chunk(bytes)?;
        room(capacity, CHUNK_HEADER_LEN)?;
        let (chunk, flags) = {
            let mut state = self.state.lock().map_err(|_| Error::Failed)?;
            let stream = state
                .streams
                .get_mut(&request.stream)
                .ok_or(Error::Denied)?;
            if stream.releasing {
                return Err(Error::Denied);
            }
            if request.max_bytes < stream.chunk as u32 {
                return Err(Error::Invalid);
            }
            let Some(first) = stream.queue.front() else {
                return Err(stream.error.unwrap_or(Error::Busy));
            };
            room(capacity, CHUNK_HEADER_LEN + first.bytes.len())?;
            let chunk = stream.queue.pop_front().ok_or(Error::Failed)?;
            let flags = if stream.eof && stream.queue.is_empty() {
                FLAG_EOF
            } else {
                0
            };
            stream.consumed += chunk.bytes.len() as u64;
            (chunk, flags)
        };
        self.ready.notify_all();
        let header = encode_chunk_header(
            chunk.seq,
            chunk.offset,
            chunk.bytes.len() as u32,
            flags,
            field,
            dac_sample,
        );
        let mut reply = Vec::with_capacity(CHUNK_HEADER_LEN + chunk.bytes.len());
        reply.extend_from_slice(&header);
        reply.extend_from_slice(&chunk.bytes);
        Ok(reply)
    }

    /// Op 193. Reports progress and the recorded worker flags. A recorded
    /// error is visible here immediately, while `chunk` drains queued bytes
    /// first and only then reports the same error.
    pub fn status(
        &self,
        bytes: &[u8],
        capacity: usize,
        field: u64,
        dac_sample: u64,
    ) -> Result<Vec<u8>> {
        room(capacity, STATUS_LEN)?;
        let stream_id = decode_status(bytes)?;
        let state = self.state.lock().map_err(|_| Error::Failed)?;
        let stream = state.streams.get(&stream_id).ok_or(Error::Denied)?;
        if stream.releasing {
            return Err(Error::Denied);
        }
        let flags = (if stream.error.is_some() {
            FLAG_ERROR
        } else {
            0
        }) | (if stream.backpressure {
            FLAG_BACKPRESSURE
        } else {
            0
        }) | (if stream.eof { FLAG_EOF } else { 0 });
        Ok(encode_status(
            stream_id,
            stream.length,
            stream.consumed,
            stream.queue.len() as u32,
            flags,
            field,
            dac_sample,
        )
        .to_vec())
    }

    /// Op 194. Stops and joins the worker before releasing its reader and
    /// removing the stream. Unknown or released IDs return `Denied`.
    pub fn release(&self, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        room(capacity, 0)?;
        let stream_id = decode_release(bytes)?;
        let (worker, reader) = {
            let mut state = self.state.lock().map_err(|_| Error::Failed)?;
            let stream = state.streams.get_mut(&stream_id).ok_or(Error::Denied)?;
            if stream.releasing {
                return Err(Error::Denied);
            }
            stream.releasing = true;
            stream.stopping = true;
            (stream.worker.take(), stream.reader.clone())
        };
        self.ready.notify_all();
        if let Some(worker) = worker {
            worker.join().map_err(|_| Error::Failed)?;
        }
        reader.close()?;
        let mut state = self.state.lock().map_err(|_| Error::Failed)?;
        state.streams.remove(&stream_id).ok_or(Error::Denied)?;
        Ok(Vec::new())
    }
}

impl Drop for Streams {
    fn drop(&mut self) {
        let workers: Vec<_> = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            state
                .streams
                .values_mut()
                .filter_map(|stream| {
                    stream.stopping = true;
                    let worker = stream.worker.take();
                    worker.map(|worker| (worker, stream.reader.clone()))
                })
                .collect()
        };
        self.ready.notify_all();
        for (worker, reader) in workers {
            let _ = worker.join();
            let _ = reader.close();
        }
    }
}

fn worker(state: Arc<Mutex<State>>, ready: Arc<Condvar>, id: u64) {
    loop {
        let (seq, offset, want, reader) = {
            let mut guard = match state.lock() {
                Ok(guard) => guard,
                Err(_) => return,
            };
            loop {
                let Some(stream) = guard.streams.get_mut(&id) else {
                    return;
                };
                if stream.stopping || stream.error.is_some() {
                    return;
                }
                if stream.next_offset >= stream.length {
                    stream.eof = true;
                    drop(guard);
                    ready.notify_all();
                    return;
                }
                if stream.queue.len() < stream.slots {
                    break;
                }
                stream.backpressure = true;
                guard = match ready.wait(guard) {
                    Ok(guard) => guard,
                    Err(_) => return,
                };
            }
            let stream = guard.streams.get_mut(&id).expect("stream checked above");
            stream.backpressure = false;
            let want = stream
                .chunk
                .min((stream.length - stream.next_offset) as usize);
            let seq = stream.next_seq;
            let offset = stream.start + stream.next_offset;
            let reader = stream.reader.clone();
            (seq, offset, want, reader)
        };
        let result = reader.read_at(offset, want);
        let mut guard = match state.lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        let Some(stream) = guard.streams.get_mut(&id) else {
            return;
        };
        if stream.stopping {
            return;
        }
        match result {
            Ok(bytes) if bytes.len() == want => {
                stream.queue.push_back(Chunk { seq, offset, bytes });
                stream.next_seq = match stream.next_seq.checked_add(1) {
                    Some(seq) => seq,
                    None => {
                        stream.error = Some(Error::Failed);
                        u64::MAX
                    }
                };
                stream.next_offset += want as u64;
            }
            Ok(_) => stream.error = Some(Error::Failed),
            Err(error) => stream.error = Some(error),
        }
        drop(guard);
        ready.notify_all();
    }
}

/// Op 191 wire fields. `name` borrows the request buffer only during create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateRequest<'a> {
    pub grant: u64,
    pub start: u64,
    pub length: u64,
    pub chunk: u32,
    pub slots: u32,
    pub name: &'a [u8],
}

pub fn decode_create(bytes: &[u8]) -> Result<CreateRequest<'_>> {
    let mut r = Request(bytes);
    let grant = r.u64()?;
    let start = r.u64()?;
    let length = r.u64()?;
    let chunk = r.u32()?;
    let slots = r.u32()?;
    let name_len = r.u32()? as usize;
    if name_len > MAX_NAME {
        return Err(Error::Invalid);
    }
    let name = r.bytes(name_len)?;
    r.end()?;
    Ok(CreateRequest {
        grant,
        start,
        length,
        chunk,
        slots,
        name,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkRequest {
    pub stream: u64,
    pub max_bytes: u32,
    pub capacity: u32,
}

pub fn decode_chunk(bytes: &[u8]) -> Result<ChunkRequest> {
    let mut r = Request(bytes);
    let request = ChunkRequest {
        stream: r.u64()?,
        max_bytes: r.u32()?,
        capacity: r.u32()?,
    };
    r.end()?;
    Ok(request)
}

pub fn decode_status(bytes: &[u8]) -> Result<u64> {
    let mut r = Request(bytes);
    let stream = r.u64()?;
    r.end()?;
    Ok(stream)
}

pub fn decode_release(bytes: &[u8]) -> Result<u64> {
    let mut r = Request(bytes);
    let stream = r.u64()?;
    r.end()?;
    Ok(stream)
}

/// Exactly 44 bytes: `seq u64, offset u64, bytes u32, flags u32, field u64,
/// dac_sample u64, reserved u32`, all little-endian. `reserved` is zero.
pub fn encode_chunk_header(
    seq: u64,
    offset: u64,
    bytes: u32,
    flags: u32,
    field: u64,
    dac_sample: u64,
) -> [u8; CHUNK_HEADER_LEN] {
    let mut out = [0u8; CHUNK_HEADER_LEN];
    out[0..8].copy_from_slice(&seq.to_le_bytes());
    out[8..16].copy_from_slice(&offset.to_le_bytes());
    out[16..20].copy_from_slice(&bytes.to_le_bytes());
    out[20..24].copy_from_slice(&flags.to_le_bytes());
    out[24..32].copy_from_slice(&field.to_le_bytes());
    out[32..40].copy_from_slice(&dac_sample.to_le_bytes());
    out[40..44].copy_from_slice(&0u32.to_le_bytes());
    out
}

/// Exactly 48 bytes: `stream u64, total u64, consumed u64, queued u32,
/// flags u32, field u64, dac_sample u64`, all little-endian.
pub fn encode_status(
    stream: u64,
    total: u64,
    consumed: u64,
    queued: u32,
    flags: u32,
    field: u64,
    dac_sample: u64,
) -> [u8; STATUS_LEN] {
    let mut out = [0u8; STATUS_LEN];
    out[0..8].copy_from_slice(&stream.to_le_bytes());
    out[8..16].copy_from_slice(&total.to_le_bytes());
    out[16..24].copy_from_slice(&consumed.to_le_bytes());
    out[24..28].copy_from_slice(&queued.to_le_bytes());
    out[28..32].copy_from_slice(&flags.to_le_bytes());
    out[32..40].copy_from_slice(&field.to_le_bytes());
    out[40..48].copy_from_slice(&dac_sample.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn create_request(
        grant: u64,
        start: u64,
        length: u64,
        chunk: u32,
        slots: u32,
        name: &[u8],
    ) -> Vec<u8> {
        [
            grant.to_le_bytes().as_slice(),
            &start.to_le_bytes(),
            &length.to_le_bytes(),
            &chunk.to_le_bytes(),
            &slots.to_le_bytes(),
            &(name.len() as u32).to_le_bytes(),
            name,
        ]
        .concat()
    }

    fn chunk_request(stream: u64, max_bytes: u32, capacity: usize) -> Vec<u8> {
        [
            stream.to_le_bytes().as_slice(),
            &max_bytes.to_le_bytes(),
            &(capacity as u32).to_le_bytes(),
        ]
        .concat()
    }

    fn wait_until(mut ready: impl FnMut() -> bool) {
        for _ in 0..200_000 {
            if ready() {
                return;
            }
            std::thread::yield_now();
        }
        panic!("worker did not reach the expected state");
    }

    fn status_flags(streams: &Streams, id: u64) -> (u32, u32, u64) {
        let reply = streams.status(&id.to_le_bytes(), STATUS_LEN, 0, 0).unwrap();
        let queued = u32::from_le_bytes(reply[24..28].try_into().unwrap());
        let flags = u32::from_le_bytes(reply[28..32].try_into().unwrap());
        let consumed = u64::from_le_bytes(reply[16..24].try_into().unwrap());
        (queued, flags, consumed)
    }

    struct Gate {
        open: Mutex<bool>,
        changed: Condvar,
    }

    impl Gate {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                open: Mutex::new(false),
                changed: Condvar::new(),
            })
        }
        fn wait(&self) {
            let mut open = self.open.lock().unwrap();
            while !*open {
                open = self.changed.wait(open).unwrap();
            }
        }
        fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.changed.notify_all();
        }
    }

    struct VecReader {
        bytes: Vec<u8>,
        reads: Arc<AtomicUsize>,
        fail_at: Option<usize>,
        gate: Option<Arc<Gate>>,
    }

    impl ChunkReader for VecReader {
        fn read_at(&self, offset: u64, length: usize) -> Result<Vec<u8>> {
            if let Some(gate) = &self.gate {
                gate.wait();
            }
            let count = self.reads.fetch_add(1, Ordering::Relaxed) + 1;
            if self.fail_at == Some(count) {
                return Err(Error::Failed);
            }
            let start = usize::try_from(offset).map_err(|_| Error::Invalid)?;
            let end = start.checked_add(length).ok_or(Error::Invalid)?;
            let bytes = self.bytes.get(start..end).ok_or(Error::Failed)?;
            Ok(bytes.to_vec())
        }
    }

    struct FixedFactory(Arc<dyn ChunkReader>);

    impl ReaderFactory for FixedFactory {
        fn open(
            &self,
            grant: u64,
            _start: u64,
            _length: u64,
            _name: &[u8],
        ) -> Result<Arc<dyn ChunkReader>> {
            if grant != 7 {
                return Err(Error::Denied);
            }
            Ok(self.0.clone())
        }
    }

    fn streams_with(reader: Arc<dyn ChunkReader>) -> Streams {
        Streams::new(Arc::new(FixedFactory(reader)))
    }

    fn next_chunk(streams: &Streams, id: u64, chunk: u32) -> Vec<u8> {
        let request = chunk_request(id, chunk, CHUNK_HEADER_LEN + chunk as usize);
        loop {
            match streams.chunk(&request, CHUNK_HEADER_LEN + chunk as usize, 0, 0) {
                Ok(reply) => return reply,
                Err(Error::Busy) => std::thread::yield_now(),
                Err(error) => panic!("unexpected chunk error {error:?}"),
            }
        }
    }

    #[test]
    fn read_ahead_is_bounded_ordered_and_lossless() {
        let data: Vec<u8> = (0..24u8).collect();
        let reads = Arc::new(AtomicUsize::new(0));
        let reader = Arc::new(VecReader {
            bytes: data.clone(),
            reads: reads.clone(),
            fail_at: None,
            gate: None,
        });
        let streams = streams_with(reader);
        let id = u64::from_le_bytes(
            streams
                .create(&create_request(7, 0, 24, 8, 2, b"movie.thp"), 8)
                .unwrap()
                .try_into()
                .unwrap(),
        );
        wait_until(|| status_flags(&streams, id).0 == 2);
        wait_until(|| status_flags(&streams, id).1 & FLAG_BACKPRESSURE != 0);
        assert_eq!(reads.load(Ordering::Relaxed), 2);

        let first = streams
            .chunk(
                &chunk_request(id, 8, CHUNK_HEADER_LEN + 8),
                CHUNK_HEADER_LEN + 8,
                11,
                22,
            )
            .unwrap();
        assert_eq!(first.len(), CHUNK_HEADER_LEN + 8);
        assert_eq!(&first[..8], &0u64.to_le_bytes());
        assert_eq!(&first[8..16], &0u64.to_le_bytes());
        assert_eq!(&first[16..20], &8u32.to_le_bytes());
        assert_eq!(&first[20..24], &0u32.to_le_bytes());
        assert_eq!(&first[24..32], &11u64.to_le_bytes());
        assert_eq!(&first[32..40], &22u64.to_le_bytes());
        assert_eq!(&first[40..44], &0u32.to_le_bytes());
        assert_eq!(&first[44..], &data[..8]);
        wait_until(|| reads.load(Ordering::Relaxed) == 3);
        // The read counter increments inside the host reader before the worker
        // republishes the chunk into the bounded queue. Wait for the committed
        // queue state, not merely the read, so this assertion is deterministic.
        wait_until(|| status_flags(&streams, id).0 == 2);
        assert_eq!(status_flags(&streams, id).0, 2);

        for seq in 1..3u64 {
            let reply = next_chunk(&streams, id, 8);
            assert_eq!(&reply[..8], &seq.to_le_bytes());
            assert_eq!(&reply[8..16], &(seq * 8).to_le_bytes());
            assert_eq!(
                &reply[CHUNK_HEADER_LEN..],
                &data[seq as usize * 8..(seq as usize + 1) * 8]
            );
        }
        let (queued, flags, consumed) = status_flags(&streams, id);
        assert_eq!((queued, consumed), (0, 24));
        assert_ne!(flags & FLAG_EOF, 0);
        assert_eq!(streams.release(&id.to_le_bytes(), 0), Ok(Vec::new()));
    }

    #[test]
    fn busy_empty_and_capacity_validation_never_consume() {
        let gate = Gate::new();
        let reads = Arc::new(AtomicUsize::new(0));
        let reader = Arc::new(VecReader {
            bytes: vec![1, 2, 3, 4],
            reads: reads.clone(),
            fail_at: None,
            gate: Some(gate.clone()),
        });
        let streams = streams_with(reader);
        let id = u64::from_le_bytes(
            streams
                .create(&create_request(7, 0, 4, 4, 2, b"a"), 8)
                .unwrap()
                .try_into()
                .unwrap(),
        );
        assert_eq!(
            streams.chunk(
                &chunk_request(id, 4, CHUNK_HEADER_LEN + 4),
                CHUNK_HEADER_LEN + 4,
                0,
                0
            ),
            Err(Error::Busy)
        );
        assert_eq!(status_flags(&streams, id).2, 0);
        gate.open();
        wait_until(|| status_flags(&streams, id).0 == 1);
        assert_eq!(
            streams.chunk(
                &chunk_request(id, 3, CHUNK_HEADER_LEN + 4),
                CHUNK_HEADER_LEN + 4,
                0,
                0
            ),
            Err(Error::Invalid)
        );
        assert_eq!(
            streams.chunk(
                &chunk_request(id, 4, CHUNK_HEADER_LEN + 3),
                CHUNK_HEADER_LEN + 3,
                0,
                0
            ),
            Err(Error::Invalid)
        );
        assert_eq!(status_flags(&streams, id).0, 1);
        assert_eq!(status_flags(&streams, id).2, 0);
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        let reply = streams
            .chunk(
                &chunk_request(id, 4, CHUNK_HEADER_LEN + 4),
                CHUNK_HEADER_LEN + 4,
                9,
                10,
            )
            .unwrap();
        assert_eq!(&reply[24..32], &9u64.to_le_bytes());
        assert_eq!(&reply[32..40], &10u64.to_le_bytes());
        assert_eq!(&reply[CHUNK_HEADER_LEN..], &[1, 2, 3, 4]);
    }

    #[test]
    fn backpressure_is_explicit_and_worker_error_is_returned_after_drain() {
        let reads = Arc::new(AtomicUsize::new(0));
        let reader = Arc::new(VecReader {
            bytes: (0..12u8).collect(),
            reads: reads.clone(),
            fail_at: Some(2),
            gate: None,
        });
        let streams = streams_with(reader);
        let id = u64::from_le_bytes(
            streams
                .create(&create_request(7, 0, 12, 4, 2, b"a"), 8)
                .unwrap()
                .try_into()
                .unwrap(),
        );
        wait_until(|| status_flags(&streams, id).1 & FLAG_ERROR != 0);
        assert_eq!(reads.load(Ordering::Relaxed), 2);
        assert_eq!(status_flags(&streams, id).0, 1);
        let first = next_chunk(&streams, id, 4);
        assert_eq!(&first[CHUNK_HEADER_LEN..], &[0, 1, 2, 3]);
        assert_eq!(
            streams.chunk(
                &chunk_request(id, 4, CHUNK_HEADER_LEN + 4),
                CHUNK_HEADER_LEN + 4,
                0,
                0
            ),
            Err(Error::Failed)
        );
        assert_eq!(streams.release(&id.to_le_bytes(), 0), Ok(Vec::new()));
    }

    #[test]
    fn create_caps_and_invalid_grants_are_rejected() {
        let reader = Arc::new(VecReader {
            bytes: vec![0; 64],
            reads: Arc::new(AtomicUsize::new(0)),
            fail_at: None,
            gate: None,
        });
        let streams = streams_with(reader);
        for (chunk, slots, length) in [
            (0, 2, 8),
            (MAX_CHUNK + 1, 2, 8),
            (8, 1, 8),
            (8, 5, 8),
            (8, 2, 0),
            (8, 2, MAX_TOTAL + 1),
        ] {
            assert_eq!(
                streams.create(&create_request(7, 0, length, chunk, slots, b"a"), 8),
                Err(Error::Invalid)
            );
        }
        assert_eq!(
            streams.create(&create_request(9, 0, 8, 8, 2, b"a"), 8),
            Err(Error::Denied)
        );
        assert!(streams
            .create(&create_request(7, u64::MAX, 8, 8, 2, b"a"), 8)
            .is_err());
    }

    #[test]
    fn release_stops_worker_is_not_idempotent_and_drop_joins() {
        let gate = Gate::new();
        let reads = Arc::new(AtomicUsize::new(0));
        let reader = Arc::new(VecReader {
            bytes: vec![7; 8],
            reads: reads.clone(),
            fail_at: None,
            gate: Some(gate.clone()),
        });
        let streams = streams_with(reader);
        let id = u64::from_le_bytes(
            streams
                .create(&create_request(7, 0, 8, 8, 2, b"a"), 8)
                .unwrap()
                .try_into()
                .unwrap(),
        );
        assert_eq!(streams.release(&id.to_le_bytes(), 0), Ok(Vec::new()));
        gate.open();
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        assert_eq!(streams.release(&id.to_le_bytes(), 0), Err(Error::Denied));
        assert_eq!(
            streams.status(&id.to_le_bytes(), STATUS_LEN, 0, 0),
            Err(Error::Denied)
        );
        assert_eq!(
            streams.chunk(
                &chunk_request(id, 8, CHUNK_HEADER_LEN + 8),
                CHUNK_HEADER_LEN + 8,
                0,
                0
            ),
            Err(Error::Denied)
        );

        let gate = Gate::new();
        let reads = Arc::new(AtomicUsize::new(0));
        let reader = Arc::new(VecReader {
            bytes: vec![7; 8],
            reads: reads.clone(),
            fail_at: None,
            gate: Some(gate.clone()),
        });
        let streams = streams_with(reader);
        streams
            .create(&create_request(7, 0, 8, 8, 2, b"a"), 8)
            .unwrap();
        drop(streams);
        gate.open();
        assert_eq!(reads.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn grant_reader_enforces_kind_path_and_bounds() {
        let directory = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..16u8).collect();
        std::fs::write(directory.path().join("movie.thp"), &data).unwrap();
        let files = Arc::new(Mutex::new(super::super::filesystem::Files::default()));
        let asset = files
            .lock()
            .unwrap()
            .grant_directory(
                cap_std::fs::Dir::open_ambient_dir(directory.path(), cap_std::ambient_authority())
                    .unwrap(),
                super::super::filesystem::Access::Assets,
            )
            .unwrap();
        let save = files
            .lock()
            .unwrap()
            .grant_save_quota(
                cap_std::fs::Dir::open_ambient_dir(directory.path(), cap_std::ambient_authority())
                    .unwrap(),
                1024,
            )
            .unwrap();
        let streams = Streams::new(Arc::new(FilesReaderFactory::new(files.clone())));
        assert_eq!(
            streams.create(&create_request(save, 0, 8, 8, 2, b"movie.thp"), 8),
            Err(Error::Denied)
        );
        assert_eq!(
            streams.create(&create_request(asset, 12, 8, 8, 2, b"movie.thp"), 8),
            Err(Error::Invalid)
        );
        assert_eq!(
            streams.create(&create_request(asset, 0, 8, 8, 2, b"../bad"), 8),
            Err(Error::Invalid)
        );
        let id = u64::from_le_bytes(
            streams
                .create(&create_request(asset, 4, 12, 4, 2, b"movie.thp"), 8)
                .unwrap()
                .try_into()
                .unwrap(),
        );
        for seq in 0..3u64 {
            let reply = next_chunk(&streams, id, 4);
            assert_eq!(&reply[..8], &seq.to_le_bytes());
            assert_eq!(&reply[8..16], &(4 + seq * 4).to_le_bytes());
            assert_eq!(
                &reply[CHUNK_HEADER_LEN..],
                &data[4 + seq as usize * 4..8 + seq as usize * 4]
            );
        }
        assert_eq!(streams.release(&id.to_le_bytes(), 0), Ok(Vec::new()));
    }
}
