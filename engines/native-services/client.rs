//! Trusted generated-binding transport, not game source. Compile as staticlib
//! or include in the launcher's generated Rust bootstrap. No external crates.
//! The trusted bootstrap binds the compatibility-layer dispatcher before game code starts.
#![deny(unsafe_op_in_unsafe_fn)]
use std::{
    fs::File,
    io::{Read, Write},
    sync::Mutex,
};
const MAX: usize = 16 * 1024 * 1024;
type Reply = std::result::Result<Vec<u8>, i32>;
type LocalDispatch = dyn FnMut(u32, &[u8], u32) -> Reply + Send;
enum Client {
    Pipe(Pipe),
    InProcess(Box<LocalDispatch>),
}
static CLIENT: Mutex<Option<Client>> = Mutex::new(None);
struct Pipe {
    input: File,
    output: File,
}

/// Host bootstrap only. Takes ownership of already validated, dedicated pipe
/// handles. On Unix these are file descriptors; on Windows real HANDLE values,
/// not CRT descriptors. Never include this declaration in game bindings.
pub fn connect(input: File, output: File) -> std::io::Result<()> {
    install(Client::Pipe(Pipe { input, output }))
}

/// Trusted bootstrap only. Install the compatibility layer's dispatcher inside
/// this executable. The callback must not call back into the generated client.
pub fn connect_local(
    dispatch: impl FnMut(u32, &[u8], u32) -> Reply + Send + 'static,
) -> std::io::Result<()> {
    install(Client::InProcess(Box::new(dispatch)))
}

fn install(client: Client) -> std::io::Result<()> {
    let mut slot = CLIENT
        .lock()
        .map_err(|_| std::io::Error::other("port client lock poisoned"))?;
    if slot.is_some() {
        return Err(std::io::Error::other("port client already bound"));
    }
    *slot = Some(client);
    Ok(())
}
/// Trusted teardown only. Drops the active connection and revokes the binding.
pub fn disconnect() {
    if let Ok(mut slot) = CLIENT.lock() {
        *slot = None;
    }
}
impl Pipe {
    fn call(&mut self, operation: u32, request: &[u8], capacity: u32) -> std::io::Result<Reply> {
        self.output.write_all(b"GPH1")?;
        self.output.write_all(&operation.to_le_bytes())?;
        self.output
            .write_all(&(request.len() as u32).to_le_bytes())?;
        self.output.write_all(&capacity.to_le_bytes())?;
        self.output.write_all(request)?;
        self.output.flush()?;
        let mut header = [0; 8];
        self.input.read_exact(&mut header)?;
        let status = i32::from_le_bytes(header[..4].try_into().unwrap());
        let len = u32::from_le_bytes(header[4..].try_into().unwrap());
        if len > capacity
            || len as usize > MAX
            || (status != 0 && len != 0)
            || !(-6..=0).contains(&status)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid host response",
            ));
        }
        let mut reply = vec![0; len as usize];
        self.input.read_exact(&mut reply)?;
        Ok(if status == 0 { Ok(reply) } else { Err(status) })
    }
}

impl Client {
    fn call(&mut self, operation: u32, request: &[u8], capacity: u32) -> std::io::Result<Reply> {
        let reply = match self {
            Self::Pipe(pipe) => pipe.call(operation, request, capacity)?,
            Self::InProcess(dispatch) => dispatch(operation, request, capacity),
        };
        let valid = match &reply {
            Ok(bytes) => bytes.len() <= capacity as usize,
            Err(status) => (-6..=-1).contains(status),
        };
        if !valid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid service response",
            ));
        }
        Ok(reply)
    }
}

/// Native C/Rust trampoline. Valid buffers are a trusted-binding contract;
/// untrusted pointers must never be accepted in the separate host process.
#[no_mangle]
pub unsafe extern "C" fn gamepkg_port_call(
    operation: u32,
    request: *const u8,
    length: u32,
    reply: *mut u8,
    capacity: u32,
) -> i32 {
    if length as usize > MAX
        || capacity as usize > MAX
        || (request.is_null() && length != 0)
        || (reply.is_null() && capacity != 0)
    {
        return -1;
    }
    // Copy first so a game may safely reuse one buffer for request and reply.
    let bytes = if length == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(request, length as usize) }.to_vec()
    };
    let Ok(mut slot) = CLIENT.lock() else {
        return -3;
    };
    let Some(client) = slot.as_mut() else {
        return -4;
    };
    match client.call(operation, &bytes, capacity) {
        Ok(Ok(bytes)) => {
            if !bytes.is_empty() {
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), reply, bytes.len()) };
            }
            bytes.len() as i32
        }
        Ok(Err(status)) => status,
        Err(_) => {
            *slot = None;
            -3
        }
    }
}

/// Local trusted text validator. Pointer validity belongs to the generated
/// binding, just like gamepkg_port_call; no game pointer enters the host process.
/// This pure value operation has no filesystem, environment or device access.
/// # Safety
/// Nonempty input must refer to a readable, immutable allocation for this call.
#[no_mangle]
pub unsafe extern "C" fn gamepkg_port_utf8_validate(
    bytes: *const u8,
    length: u32,
    mode: u32,
) -> i32 {
    if mode > 1 || length as usize > MAX || (bytes.is_null() && length != 0) {
        return -1;
    }
    let bytes = if length == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, length as usize) }
    };
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => return -1,
    };
    if mode == 1
        && (text.is_empty()
            || text == "."
            || text == ".."
            || text.contains(['/', '\\'])
            || text.chars().any(char::is_control))
    {
        return -1;
    }
    0
}

/// Safe dependency-free generated Rust binding. The bootstrap, not game source,
/// provides the unsafe trampoline; game source needs no extern or unsafe block.
pub fn call(operation: u32, request: &[u8], reply: &mut [u8]) -> std::result::Result<usize, i32> {
    if request.len() > MAX || reply.len() > MAX {
        return Err(-1);
    }
    let result = unsafe {
        gamepkg_port_call(
            operation,
            request.as_ptr(),
            request.len() as u32,
            reply.as_mut_ptr(),
            reply.len() as u32,
        )
    };
    if result < 0 {
        Err(result)
    } else {
        Ok(result as usize)
    }
}
/// Validate without importing unreviewed standard-library routines into a
/// game object. The immutable borrow keeps validated bytes stable until return.
pub fn text_from_utf8(bytes: &[u8]) -> std::result::Result<&str, i32> {
    validated_text(bytes, 0)
}
/// A nonempty UTF-8 component excluding separators, dot entries and controls.
/// Host portable-path validation remains authoritative for actual file access.
pub fn text_component(bytes: &[u8]) -> std::result::Result<&str, i32> {
    validated_text(bytes, 1)
}
fn validated_text(bytes: &[u8], mode: u32) -> std::result::Result<&str, i32> {
    unsafe extern "C" {
        fn gamepkg_port_utf8_validate(bytes: *const u8, length: u32, mode: u32) -> i32;
    }
    if bytes.len() > MAX {
        return Err(-1);
    }
    if unsafe { gamepkg_port_utf8_validate(bytes.as_ptr(), bytes.len() as u32, mode) } != 0 {
        return Err(-1);
    }
    // The trusted runtime validated this exact immutable allocation.
    Ok(unsafe { std::str::from_utf8_unchecked(bytes) })
}

// Safe helpers for generated Rust ports. These are supplied by GamePKG, not
// copied into signed game source by its author. No game Cargo dependency.
pub fn version() -> std::result::Result<u32, i32> {
    let mut reply = [0; 4];
    if call(0, &[], &mut reply)? != 4 {
        return Err(-3);
    }
    Ok(u32::from_le_bytes(reply))
}

// Compile-time SIMD backend for native ports. Game source calls the stable
// helpers below; only this GamePKG-owned source sees target features, CPUID
// concepts and architecture intrinsics. There is no service call, runtime
// dispatch or CPU identity in the generated instruction path. Change the
// backend here to recompile games against a different reviewed implementation;
// the SDK source identity pins the exact code in every native receipt.
#[cfg(target_arch = "aarch64")]
use core::arch::aarch64 as gamepkg_simd_arch;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
use core::arch::wasm32 as gamepkg_simd_arch;

// The Wasm backend uses strict, portable 128-bit SIMD; eight-lane operations
// split into two four-lane vectors. All reductions retain their fixed order.
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
macro_rules! wasm_binary_impl {
    ($name:ident, $ty:ty) => {
        #[inline]
        fn $name(
            a: [$ty; 4],
            b: [$ty; 4],
            op: fn(gamepkg_simd_arch::v128, gamepkg_simd_arch::v128) -> gamepkg_simd_arch::v128,
        ) -> [$ty; 4] {
            let mut out = a;
            // Exactly four 32-bit lanes. Both concrete types accept all bits.
            unsafe {
                let av = gamepkg_simd_arch::v128_load(a.as_ptr().cast());
                let bv = gamepkg_simd_arch::v128_load(b.as_ptr().cast());
                gamepkg_simd_arch::v128_store(out.as_mut_ptr().cast(), op(av, bv));
            }
            out
        }
    };
}
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
wasm_binary_impl!(wasm_binary_u32, u32);
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
wasm_binary_impl!(wasm_binary_f32, f32);

#[cfg(all(target_arch = "x86", target_feature = "sse2"))]
use core::arch::x86 as gamepkg_simd_arch;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use core::arch::x86_64 as gamepkg_simd_arch;

#[inline]
pub fn simd_u32x4_add(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    #[cfg(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64"
    ))]
    {
        unsafe { simd_u32x4_add_impl(a, b) }
    }
    #[cfg(not(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64"
    )))]
    {
        simd_u32x4_add_impl(a, b)
    }
}
#[inline]
pub fn simd_u32x8_add(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "avx2"
    ))]
    {
        unsafe { simd_u32x8_add_impl(a, b) }
    }
    #[cfg(not(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "avx2"
    )))]
    {
        simd_u32x8_add_impl(a, b)
    }
}
#[inline]
pub fn simd_f32x4_add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    #[cfg(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64"
    ))]
    {
        unsafe { simd_f32x4_add_impl(a, b) }
    }
    #[cfg(not(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64"
    )))]
    {
        simd_f32x4_add_impl(a, b)
    }
}
#[inline]
pub fn simd_f32x4_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    #[cfg(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64"
    ))]
    {
        unsafe { simd_f32x4_mul_impl(a, b) }
    }
    #[cfg(not(any(
        all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ),
        target_arch = "aarch64"
    )))]
    {
        simd_f32x4_mul_impl(a, b)
    }
}
#[inline]
pub fn simd_f32x8_add(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "avx2"
    ))]
    {
        unsafe { simd_f32x8_add_impl(a, b) }
    }
    #[cfg(not(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "avx2"
    )))]
    {
        simd_f32x8_add_impl(a, b)
    }
}
#[inline]
pub fn simd_f32x8_mul(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "avx2"
    ))]
    {
        unsafe { simd_f32x8_mul_impl(a, b) }
    }
    #[cfg(not(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "avx2"
    )))]
    {
        simd_f32x8_mul_impl(a, b)
    }
}
/// Fixed-order reductions keep results identical across reviewed backends.
#[inline]
pub fn simd_u32x8_wrapping_sum(v: [u32; 8]) -> u32 {
    v.into_iter().fold(0u32, u32::wrapping_add)
}
#[inline]
pub fn simd_f32x4_sum(v: [f32; 4]) -> f32 {
    ((v[0] + v[1]) + v[2]) + v[3]
}
#[inline]
pub fn simd_f32x8_sum(v: [f32; 8]) -> f32 {
    let mut total = v[0];
    for lane in &v[1..] {
        total += *lane;
    }
    total
}

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
#[target_feature(enable = "sse2")]
#[inline]
unsafe fn simd_u32x4_add_impl(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    unsafe {
        let av = gamepkg_simd_arch::_mm_loadu_si128(a.as_ptr().cast());
        let bv = gamepkg_simd_arch::_mm_loadu_si128(b.as_ptr().cast());
        let mut out = [0u32; 4];
        gamepkg_simd_arch::_mm_storeu_si128(
            out.as_mut_ptr().cast(),
            gamepkg_simd_arch::_mm_add_epi32(av, bv),
        );
        out
    }
}
#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn simd_u32x4_add_impl(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    unsafe {
        let mut out = [0u32; 4];
        let value = gamepkg_simd_arch::vaddq_u32(
            gamepkg_simd_arch::vld1q_u32(a.as_ptr()),
            gamepkg_simd_arch::vld1q_u32(b.as_ptr()),
        );
        gamepkg_simd_arch::vst1q_u32(out.as_mut_ptr(), value);
        out
    }
}
#[cfg(not(any(
    all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ),
    target_arch = "aarch64"
)))]
#[inline]
fn simd_u32x4_add_impl(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_binary_u32(a, b, |a, b| gamepkg_simd_arch::i32x4_add(a, b))
    }
    #[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
    {
        std::array::from_fn(|i| a[i].wrapping_add(b[i]))
    }
}

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "avx2"
))]
#[target_feature(enable = "avx,avx2")]
#[inline]
unsafe fn simd_u32x8_add_impl(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
    unsafe {
        let av = gamepkg_simd_arch::_mm256_loadu_si256(a.as_ptr().cast());
        let bv = gamepkg_simd_arch::_mm256_loadu_si256(b.as_ptr().cast());
        let mut out = [0u32; 8];
        gamepkg_simd_arch::_mm256_storeu_si256(
            out.as_mut_ptr().cast(),
            gamepkg_simd_arch::_mm256_add_epi32(av, bv),
        );
        out
    }
}
#[cfg(not(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "avx2"
)))]
#[inline]
fn simd_u32x8_add_impl(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
    let [a0, a1] = split_u32x8(a);
    let [b0, b1] = split_u32x8(b);
    let out0 = simd_u32x4_add(a0, b0);
    let out1 = simd_u32x4_add(a1, b1);
    [
        out0[0], out0[1], out0[2], out0[3], out1[0], out1[1], out1[2], out1[3],
    ]
}
#[allow(dead_code)]
#[inline]
fn split_u32x8(v: [u32; 8]) -> [[u32; 4]; 2] {
    [[v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], v[7]]]
}

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
#[target_feature(enable = "sse2")]
#[inline]
unsafe fn simd_f32x4_add_impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    unsafe {
        let av = gamepkg_simd_arch::_mm_loadu_ps(a.as_ptr());
        let bv = gamepkg_simd_arch::_mm_loadu_ps(b.as_ptr());
        let mut out = [0f32; 4];
        gamepkg_simd_arch::_mm_storeu_ps(out.as_mut_ptr(), gamepkg_simd_arch::_mm_add_ps(av, bv));
        out
    }
}
#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn simd_f32x4_add_impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    unsafe {
        let mut out = [0f32; 4];
        let value = gamepkg_simd_arch::vaddq_f32(
            gamepkg_simd_arch::vld1q_f32(a.as_ptr()),
            gamepkg_simd_arch::vld1q_f32(b.as_ptr()),
        );
        gamepkg_simd_arch::vst1q_f32(out.as_mut_ptr(), value);
        out
    }
}
#[cfg(not(any(
    all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ),
    target_arch = "aarch64"
)))]
#[inline]
fn simd_f32x4_add_impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_binary_f32(a, b, |a, b| gamepkg_simd_arch::f32x4_add(a, b))
    }
    #[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
    {
        std::array::from_fn(|i| a[i] + b[i])
    }
}

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
#[target_feature(enable = "sse2")]
#[inline]
unsafe fn simd_f32x4_mul_impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    unsafe {
        let av = gamepkg_simd_arch::_mm_loadu_ps(a.as_ptr());
        let bv = gamepkg_simd_arch::_mm_loadu_ps(b.as_ptr());
        let mut out = [0f32; 4];
        gamepkg_simd_arch::_mm_storeu_ps(out.as_mut_ptr(), gamepkg_simd_arch::_mm_mul_ps(av, bv));
        out
    }
}
#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn simd_f32x4_mul_impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    unsafe {
        let mut out = [0f32; 4];
        let value = gamepkg_simd_arch::vmulq_f32(
            gamepkg_simd_arch::vld1q_f32(a.as_ptr()),
            gamepkg_simd_arch::vld1q_f32(b.as_ptr()),
        );
        gamepkg_simd_arch::vst1q_f32(out.as_mut_ptr(), value);
        out
    }
}
#[cfg(not(any(
    all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ),
    target_arch = "aarch64"
)))]
#[inline]
fn simd_f32x4_mul_impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        wasm_binary_f32(a, b, |a, b| gamepkg_simd_arch::f32x4_mul(a, b))
    }
    #[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
    {
        std::array::from_fn(|i| a[i] * b[i])
    }
}

#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "avx2"
))]
#[target_feature(enable = "avx,avx2")]
#[inline]
unsafe fn simd_f32x8_add_impl(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    unsafe {
        let av = gamepkg_simd_arch::_mm256_loadu_ps(a.as_ptr());
        let bv = gamepkg_simd_arch::_mm256_loadu_ps(b.as_ptr());
        let mut out = [0f32; 8];
        gamepkg_simd_arch::_mm256_storeu_ps(
            out.as_mut_ptr(),
            gamepkg_simd_arch::_mm256_add_ps(av, bv),
        );
        out
    }
}
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "avx2"
))]
#[target_feature(enable = "avx,avx2")]
#[inline]
unsafe fn simd_f32x8_mul_impl(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    unsafe {
        let av = gamepkg_simd_arch::_mm256_loadu_ps(a.as_ptr());
        let bv = gamepkg_simd_arch::_mm256_loadu_ps(b.as_ptr());
        let mut out = [0f32; 8];
        gamepkg_simd_arch::_mm256_storeu_ps(
            out.as_mut_ptr(),
            gamepkg_simd_arch::_mm256_mul_ps(av, bv),
        );
        out
    }
}
#[cfg(not(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "avx2"
)))]
#[inline]
fn simd_f32x8_add_impl(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    let [a0, a1] = split_f32x8(a);
    let [b0, b1] = split_f32x8(b);
    let out0 = simd_f32x4_add(a0, b0);
    let out1 = simd_f32x4_add(a1, b1);
    [
        out0[0], out0[1], out0[2], out0[3], out1[0], out1[1], out1[2], out1[3],
    ]
}
#[cfg(not(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "avx2"
)))]
#[inline]
fn simd_f32x8_mul_impl(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    let [a0, a1] = split_f32x8(a);
    let [b0, b1] = split_f32x8(b);
    let out0 = simd_f32x4_mul(a0, b0);
    let out1 = simd_f32x4_mul(a1, b1);
    [
        out0[0], out0[1], out0[2], out0[3], out1[0], out1[1], out1[2], out1[3],
    ]
}
#[allow(dead_code)]
#[inline]
fn split_f32x8(v: [f32; 8]) -> [[f32; 4]; 2] {
    [[v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], v[7]]]
}
// Additional fixed-width operations use the same compile-time backend policy.
// Binary helpers are generated from one reviewed template so every width and
// backend keeps identical lane order and error behavior.
macro_rules! gamepkg_simd_f32x4_binary {
    ($name:ident, $impl:ident, $scalar:expr, $sse:ident, $neon:ident, $wasm:ident) => {
        #[inline]
        pub fn $name(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            #[cfg(any(
                all(
                    any(target_arch = "x86", target_arch = "x86_64"),
                    target_feature = "sse2"
                ),
                target_arch = "aarch64"
            ))]
            {
                unsafe { $impl(a, b) }
            }
            #[cfg(not(any(
                all(
                    any(target_arch = "x86", target_arch = "x86_64"),
                    target_feature = "sse2"
                ),
                target_arch = "aarch64"
            )))]
            {
                $impl(a, b)
            }
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        #[target_feature(enable = "sse2")]
        #[inline]
        unsafe fn $impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            unsafe {
                let av = gamepkg_simd_arch::_mm_loadu_ps(a.as_ptr());
                let bv = gamepkg_simd_arch::_mm_loadu_ps(b.as_ptr());
                let mut out = [0f32; 4];
                gamepkg_simd_arch::_mm_storeu_ps(out.as_mut_ptr(), gamepkg_simd_arch::$sse(av, bv));
                out
            }
        }
        #[cfg(target_arch = "aarch64")]
        #[inline]
        unsafe fn $impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            unsafe {
                let mut out = [0f32; 4];
                let value = gamepkg_simd_arch::$neon(
                    gamepkg_simd_arch::vld1q_f32(a.as_ptr()),
                    gamepkg_simd_arch::vld1q_f32(b.as_ptr()),
                );
                gamepkg_simd_arch::vst1q_f32(out.as_mut_ptr(), value);
                out
            }
        }
        #[cfg(not(any(
            all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "sse2"
            ),
            target_arch = "aarch64"
        )))]
        #[inline]
        fn $impl(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
            #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
            {
                wasm_binary_f32(a, b, |a, b| gamepkg_simd_arch::$wasm(a, b))
            }
            #[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
            {
                std::array::from_fn(|i| ($scalar)(a[i], b[i]))
            }
        }
    };
}
macro_rules! gamepkg_simd_f32x8_binary {
    ($name:ident, $impl:ident, $scalar:expr, $x4:ident, $avx:ident) => {
        #[inline]
        pub fn $name(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
            #[cfg(all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "avx2"
            ))]
            {
                unsafe { $impl(a, b) }
            }
            #[cfg(not(all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "avx2"
            )))]
            {
                $impl(a, b)
            }
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "avx2"
        ))]
        #[target_feature(enable = "avx,avx2")]
        #[inline]
        unsafe fn $impl(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
            unsafe {
                let av = gamepkg_simd_arch::_mm256_loadu_ps(a.as_ptr());
                let bv = gamepkg_simd_arch::_mm256_loadu_ps(b.as_ptr());
                let mut out = [0f32; 8];
                gamepkg_simd_arch::_mm256_storeu_ps(
                    out.as_mut_ptr(),
                    gamepkg_simd_arch::$avx(av, bv),
                );
                out
            }
        }
        #[cfg(not(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "avx2"
        )))]
        #[inline]
        fn $impl(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
            let [a0, a1] = split_f32x8(a);
            let [b0, b1] = split_f32x8(b);
            let out0 = $x4(a0, b0);
            let out1 = $x4(a1, b1);
            [
                out0[0], out0[1], out0[2], out0[3], out1[0], out1[1], out1[2], out1[3],
            ]
        }
    };
}
macro_rules! gamepkg_simd_u32x4_binary {
    ($name:ident, $impl:ident, $scalar:expr, $sse:ident, $neon:ident, $wasm:ident) => {
        #[inline]
        pub fn $name(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
            #[cfg(any(
                all(
                    any(target_arch = "x86", target_arch = "x86_64"),
                    target_feature = "sse2"
                ),
                target_arch = "aarch64"
            ))]
            {
                unsafe { $impl(a, b) }
            }
            #[cfg(not(any(
                all(
                    any(target_arch = "x86", target_arch = "x86_64"),
                    target_feature = "sse2"
                ),
                target_arch = "aarch64"
            )))]
            {
                $impl(a, b)
            }
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "sse2"
        ))]
        #[target_feature(enable = "sse2")]
        #[inline]
        unsafe fn $impl(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
            unsafe {
                let av = gamepkg_simd_arch::_mm_loadu_si128(a.as_ptr().cast());
                let bv = gamepkg_simd_arch::_mm_loadu_si128(b.as_ptr().cast());
                let mut out = [0u32; 4];
                gamepkg_simd_arch::_mm_storeu_si128(
                    out.as_mut_ptr().cast(),
                    gamepkg_simd_arch::$sse(av, bv),
                );
                out
            }
        }
        #[cfg(target_arch = "aarch64")]
        #[inline]
        unsafe fn $impl(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
            unsafe {
                let mut out = [0u32; 4];
                let value = gamepkg_simd_arch::$neon(
                    gamepkg_simd_arch::vld1q_u32(a.as_ptr()),
                    gamepkg_simd_arch::vld1q_u32(b.as_ptr()),
                );
                gamepkg_simd_arch::vst1q_u32(out.as_mut_ptr(), value);
                out
            }
        }
        #[cfg(not(any(
            all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "sse2"
            ),
            target_arch = "aarch64"
        )))]
        #[inline]
        fn $impl(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
            #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
            {
                wasm_binary_u32(a, b, |a, b| gamepkg_simd_arch::$wasm(a, b))
            }
            #[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
            {
                std::array::from_fn(|i| ($scalar)(a[i], b[i]))
            }
        }
    };
}
macro_rules! gamepkg_simd_u32x8_binary {
    ($name:ident, $impl:ident, $scalar:expr, $x4:ident, $avx:ident) => {
        #[inline]
        pub fn $name(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
            #[cfg(all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "avx2"
            ))]
            {
                unsafe { $impl(a, b) }
            }
            #[cfg(not(all(
                any(target_arch = "x86", target_arch = "x86_64"),
                target_feature = "avx2"
            )))]
            {
                $impl(a, b)
            }
        }
        #[cfg(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "avx2"
        ))]
        #[target_feature(enable = "avx,avx2")]
        #[inline]
        unsafe fn $impl(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
            unsafe {
                let av = gamepkg_simd_arch::_mm256_loadu_si256(a.as_ptr().cast());
                let bv = gamepkg_simd_arch::_mm256_loadu_si256(b.as_ptr().cast());
                let mut out = [0u32; 8];
                gamepkg_simd_arch::_mm256_storeu_si256(
                    out.as_mut_ptr().cast(),
                    gamepkg_simd_arch::$avx(av, bv),
                );
                out
            }
        }
        #[cfg(not(all(
            any(target_arch = "x86", target_arch = "x86_64"),
            target_feature = "avx2"
        )))]
        #[inline]
        fn $impl(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
            let [a0, a1] = split_u32x8(a);
            let [b0, b1] = split_u32x8(b);
            let out0 = $x4(a0, b0);
            let out1 = $x4(a1, b1);
            [
                out0[0], out0[1], out0[2], out0[3], out1[0], out1[1], out1[2], out1[3],
            ]
        }
    };
}

gamepkg_simd_f32x4_binary!(
    simd_f32x4_sub,
    simd_f32x4_sub_impl,
    |x: f32, y: f32| x - y,
    _mm_sub_ps,
    vsubq_f32,
    f32x4_sub
);
gamepkg_simd_f32x4_binary!(
    simd_f32x4_div,
    simd_f32x4_div_impl,
    |x: f32, y: f32| x / y,
    _mm_div_ps,
    vdivq_f32,
    f32x4_div
);
gamepkg_simd_f32x8_binary!(
    simd_f32x8_sub,
    simd_f32x8_sub_impl,
    |x: f32, y: f32| x - y,
    simd_f32x4_sub,
    _mm256_sub_ps
);
gamepkg_simd_f32x8_binary!(
    simd_f32x8_div,
    simd_f32x8_div_impl,
    |x: f32, y: f32| x / y,
    simd_f32x4_div,
    _mm256_div_ps
);
gamepkg_simd_u32x4_binary!(
    simd_u32x4_sub,
    simd_u32x4_sub_impl,
    |x: u32, y: u32| x.wrapping_sub(y),
    _mm_sub_epi32,
    vsubq_u32,
    i32x4_sub
);
gamepkg_simd_u32x4_binary!(
    simd_u32x4_and,
    simd_u32x4_and_impl,
    |x: u32, y: u32| x & y,
    _mm_and_si128,
    vandq_u32,
    v128_and
);
gamepkg_simd_u32x4_binary!(
    simd_u32x4_or,
    simd_u32x4_or_impl,
    |x: u32, y: u32| x | y,
    _mm_or_si128,
    vorrq_u32,
    v128_or
);
gamepkg_simd_u32x4_binary!(
    simd_u32x4_xor,
    simd_u32x4_xor_impl,
    |x: u32, y: u32| x ^ y,
    _mm_xor_si128,
    veorq_u32,
    v128_xor
);
gamepkg_simd_u32x8_binary!(
    simd_u32x8_sub,
    simd_u32x8_sub_impl,
    |x: u32, y: u32| x.wrapping_sub(y),
    simd_u32x4_sub,
    _mm256_sub_epi32
);
gamepkg_simd_u32x8_binary!(
    simd_u32x8_and,
    simd_u32x8_and_impl,
    |x: u32, y: u32| x & y,
    simd_u32x4_and,
    _mm256_and_si256
);
gamepkg_simd_u32x8_binary!(
    simd_u32x8_or,
    simd_u32x8_or_impl,
    |x: u32, y: u32| x | y,
    simd_u32x4_or,
    _mm256_or_si256
);
gamepkg_simd_u32x8_binary!(
    simd_u32x8_xor,
    simd_u32x8_xor_impl,
    |x: u32, y: u32| x ^ y,
    simd_u32x4_xor,
    _mm256_xor_si256
);

/// Lane order is fixed; the count is masked to five bits on every backend.
#[inline]
pub fn simd_u32x4_shl(v: [u32; 4], bits: u32) -> [u32; 4] {
    let bits = bits & 31;
    std::array::from_fn(|i| v[i] << bits)
}
#[inline]
pub fn simd_u32x4_shr(v: [u32; 4], bits: u32) -> [u32; 4] {
    let bits = bits & 31;
    std::array::from_fn(|i| v[i] >> bits)
}
#[inline]
pub fn simd_u32x8_shl(v: [u32; 8], bits: u32) -> [u32; 8] {
    let bits = bits & 31;
    std::array::from_fn(|i| v[i] << bits)
}
#[inline]
pub fn simd_u32x8_shr(v: [u32; 8], bits: u32) -> [u32; 8] {
    let bits = bits & 31;
    std::array::from_fn(|i| v[i] >> bits)
}
#[inline]
pub fn simd_f32x4_abs(v: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| v[i].abs())
}
#[inline]
pub fn simd_f32x8_abs(v: [f32; 8]) -> [f32; 8] {
    std::array::from_fn(|i| v[i].abs())
}
#[inline]
pub fn simd_f32x4_neg(v: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| -v[i])
}
#[inline]
pub fn simd_f32x8_neg(v: [f32; 8]) -> [f32; 8] {
    std::array::from_fn(|i| -v[i])
}
/// Multiply then add with no contraction into a single FMA instruction.
#[inline]
pub fn simd_f32x4_mul_add(a: [f32; 4], b: [f32; 4], c: [f32; 4]) -> [f32; 4] {
    simd_f32x4_add(simd_f32x4_mul(a, b), c)
}
#[inline]
pub fn simd_f32x8_mul_add(a: [f32; 8], b: [f32; 8], c: [f32; 8]) -> [f32; 8] {
    simd_f32x8_add(simd_f32x8_mul(a, b), c)
}
#[inline]
pub fn simd_u32x4_wrapping_sum(v: [u32; 4]) -> u32 {
    v.into_iter().fold(0u32, u32::wrapping_add)
}
#[inline]
pub fn simd_f32x4_product(v: [f32; 4]) -> f32 {
    ((v[0] * v[1]) * v[2]) * v[3]
}
#[inline]
pub fn simd_f32x8_product(v: [f32; 8]) -> f32 {
    v.into_iter().fold(1f32, |total, lane| total * lane)
}
#[inline]
pub fn simd_f32x4_dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    simd_f32x4_sum(simd_f32x4_mul(a, b))
}
#[inline]
pub fn simd_f32x8_dot(a: [f32; 8], b: [f32; 8]) -> f32 {
    simd_f32x8_sum(simd_f32x8_mul(a, b))
}
#[inline]
fn fixed_f32_min<const N: usize>(v: [f32; N]) -> f32 {
    let mut total = v[0];
    for lane in &v[1..] {
        total = if total.is_nan() || lane.is_nan() {
            f32::NAN
        } else {
            total.min(*lane)
        };
    }
    total
}
#[inline]
fn fixed_f32_max<const N: usize>(v: [f32; N]) -> f32 {
    let mut total = v[0];
    for lane in &v[1..] {
        total = if total.is_nan() || lane.is_nan() {
            f32::NAN
        } else {
            total.max(*lane)
        };
    }
    total
}
/// Any NaN input yields NaN on every reviewed backend.
#[inline]
pub fn simd_f32x4_min(v: [f32; 4]) -> f32 {
    fixed_f32_min(v)
}
#[inline]
pub fn simd_f32x4_max(v: [f32; 4]) -> f32 {
    fixed_f32_max(v)
}
#[inline]
pub fn simd_f32x8_min(v: [f32; 8]) -> f32 {
    fixed_f32_min(v)
}
#[inline]
pub fn simd_f32x8_max(v: [f32; 8]) -> f32 {
    fixed_f32_max(v)
}
/// Open a separately closeable, read-only byte range on a selected ROM grant.
pub fn file_rom_view(grant: u64, start: u64, length: u64) -> std::result::Result<u64, i32> {
    let request = [
        grant.to_le_bytes(),
        start.to_le_bytes(),
        length.to_le_bytes(),
    ]
    .concat();
    let mut reply = [0; 8];
    if call(19, &request, &mut reply)? != reply.len() {
        return Err(-3);
    }
    let id = u64::from_le_bytes(reply);
    if id == 0 {
        return Err(-3);
    }
    Ok(id)
}
pub fn file_read(handle: u64, offset: u64, reply: &mut [u8]) -> std::result::Result<usize, i32> {
    if reply.len() > MAX {
        return Err(-1);
    }
    call(
        2,
        &[
            handle.to_le_bytes().as_slice(),
            &offset.to_le_bytes(),
            &(reply.len() as u32).to_le_bytes(),
        ]
        .concat(),
        reply,
    )
}
pub fn file_size(handle: u64) -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    if call(5, &handle.to_le_bytes(), &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn file_open(grant: u64, writable: bool, name: &str) -> std::result::Result<u64, i32> {
    file_open_with_mode(grant, u32::from(writable), name)
}
/// Open an existing private save for reading and writing without resizing it.
pub fn file_open_existing(grant: u64, name: &str) -> std::result::Result<u64, i32> {
    file_open_with_mode(grant, 2, name)
}
/// Create a new private save atomically. An existing entry is never opened.
pub fn file_create_new(grant: u64, name: &str) -> std::result::Result<u64, i32> {
    file_open_with_mode(grant, 3, name)
}
fn file_open_with_mode(grant: u64, mode: u32, name: &str) -> std::result::Result<u64, i32> {
    if name.len() > 4096 {
        return Err(-1);
    }
    let request = [
        grant.to_le_bytes().as_slice(),
        &mode.to_le_bytes(),
        name.as_bytes(),
    ]
    .concat();
    let mut reply = [0; 8];
    if call(1, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn file_write(handle: u64, offset: u64, bytes: &[u8]) -> std::result::Result<(), i32> {
    if bytes.len() > MAX - 16 {
        return Err(-1);
    }
    call(
        3,
        &[
            handle.to_le_bytes().as_slice(),
            &offset.to_le_bytes(),
            bytes,
        ]
        .concat(),
        &mut [],
    )?;
    Ok(())
}
pub fn file_close(handle: u64) -> std::result::Result<(), i32> {
    call(4, &handle.to_le_bytes(), &mut [])?;
    Ok(())
}
pub struct FileMetadata {
    pub length: u64,
    pub modified_seconds: i64,
    pub modified_nanoseconds: u32,
}
/// Metadata of this opened file, including after rename/unlink. No host path.
pub fn file_metadata(handle: u64) -> std::result::Result<FileMetadata, i32> {
    let mut reply = [0; 24];
    if call(15, &handle.to_le_bytes(), &mut reply)? != reply.len() {
        return Err(-3);
    }
    let nanoseconds = u32::from_le_bytes(fixed4(&reply, 16));
    if nanoseconds >= 1_000_000_000 || reply[20..] != [0; 4] {
        return Err(-3);
    }
    Ok(FileMetadata {
        length: u64::from_le_bytes(fixed8(&reply, 0)),
        modified_seconds: i64::from_le_bytes(fixed8(&reply, 8)),
        modified_nanoseconds: nanoseconds,
    })
}
pub struct SaveFileInfo {
    pub length: u64,
    /// Creation, access, write and change times in 100 ns units since 1601 UTC.
    pub times: [u64; 4],
    pub attributes: u32,
}
/// Observes a retained regular file in a private save grant.
pub fn save_file_info(handle: u64) -> std::result::Result<SaveFileInfo, i32> {
    let mut reply = [0; 48];
    if call(25, &handle.to_le_bytes(), &mut reply)? != 48 {
        return Err(-3);
    }
    let times = [
        u64::from_le_bytes(fixed8(&reply, 8)),
        u64::from_le_bytes(fixed8(&reply, 16)),
        u64::from_le_bytes(fixed8(&reply, 24)),
        u64::from_le_bytes(fixed8(&reply, 32)),
    ];
    let attributes = u32::from_le_bytes(fixed4(&reply, 40));
    if times.iter().any(|&time| time > i64::MAX as u64)
        || (attributes != 0x80 && (attributes == 0 || attributes & !0x27 != 0))
        || reply[44..] != [0; 4]
    {
        return Err(-3);
    }
    Ok(SaveFileInfo {
        length: u64::from_le_bytes(fixed8(&reply, 0)),
        times,
        attributes,
    })
}
/// Sets the portable hidden, system and archive bits on a writable save file.
pub fn save_file_set_attributes(handle: u64, attributes: u32) -> std::result::Result<(), i32> {
    if attributes & !0x26 != 0 {
        return Err(-1);
    }
    let request = [handle.to_le_bytes().as_slice(), &attributes.to_le_bytes()].concat();
    if call(26, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Independent close lifetime with the same rights and grant revocation.
pub fn file_duplicate(handle: u64) -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    if call(16, &handle.to_le_bytes(), &mut reply)? != reply.len() {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn file_sync(handle: u64) -> std::result::Result<(), i32> {
    call(12, &handle.to_le_bytes(), &mut []).map(|_| ())
}
pub fn file_resize(handle: u64, length: u64) -> std::result::Result<(), i32> {
    let request = [handle.to_le_bytes(), length.to_le_bytes()].concat();
    call(9, &request, &mut []).map(|_| ())
}
pub fn file_remove(grant: u64, name: &str) -> std::result::Result<(), i32> {
    if name.len() > 4096 {
        return Err(-1);
    }
    let request = [grant.to_le_bytes().as_slice(), name.as_bytes()].concat();
    call(8, &request, &mut []).map(|_| ())
}
/// False only for confirmed absence inside this directory capability.
pub fn file_exists(grant: u64, name: &str) -> std::result::Result<bool, i32> {
    if name.len() > 4096 {
        return Err(-1);
    }
    let request = [grant.to_le_bytes().as_slice(), name.as_bytes()].concat();
    let mut reply = [0; 4];
    if call(17, &request, &mut reply)? != 4 {
        return Err(-3);
    }
    match u32::from_le_bytes(reply) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(-3),
    }
}
pub fn directory_create(grant: u64, name: &str) -> std::result::Result<(), i32> {
    if name.len() > 4096 {
        return Err(-1);
    }
    let request = [grant.to_le_bytes().as_slice(), name.as_bytes()].concat();
    call(7, &request, &mut []).map(|_| ())
}
/// Remove only an empty directory in a writable save capability.
pub fn directory_remove(grant: u64, name: &str) -> std::result::Result<(), i32> {
    if name.len() > 4096 {
        return Err(-1);
    }
    let request = [grant.to_le_bytes().as_slice(), name.as_bytes()].concat();
    call(18, &request, &mut []).map(|_| ())
}
pub struct DirectoryEntry {
    pub name: String,
    pub directory: bool,
}
/// Private save quota and available logical bytes, unrelated to disk capacity.
pub fn save_volume(grant: u64) -> std::result::Result<[u64; 2], i32> {
    let mut reply = [0; 16];
    if call(23, &grant.to_le_bytes(), &mut reply)? != 16 {
        return Err(-3);
    }
    let limit = u64::from_le_bytes(fixed8(&reply, 0));
    let available = u64::from_le_bytes(fixed8(&reply, 8));
    if available > limit {
        return Err(-3);
    }
    Ok([limit, available])
}
/// Observe a directory in a private save grant. In create mode, create just
/// the final component if absent. The reply is 0 absent, 1 opened or 2 created.
pub fn save_directory(grant: u64, name: &str, create: bool) -> std::result::Result<u32, i32> {
    if name.len() > 4096 || (create && name.is_empty()) {
        return Err(-1);
    }
    let request = [
        grant.to_le_bytes().as_slice(),
        &u32::from(create).to_le_bytes(),
        name.as_bytes(),
    ]
    .concat();
    let mut reply = [0; 4];
    if call(24, &request, &mut reply)? != 4 {
        return Err(-3);
    }
    match (create, u32::from_le_bytes(reply)) {
        (false, state @ 0..=1) | (true, state @ 1..=2) => Ok(state),
        _ => Err(-3),
    }
}
pub fn directory_list(grant: u64, name: &str) -> std::result::Result<Vec<DirectoryEntry>, i32> {
    if name.len() > 4096 {
        return Err(-1);
    }
    let request = [grant.to_le_bytes().as_slice(), name.as_bytes()].concat();
    let mut bytes = vec![0; 4096 * (8 + 255)];
    let length = call(6, &request, &mut bytes)?;
    decode_directory_entries(&bytes[..length])
}
fn decode_directory_entries(mut remaining: &[u8]) -> std::result::Result<Vec<DirectoryEntry>, i32> {
    let mut entries = Vec::new();
    while !remaining.is_empty() {
        if remaining.len() < 8 || entries.len() >= 4096 {
            return Err(-3);
        }
        let kind = u32::from_le_bytes(fixed4(remaining, 0));
        let length = u32::from_le_bytes(fixed4(remaining, 4)) as usize;
        if !matches!(kind, 1 | 2) || !(1..=255).contains(&length) {
            return Err(-3);
        }
        let name = remaining.get(8..8 + length).ok_or(-3)?;
        let name = text_component(name).map_err(|_| -3)?;
        entries.push(DirectoryEntry {
            name: name.to_owned(),
            directory: kind == 2,
        });
        remaining = &remaining[8 + length..];
    }
    Ok(entries)
}
/// Flush the temporary source, then atomically replace a save in the same
/// capability. -6 means published but directory durability could not be proven.
pub fn file_replace(
    grant: u64,
    source: &str,
    destination: &str,
    durable: bool,
) -> std::result::Result<(), i32> {
    if source.len() > 4096 || destination.len() > 4096 {
        return Err(-1);
    }
    let mut request = Vec::new();
    request.extend(grant.to_le_bytes());
    request.extend(u32::from(durable).to_le_bytes());
    request.extend((source.len() as u32).to_le_bytes());
    request.extend(source.as_bytes());
    request.extend(destination.as_bytes());
    call(14, &request, &mut []).map(|_| ())
}
/// Emit at most 32 numeric values to this session's bounded host diagnostic
/// ring. Returns its sequence number; never opens a console, path or socket.
pub fn diagnostic(level: u32, code: u32, values: &[u64]) -> std::result::Result<u64, i32> {
    if level > 3 || values.len() > 32 {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(12 + values.len() * 8);
    request.extend(level.to_le_bytes());
    request.extend(code.to_le_bytes());
    request.extend((values.len() as u32).to_le_bytes());
    for value in values {
        request.extend(value.to_le_bytes());
    }
    let mut reply = [0u8; 8];
    if call(63, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}

/// Options selected at launch. A missing value leaves the game's preference
/// in effect. Window/aspect/AA/LOD value mappings are defined by operation 67.
pub struct LaunchSettings {
    pub fullscreen: Option<bool>,
    pub widescreen: Option<bool>,
    pub render_scale: Option<u8>,
    pub antialiasing: Option<u8>,
    pub texture_lod: Option<u8>,
    pub sharpening_percent: Option<u8>,
    pub widescreen_hud: Option<bool>,
    pub menu_hud_scale: Option<u8>,
}

pub fn launch_settings() -> std::result::Result<LaunchSettings, i32> {
    let mut bytes = [0; 8];
    if call(67, &[], &mut bytes)? != bytes.len() {
        return Err(-3);
    }
    let mut options = [None; 8];
    for (index, (min, max)) in [
        (0, 1),
        (0, 1),
        (1, 4),
        (0, 2),
        (0, 4),
        (0, 100),
        (0, 1),
        (1, 4),
    ]
    .into_iter()
    .enumerate()
    {
        if bytes[index] != u8::MAX {
            if !(min..=max).contains(&bytes[index]) {
                return Err(-3);
            }
            options[index] = Some(bytes[index]);
        }
    }
    Ok(LaunchSettings {
        fullscreen: options[0].map(|value| value == 1),
        widescreen: options[1].map(|value| value == 1),
        render_scale: options[2],
        antialiasing: options[3],
        texture_lod: options[4],
        sharpening_percent: options[5],
        widescreen_hud: options[6].map(|value| value == 1),
        menu_hud_scale: options[7],
    })
}
/// Retain at most 128 KiB of exact diagnostic bytes, including non-UTF-8 data.
/// Host summaries escape control bytes; no format string or console is exposed.
pub fn diagnostic_bytes(level: u32, code: u32, bytes: &[u8]) -> std::result::Result<u64, i32> {
    if level > 3 || bytes.len() > 128 * 1024 {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(12 + bytes.len());
    request.extend(level.to_le_bytes());
    request.extend(code.to_le_bytes());
    request.extend((bytes.len() as u32).to_le_bytes());
    request.extend(bytes);
    let mut reply = [0u8; 8];
    if call(64, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
/// Session-relative nanoseconds and generation used for lost-wake-free waits.
pub fn monotonic() -> std::result::Result<(u64, u64), i32> {
    let mut reply = [0; 16];
    if call(60, &[], &mut reply)? != 16 {
        return Err(-3);
    }
    Ok((
        u64::from_le_bytes(fixed8(&reply, 0)),
        u64::from_le_bytes(fixed8(&reply, 8)),
    ))
}
/// Host-owned raw counter units/frequency, boot milliseconds and monotonic-
/// advanced UTC in 100ns intervals since 1601-01-01. No native clock handle.
#[derive(Debug, PartialEq, Eq)]
pub struct ClockSample {
    pub counter: u64,
    pub frequency: u64,
    pub uptime_ms: u64,
    pub utc_100ns: u64,
}
pub fn clock_sample() -> std::result::Result<ClockSample, i32> {
    let mut reply = [0u8; 32];
    let length = call(65, &[], &mut reply)?;
    clock_sample_decode(&reply[..length])
}
fn clock_sample_decode(reply: &[u8]) -> std::result::Result<ClockSample, i32> {
    if reply.len() != 32 {
        return Err(-3);
    }
    let counter = u64::from_le_bytes(fixed8(reply, 0));
    let frequency = u64::from_le_bytes(fixed8(reply, 8));
    if counter > i64::MAX as u64 || frequency == 0 || frequency > i64::MAX as u64 {
        return Err(-3);
    }
    Ok(ClockSample {
        counter,
        frequency,
        uptime_ms: u64::from_le_bytes(fixed8(reply, 16)),
        utc_100ns: u64::from_le_bytes(fixed8(reply, 24)),
    })
}
#[derive(Debug, PartialEq, Eq)]
pub struct PerformanceSample {
    pub counter: u64,
    pub frequency: u64,
    pub uptime_ms: u64,
}
/// Read raw performance units without reading or anchoring calendar time.
pub fn performance_sample() -> std::result::Result<PerformanceSample, i32> {
    let mut reply = [0u8; 24];
    let length = call(66, &[], &mut reply)?;
    performance_sample_decode(&reply[..length])
}
/// Read the trusted child-local clock without acquiring the broker connection.
/// Same units as performance_sample; does not read or anchor calendar time.
pub fn local_performance_sample() -> std::result::Result<PerformanceSample, i32> {
    let mut reply = [0u8; 24];
    let length = local_call(38, &[], &mut reply)?;
    performance_sample_decode(&reply[..length])
}
#[derive(Debug, PartialEq, Eq)]
pub struct LocalClockState {
    pub sample: PerformanceSample,
    pub generation: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub struct LocalClockWait {
    pub state: LocalClockState,
    pub reason: u32,
}
/// Raw performance-clock state for the child-local timing lane, not session ns.
pub fn local_clock_state() -> std::result::Result<LocalClockState, i32> {
    let mut reply = [0u8; 32];
    let length = local_call(39, &[], &mut reply)?;
    local_clock_state_decode(&reply[..length])
}
fn local_clock_state_decode(reply: &[u8]) -> std::result::Result<LocalClockState, i32> {
    if reply.len() != 32 {
        return Err(-3);
    }
    Ok(LocalClockState {
        sample: performance_sample_decode(&reply[..24])?,
        generation: u64::from_le_bytes(fixed8(reply, 24)),
    })
}
/// At most one second ahead, using the state's raw counter/frequency. Reason
/// 0=deadline, 1=changed generation (including a wake that precedes the wait).
pub fn local_clock_wait(
    deadline: u64,
    frequency: u64,
    generation: u64,
) -> std::result::Result<LocalClockWait, i32> {
    if deadline > i64::MAX as u64 || frequency == 0 || frequency > i64::MAX as u64 {
        return Err(-1);
    }
    let request = [
        deadline.to_le_bytes(),
        frequency.to_le_bytes(),
        generation.to_le_bytes(),
    ]
    .concat();
    let mut reply = [0u8; 36];
    let length = local_call(40, &request, &mut reply)?;
    local_clock_wait_decode(&reply[..length], deadline, frequency, generation)
}
fn local_clock_wait_decode(
    reply: &[u8],
    deadline: u64,
    frequency: u64,
    generation: u64,
) -> std::result::Result<LocalClockWait, i32> {
    if reply.len() != 36 {
        return Err(-3);
    }
    let state = local_clock_state_decode(&reply[..32])?;
    let reason = u32::from_le_bytes(fixed4(reply, 32));
    if state.sample.frequency != frequency
        || state.generation < generation
        || reason > 1
        || (reason == 0 && (state.generation != generation || state.sample.counter < deadline))
        || (reason == 1 && state.generation == generation)
    {
        return Err(-3);
    }
    Ok(LocalClockWait { state, reason })
}
pub fn local_clock_wake() -> std::result::Result<u64, i32> {
    let mut reply = [0u8; 8];
    if local_call(41, &[], &mut reply)? != 8 {
        return Err(-3);
    }
    let generation = u64::from_le_bytes(reply);
    if generation == 0 {
        return Err(-3);
    }
    Ok(generation)
}
fn performance_sample_decode(reply: &[u8]) -> std::result::Result<PerformanceSample, i32> {
    if reply.len() != 24 {
        return Err(-3);
    }
    let counter = u64::from_le_bytes(fixed8(reply, 0));
    let frequency = u64::from_le_bytes(fixed8(reply, 8));
    if counter > i64::MAX as u64 || frequency == 0 || frequency > i64::MAX as u64 {
        return Err(-3);
    }
    Ok(PerformanceSample {
        counter,
        frequency,
        uptime_ms: u64::from_le_bytes(fixed8(reply, 16)),
    })
}
/// Absolute session deadline, <=1 second ahead. reason 0=deadline, 1=wakeup.
pub fn wait_until(deadline: u64, generation: u64) -> std::result::Result<(u64, u64, u32), i32> {
    let request = [deadline.to_le_bytes(), generation.to_le_bytes()].concat();
    let mut reply = [0; 20];
    if call(61, &request, &mut reply)? != 20 {
        return Err(-3);
    }
    Ok((
        u64::from_le_bytes(fixed8(&reply, 0)),
        u64::from_le_bytes(fixed8(&reply, 8)),
        u32::from_le_bytes(fixed4(&reply, 16)),
    ))
}
pub fn fullscreen(enabled: bool) -> std::result::Result<(), i32> {
    window(0, u32::from(enabled))
}
pub fn cursor_visible(enabled: bool) -> std::result::Result<(), i32> {
    window(1, u32::from(enabled))
}
pub fn cursor_locked(enabled: bool) -> std::result::Result<(), i32> {
    window(2, u32::from(enabled))
}
/// Physical pixels and current flags for the game process's window.
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub focused: bool,
    pub closed: bool,
}
pub fn window_state() -> std::result::Result<WindowState, i32> {
    let mut reply = [0; 12];
    if call(11, &[], &mut reply)? != reply.len() {
        return Err(-3);
    }
    let flags = u32_at(&reply, 8);
    if flags & !7 != 0 {
        return Err(-3);
    }
    Ok(WindowState {
        width: u32_at(&reply, 0),
        height: u32_at(&reply, 4),
        fullscreen: flags & 1 != 0,
        focused: flags & 2 != 0,
        closed: flags & 4 != 0,
    })
}
fn tick_window_control(operation: u32, value: u32) -> std::result::Result<bool, i32> {
    let mut reply = [0; 4];
    if call(
        71,
        &[operation.to_le_bytes(), value.to_le_bytes()].concat(),
        &mut reply,
    )? != reply.len()
    {
        return Err(-3);
    }
    match u32::from_le_bytes(reply) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(-3),
    }
}
/// Vendor-neutral presentation preference. `Adaptive` asks for a
/// variable-refresh-compatible mode; the host chooses the implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentationMode {
    Fixed,
    Adaptive,
    Uncapped,
}
impl PresentationMode {
    pub const ALL: [Self; 3] = [Self::Fixed, Self::Adaptive, Self::Uncapped];
    fn wire(self) -> u32 {
        match self {
            Self::Fixed => 0,
            Self::Adaptive => 1,
            Self::Uncapped => 2,
        }
    }
}
/// Committed desktop VSync preference. Unavailable hosts and malformed replies
/// return `None`; a staged change is never predicted before its tick commits.
pub fn window_vsync_preference() -> Option<bool> {
    if !tick_window_control(9, 0).unwrap_or(false) {
        return None;
    }
    tick_window_control(9, 1).ok()
}
/// Request the next-launch presentation preference. A fresh action is required;
/// a successful tick commits the request, and a failed tick discards it.
pub fn window_set_vsync(enabled: bool) -> bool {
    tick_window_control(10, u32::from(enabled)).unwrap_or(false)
}
/// Committed vendor-neutral presentation preference. Unavailable hosts and
/// malformed replies return `None`; a staged change is never predicted.
pub fn window_presentation_mode() -> Option<PresentationMode> {
    if !tick_window_control(11, 0).unwrap_or(false) {
        return None;
    }
    PresentationMode::ALL
        .into_iter()
        .find(|mode| tick_window_control(11, mode.wire() + 1).unwrap_or(false))
}
/// Request the next-launch vendor-neutral presentation preference. A fresh
/// action is required; a successful tick commits the request.
pub fn window_set_presentation_mode(mode: PresentationMode) -> bool {
    tick_window_control(12, mode.wire()).unwrap_or(false)
}
fn window(command: u32, value: u32) -> std::result::Result<(), i32> {
    call(
        10,
        &[command.to_le_bytes(), value.to_le_bytes()].concat(),
        &mut [],
    )?;
    Ok(())
}
pub fn audio(samples: &[i16], channels: u32) -> std::result::Result<(), i32> {
    if !matches!(channels, 1 | 2)
        || samples.is_empty()
        || !samples.len().is_multiple_of(channels as usize)
        || samples.len() > 1600 * channels as usize
    {
        return Err(-1);
    }
    let mut request = channels.to_le_bytes().to_vec();
    for s in samples {
        request.extend(s.to_le_bytes());
    }
    call(30, &request, &mut [])?;
    Ok(())
}
pub fn network(
    operation: u32,
    request: &[u8],
    reply: &mut [u8],
) -> std::result::Result<usize, i32> {
    let reply_limit = if operation == 11 { 65536 + 32 } else { 65536 };
    if (operation == 14 || operation > 17) || request.len() > 65540 || reply.len() > reply_limit {
        return Err(-1);
    }
    call(
        50,
        &[operation.to_le_bytes().as_slice(), request].concat(),
        reply,
    )
}
pub fn key_held(device: u64, usage: u32) -> std::result::Result<bool, i32> {
    let mut reply = [0; 4];
    if call(
        42,
        &[device.to_le_bytes().as_slice(), &usage.to_le_bytes()].concat(),
        &mut reply,
    )? != 4
    {
        return Err(-3);
    }
    Ok(u32::from_le_bytes(reply) != 0)
}
pub fn rumble(player: u32, low: u16, high: u16, milliseconds: u32) -> std::result::Result<(), i32> {
    call(
        45,
        &[
            player.to_le_bytes(),
            u32::from(low).to_le_bytes(),
            u32::from(high).to_le_bytes(),
            milliseconds.to_le_bytes(),
        ]
        .concat(),
        &mut [],
    )?;
    Ok(())
}

/// One motor pulse for one numbered VI field. The host rejects a repeated or
/// out-of-order frame, so a game cannot retrigger a motor by replaying a frame.
pub fn rumble_frame(player: u32, low: u16, high: u16, frame: u64) -> std::result::Result<(), i32> {
    if player >= 4 || frame == 0 {
        return Err(-1);
    }
    call(
        57,
        &[
            player.to_le_bytes().as_slice(),
            u32::from(low).to_le_bytes().as_slice(),
            u32::from(high).to_le_bytes().as_slice(),
            frame.to_le_bytes().as_slice(),
        ]
        .concat(),
        &mut [],
    )?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViCadence {
    pub standard: u32,
    pub period_ns: u64,
    pub fields_per_frame: u32,
}

/// Select a reviewed VI standard and return its exact host-pinned field period.
pub fn select_vi_cadence(standard: u32) -> std::result::Result<ViCadence, i32> {
    let mut reply = [0; 16];
    if call(58, &standard.to_le_bytes(), &mut reply)? != reply.len() {
        return Err(-3);
    }
    let cadence = ViCadence {
        period_ns: u64::from_le_bytes(reply[0..8].try_into().unwrap()),
        standard: u32::from_le_bytes(reply[8..12].try_into().unwrap()),
        fields_per_frame: u32::from_le_bytes(reply[12..16].try_into().unwrap()),
    };
    if cadence.standard != standard || cadence.period_ns == 0 || cadence.fields_per_frame == 0 {
        return Err(-3);
    }
    Ok(cadence)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DacTiming {
    pub sample_rate: u32,
    pub block_samples: u32,
    pub field_samples: u32,
    pub callback_blocks: u32,
}

/// Derive the reviewed 32 kHz-class DAC callback cadence from a VI period.
/// The integer domain avoids floating-point drift between guest and host.
pub fn dac_timing(cadence: ViCadence) -> DacTiming {
    const RATE: u128 = 32_028;
    const BLOCK: u128 = 560;
    let samples = (RATE * u128::from(cadence.period_ns) + 500_000_000) / 1_000_000_000;
    let samples = u32::try_from(samples).unwrap_or(u32::MAX);
    DacTiming {
        sample_rate: RATE as u32,
        block_samples: BLOCK as u32,
        field_samples: samples,
        callback_blocks: samples.div_ceil(BLOCK as u32),
    }
}

/// Straight-alpha RGBA8 glyph pixels from the host's dependency-free bitmap font.
/// The game never reads a font file or calls a platform font API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontGlyph {
    pub width: u32,
    pub height: u32,
    pub advance: u32,
    pub rgba: Vec<u8>,
}

pub fn font_glyph(font: u32, codepoint: u32, size: u32) -> std::result::Result<FontGlyph, i32> {
    if font != 0 || size == 0 || size > 32 {
        return Err(-1);
    }
    let width = 5 * size;
    let height = 7 * size;
    let mut reply = vec![0u8; 12 + (width * height * 4) as usize];
    let request = [
        font.to_le_bytes(),
        codepoint.to_le_bytes(),
        size.to_le_bytes(),
    ]
    .concat();
    let used = call(75, &request, &mut reply)?;
    if used < 12 {
        return Err(-3);
    }
    let parsed_width = u32::from_le_bytes(reply[0..4].try_into().unwrap());
    let parsed_height = u32::from_le_bytes(reply[4..8].try_into().unwrap());
    let advance = u32::from_le_bytes(reply[8..12].try_into().unwrap());
    if parsed_width != width || parsed_height != height || used != reply.len() {
        return Err(-3);
    }
    Ok(FontGlyph {
        width,
        height,
        advance,
        rgba: reply[12..].to_vec(),
    })
}

/// Stable identity for a reviewed J3D/GX state. The game supplies only data
/// words; the host validates them against the signed template catalog.
pub fn j3d_state_identity(template: u32, state: &[u32; 48]) -> std::result::Result<[u8; 32], i32> {
    let mut request = Vec::with_capacity(196);
    request.extend_from_slice(&template.to_le_bytes());
    for word in state {
        request.extend_from_slice(&word.to_le_bytes());
    }
    let mut reply = [0u8; 32];
    if call(156, &request, &mut reply)? != 32 {
        return Err(-3);
    }
    Ok(reply)
}

/// Recall the exact canonical state bytes for a previously accepted identity.
pub fn j3d_state(identity: &[u8; 32]) -> std::result::Result<[u32; 48], i32> {
    let mut reply = [0u8; 192];
    if call(157, identity, &mut reply)? != reply.len() {
        return Err(-3);
    }
    let mut out = [0u32; 48];
    for (index, word) in out.iter_mut().enumerate() {
        *word = u32::from_le_bytes(reply[index * 4..index * 4 + 4].try_into().unwrap());
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThpFramePlan {
    pub field: u64,
    pub vi_deadline_ns: u64,
    pub dac_callbacks: u32,
}

/// Exact VI retrace deadline and DAC callback count for one logical field.
pub fn thp_frame_plan(
    standard: u32,
    start_ns: u64,
    field: u64,
) -> std::result::Result<ThpFramePlan, i32> {
    let mut request = Vec::with_capacity(20);
    request.extend_from_slice(&standard.to_le_bytes());
    request.extend_from_slice(&start_ns.to_le_bytes());
    request.extend_from_slice(&field.to_le_bytes());
    let mut reply = [0u8; 24];
    if call(158, &request, &mut reply)? != reply.len() {
        return Err(-3);
    }
    let parsed = ThpFramePlan {
        field: u64::from_le_bytes(reply[0..8].try_into().unwrap()),
        vi_deadline_ns: u64::from_le_bytes(reply[8..16].try_into().unwrap()),
        dac_callbacks: u32::from_le_bytes(reply[16..20].try_into().unwrap()),
    };
    if parsed.field != field
        || u32::from_le_bytes(reply[20..24].try_into().unwrap()) != 0
        || parsed.dac_callbacks == 0
    {
        return Err(-3);
    }
    Ok(parsed)
}

/// Convert decoded YCbCr 4:2:0 planes through the host's fixed-point GX/TEV
/// presentation path. No media framework or video file access is exposed.
pub fn thp_display_rgba(
    width: u32,
    height: u32,
    y: &[u8],
    u: &[u8],
    v: &[u8],
) -> std::result::Result<Vec<u8>, i32> {
    if width == 0
        || height == 0
        || width > 2048
        || height > 2048
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
    {
        return Err(-1);
    }
    let luma = (width as usize).checked_mul(height as usize).ok_or(-1)?;
    if y.len() != luma || u.len() != luma / 4 || v.len() != luma / 4 {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(8 + y.len() + u.len() + v.len());
    request.extend_from_slice(&width.to_le_bytes());
    request.extend_from_slice(&height.to_le_bytes());
    request.extend_from_slice(y);
    request.extend_from_slice(u);
    request.extend_from_slice(v);
    let mut reply = vec![0u8; luma * 4];
    if call(159, &request, &mut reply)? != reply.len() {
        return Err(-3);
    }
    Ok(reply)
}

/// Reviewed VI standard and current logical field state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentationState {
    pub standard: u32,
    pub video_type: u32,
    pub field: u64,
    pub parity: u32,
    pub now_ns: u64,
    pub pending: u32,
}

/// One host-owned presentation callback. Kind 1 is retrace; kind 2 is a DAC
/// mix block with `samples` source samples at the reviewed priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresentationEvent {
    pub kind: u32,
    pub priority: u32,
    pub samples: u32,
    pub field: u64,
}

/// Configure the VI standard and callback channels. Flags bit 0 enables
/// retrace events and bit 1 enables DAC mix events.
pub fn present_configure(
    standard: u32,
    flags: u32,
    block_samples: u32,
    priority: u32,
) -> std::result::Result<(), i32> {
    if flags > 3 || priority > 7 || block_samples == 0 || block_samples > 4096 {
        return Err(-1);
    }
    let request = [
        standard.to_le_bytes(),
        flags.to_le_bytes(),
        block_samples.to_le_bytes(),
        priority.to_le_bytes(),
    ]
    .concat();
    if call(160, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Query field parity and presentation queue state. No wall-clock value is
/// exposed; `now_ns` is the session's reviewed logical presentation cursor.
pub fn present_query() -> std::result::Result<PresentationState, i32> {
    let mut reply = [0u8; 32];
    if call(161, &[], &mut reply)? != reply.len() {
        return Err(-3);
    }
    let standard = u32::from_le_bytes(reply[0..4].try_into().unwrap());
    let parity = u32::from_le_bytes(reply[16..20].try_into().unwrap());
    if standard > 2 || parity > 1 {
        return Err(-3);
    }
    Ok(PresentationState {
        standard,
        video_type: u32::from_le_bytes(reply[4..8].try_into().unwrap()),
        field: u64::from_le_bytes(reply[8..16].try_into().unwrap()),
        parity,
        now_ns: u64::from_le_bytes(reply[20..28].try_into().unwrap()),
        pending: u32::from_le_bytes(reply[28..32].try_into().unwrap()),
    })
}

/// Advance logical presentation time and return the new cursor and event count.
pub fn present_advance(target_ns: u64) -> std::result::Result<(u64, u64), i32> {
    let mut reply = [0u8; 16];
    if call(162, &target_ns.to_le_bytes(), &mut reply)? != reply.len() {
        return Err(-3);
    }
    Ok((
        u64::from_le_bytes(reply[0..8].try_into().unwrap()),
        u64::from_le_bytes(reply[8..16].try_into().unwrap()),
    ))
}

/// Drain all pending presentation callbacks in fixed emission order.
pub fn present_events() -> std::result::Result<Vec<PresentationEvent>, i32> {
    let mut reply = [0u8; 24 * 256];
    let used = call(163, &[], &mut reply)?;
    if used % 24 != 0 {
        return Err(-3);
    }
    Ok(reply[..used]
        .as_chunks::<24>()
        .0
        .iter()
        .map(|record| PresentationEvent {
            kind: u32::from_le_bytes(record[0..4].try_into().unwrap()),
            priority: u32::from_le_bytes(record[4..8].try_into().unwrap()),
            samples: u32::from_le_bytes(record[8..12].try_into().unwrap()),
            field: u64::from_le_bytes(record[16..24].try_into().unwrap()),
        })
        .collect())
}

/// Clear queued presentation events without moving the logical clock.
pub fn present_clear() -> std::result::Result<(), i32> {
    if call(164, &[], &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Cancel the active rumble effect at an exact numbered frame boundary.
pub fn rumble_stop(player: u32, frame: u64) -> std::result::Result<(), i32> {
    if player >= 4 || frame == 0 {
        return Err(-1);
    }
    let request = [player.to_le_bytes().as_slice(), &frame.to_le_bytes()].concat();
    if call(165, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputEvent {
    pub device: u64,
    pub timestamp_ns: u64,
    pub kind: u32,
    pub code: u32,
    pub x: f32,
    pub y: f32,
    pub contact: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    pub id: u64,
    pub kind: u32,
}
/// Only grants explicitly supplied to this session. Kinds: assets=1, saves=2,
/// ROM=3, disposable fixed-capacity Linux RAM cache=4, previous save=5,
/// user-selected read-only game data directory=6.
/// Never host paths.
pub fn grants() -> std::result::Result<Vec<Grant>, i32> {
    let mut reply = vec![0; 48 * 16];
    let n = call(13, &[], &mut reply)?;
    if n % 16 != 0 {
        return Err(-3);
    }
    Ok(reply[..n]
        .as_chunks::<16>()
        .0
        .iter()
        .map(|b| Grant {
            id: u64_at(b, 0),
            kind: u32_at(b, 8),
        })
        .collect())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gamepad {
    pub device: u64,
    pub timestamp_ns: u64,
    pub buttons: u32,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
    pub left_trigger: u16,
    pub right_trigger: u16,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub device: u64,
    pub timestamp_ns: u64,
    pub contact: u64,
    pub x: f32,
    pub y: f32,
}
// Fixed-width decoders retain bounds traps without formatting an unwrap error.
fn fixed2(b: &[u8], n: usize) -> [u8; 2] {
    [b[n], b[n + 1]]
}
fn fixed4(b: &[u8], n: usize) -> [u8; 4] {
    [b[n], b[n + 1], b[n + 2], b[n + 3]]
}
fn fixed8(b: &[u8], n: usize) -> [u8; 8] {
    [
        b[n],
        b[n + 1],
        b[n + 2],
        b[n + 3],
        b[n + 4],
        b[n + 5],
        b[n + 6],
        b[n + 7],
    ]
}
fn u32_at(b: &[u8], n: usize) -> u32 {
    u32::from_le_bytes(fixed4(b, n))
}
fn u64_at(b: &[u8], n: usize) -> u64 {
    u64::from_le_bytes(fixed8(b, n))
}
pub fn input_events() -> std::result::Result<Vec<InputEvent>, i32> {
    let mut bytes = vec![0; 2048 * 40];
    let n = call(40, &[], &mut bytes)?;
    if n % 40 != 0 {
        return Err(-3);
    }
    Ok(bytes[..n]
        .as_chunks::<40>()
        .0
        .iter()
        .map(|b| InputEvent {
            device: u64_at(b, 0),
            timestamp_ns: u64_at(b, 8),
            kind: u32_at(b, 16),
            code: u32_at(b, 20),
            x: f32::from_bits(u32_at(b, 24)),
            y: f32::from_bits(u32_at(b, 28)),
            contact: u64_at(b, 32),
        })
        .collect())
}
/// Logical player index 0..3. device==0 means unclaimed/disconnected.
pub fn gamepad(player: u32) -> std::result::Result<Gamepad, i32> {
    let mut b = [0; 32];
    if call(41, &player.to_le_bytes(), &mut b)? != 32 {
        return Err(-3);
    }
    let axis = |n| i16::from_le_bytes(fixed2(&b, n));
    Ok(Gamepad {
        device: u64_at(&b, 0),
        timestamp_ns: u64_at(&b, 8),
        buttons: u32_at(&b, 16),
        left_x: axis(20),
        left_y: axis(22),
        right_x: axis(24),
        right_y: axis(26),
        left_trigger: u16::from_le_bytes(fixed2(&b, 28)),
        right_trigger: u16::from_le_bytes(fixed2(&b, 30)),
    })
}
pub fn touch_contacts() -> std::result::Result<Vec<Contact>, i32> {
    let mut bytes = vec![0; 16 * 16 * 32];
    let n = call(44, &[], &mut bytes)?;
    if n % 32 != 0 {
        return Err(-3);
    }
    Ok(bytes[..n]
        .as_chunks::<32>()
        .0
        .iter()
        .map(|b| Contact {
            device: u64_at(b, 0),
            timestamp_ns: u64_at(b, 8),
            contact: u64_at(b, 16),
            x: f32::from_bits(u32_at(b, 24)),
            y: f32::from_bits(u32_at(b, 28)),
        })
        .collect())
}
#[derive(Clone, Copy, Debug)]
pub struct ImageDraw {
    pub image: u64,
    pub rect: [f32; 4],
    pub linear: bool,
    pub shader: Option<u32>,
}
pub fn image_create(width: u32, height: u32, rgba: &[u8]) -> std::result::Result<u64, i32> {
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || rgba.len() > MAX - 8
        || u64::from(width) * u64::from(height) * 4 != rgba.len() as u64
    {
        return Err(-1);
    }
    let mut reply = [0; 8];
    let request = [width.to_le_bytes().as_slice(), &height.to_le_bytes(), rgba].concat();
    if call(20, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn image_release(handle: u64) -> std::result::Result<(), i32> {
    call(21, &handle.to_le_bytes(), &mut [])?;
    Ok(())
}
pub fn present(clear: u32, draws: &[ImageDraw]) -> std::result::Result<(), i32> {
    if draws.len() > 4096 {
        return Err(-1);
    }
    let mut request = clear.to_le_bytes().to_vec();
    request.extend((draws.len() as u32).to_le_bytes());
    for d in draws {
        request.extend(d.image.to_le_bytes());
        for value in d.rect {
            request.extend(value.to_le_bytes());
        }
        request.extend(u32::from(d.linear).to_le_bytes());
        request.extend(d.shader.unwrap_or(u32::MAX).to_le_bytes());
    }
    call(22, &request, &mut [])?;
    Ok(())
}

pub fn buffer_create(kind: u32, bytes: &[u8]) -> std::result::Result<u64, i32> {
    if kind > 2 || bytes.len() > MAX - 4 {
        return Err(-1);
    }
    let mut reply = [0; 8];
    if call(
        100,
        &[kind.to_le_bytes().as_slice(), bytes].concat(),
        &mut reply,
    )? != 8
    {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn buffer_write(handle: u64, offset: u64, bytes: &[u8]) -> std::result::Result<(), i32> {
    if bytes.len() > MAX - 16 {
        return Err(-1);
    }
    call(
        101,
        &[
            handle.to_le_bytes().as_slice(),
            &offset.to_le_bytes(),
            bytes,
        ]
        .concat(),
        &mut [],
    )?;
    Ok(())
}
pub fn texture_create(
    width: u32,
    height: u32,
    layers: u32,
    mips: u32,
    srgb: bool,
) -> std::result::Result<u64, i32> {
    let request = [width, height, layers, mips, u32::from(srgb)]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let mut reply = [0; 8];
    if call(102, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
#[derive(Clone, Copy, Debug)]
pub struct TextureRegion {
    pub mip: u32,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
pub fn texture_write(
    handle: u64,
    region: TextureRegion,
    bytes: &[u8],
) -> std::result::Result<(), i32> {
    if bytes.len() > MAX - 32 {
        return Err(-1);
    }
    let mut request = handle.to_le_bytes().to_vec();
    for n in [
        region.mip,
        region.layer,
        region.x,
        region.y,
        region.width,
        region.height,
    ] {
        request.extend(n.to_le_bytes());
    }
    request.extend(bytes);
    call(103, &request, &mut [])?;
    Ok(())
}
pub fn gpu_release(handle: u64) -> std::result::Result<(), i32> {
    call(104, &handle.to_le_bytes(), &mut [])?;
    Ok(())
}
pub fn target_create(width: u32, height: u32) -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    if call(
        106,
        &[width.to_le_bytes(), height.to_le_bytes()].concat(),
        &mut reply,
    )? != 8
    {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn target_present(target: u64) -> std::result::Result<(), i32> {
    call(109, &target.to_le_bytes(), &mut []).map(|_| ())
}
pub fn target_copy(
    source: u64,
    destination: u64,
    source_xy: [u32; 2],
    destination_xy: [u32; 2],
    size: [u32; 2],
) -> std::result::Result<(), i32> {
    let mut request = [source.to_le_bytes(), destination.to_le_bytes()].concat();
    for n in source_xy.into_iter().chain(destination_xy).chain(size) {
        request.extend(n.to_le_bytes());
    }
    call(107, &request, &mut []).map(|_| ())
}
pub fn target_clear(
    target: u64,
    mask: u32,
    rectangle: [u32; 4],
    color: u32,
    depth: f32,
) -> std::result::Result<(), i32> {
    let mut request = target.to_le_bytes().to_vec();
    for n in [mask]
        .into_iter()
        .chain(rectangle)
        .chain([color, depth.to_bits()])
    {
        request.extend(n.to_le_bytes());
    }
    call(110, &request, &mut []).map(|_| ())
}
pub fn visibility_create() -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    if call(111, &[], &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
/// Busy means no result yet. A successful poll consumes the result and permits
/// reuse; gpu_release cancels ownership without waiting for GPU completion.
pub fn visibility_poll(query: u64) -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    if call(113, &query.to_le_bytes(), &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
#[derive(Clone, Copy, Debug)]
pub struct TextureBinding {
    pub texture: u64,
    pub sampler: u32,
}
#[derive(Clone, Copy)]
pub struct IndexedDraw<'a> {
    pub pipeline: u32,
    pub vertex: u64,
    pub index: u64,
    pub uniform: u64,
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub scissor: [u32; 4],
    pub textures: &'a [TextureBinding],
}
#[derive(Clone, Copy)]
pub struct DrawState<'a> {
    /// Zero selects IndexedDraw.pipeline; otherwise a ready opaque variant ID.
    pub pipeline_variant: u64,
    pub blend_constant: [f32; 4],
    pub stencil_reference: u32,
    /// Empty uses legacy flags; nonzero IDs override each corresponding sampler.
    pub samplers: &'a [u64],
}
pub struct TextureCopy {
    pub source: u64,
    pub destination: u64,
    pub source_xy: [u32; 2],
    pub mip: u32,
    pub layer: u32,
    pub destination_xy: [u32; 2],
    pub size: [u32; 2],
}
pub fn target_copy_texture(copy: &TextureCopy) -> std::result::Result<(), i32> {
    let mut request = [copy.source.to_le_bytes(), copy.destination.to_le_bytes()].concat();
    for n in copy
        .source_xy
        .into_iter()
        .chain([copy.mip, copy.layer])
        .chain(copy.destination_xy)
        .chain(copy.size)
    {
        request.extend(n.to_le_bytes());
    }
    call(116, &request, &mut []).map(|_| ())
}
pub fn depth_create(width: u32, height: u32, stencil: bool) -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    let request = [width, height, u32::from(stencil)]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    if call(118, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn target_depth(target: u64, depth: u64) -> std::result::Result<(), i32> {
    call(
        119,
        &[target.to_le_bytes(), depth.to_le_bytes()].concat(),
        &mut [],
    )
    .map(|_| ())
}
pub fn target_clear_stencil(
    target: u64,
    mask: u32,
    area: [u32; 4],
    color: u32,
    depth: f32,
    stencil: u32,
) -> std::result::Result<(), i32> {
    let mut request = target.to_le_bytes().to_vec();
    for n in [mask]
        .into_iter()
        .chain(area)
        .chain([color, depth.to_bits(), stencil])
    {
        request.extend(n.to_le_bytes());
    }
    call(120, &request, &mut []).map(|_| ())
}
/// Bounded address modes shared by sampler descriptors 122 and 135.
pub const SAMPLER_ADDRESS_CLAMP_TO_EDGE: u32 = 0;
pub const SAMPLER_ADDRESS_REPEAT: u32 = 1;
pub const SAMPLER_ADDRESS_MIRROR_REPEAT: u32 = 2;
pub const SAMPLER_ADDRESS_CLAMP_TO_BORDER: u32 = 3;
/// Bounded border colors for descriptor 135.
pub const SAMPLER_BORDER_TRANSPARENT_BLACK: u32 = 0;
pub const SAMPLER_BORDER_OPAQUE_BLACK: u32 = 1;
pub const SAMPLER_BORDER_OPAQUE_WHITE: u32 = 2;
#[derive(Clone, Copy, Debug)]
pub struct Sampler {
    pub min_linear: bool,
    pub mag_linear: bool,
    pub mip_linear: bool,
    pub address: [u32; 3],
    pub lod: [f32; 2],
    pub anisotropy: u32,
}
impl Sampler {
    fn validate(&self, bordered: bool) -> std::result::Result<(), i32> {
        let maximum_address = if bordered {
            SAMPLER_ADDRESS_CLAMP_TO_BORDER
        } else {
            SAMPLER_ADDRESS_MIRROR_REPEAT
        };
        if self.address.iter().any(|value| *value > maximum_address)
            || (bordered && !self.address.contains(&SAMPLER_ADDRESS_CLAMP_TO_BORDER))
            || !self.lod[0].is_finite()
            || !self.lod[1].is_finite()
            || self.lod[0] < 0.0
            || self.lod[1] < self.lod[0]
            || self.lod[1] > 32.0
            || !(1..=16).contains(&self.anisotropy)
            || (self.anisotropy > 1 && !(self.min_linear && self.mag_linear && self.mip_linear))
        {
            return Err(-1);
        }
        Ok(())
    }
    fn encode(&self, border: Option<u32>) -> Vec<u8> {
        let mut request = [
            u32::from(self.min_linear),
            u32::from(self.mag_linear),
            u32::from(self.mip_linear),
        ]
        .into_iter()
        .chain(self.address)
        .chain(self.lod.map(f32::to_bits))
        .chain([self.anisotropy])
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<u8>>();
        if let Some(color) = border {
            request.extend(color.to_le_bytes());
        }
        request
    }
}
/// Operation 122: a compact, bounded filter/address/LOD/anisotropy descriptor.
pub fn sampler_create(s: &Sampler) -> std::result::Result<u64, i32> {
    s.validate(false)?;
    let request = s.encode(None);
    let mut reply = [0; 8];
    if call(122, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
/// Operation 135: the same bounded descriptor with one of three border colors.
/// A bordered address mode is required; the host still rejects the request when
/// the Vulkan device lacks ClampToBorder support.
pub fn sampler_create_bordered(s: &Sampler, border: u32) -> std::result::Result<u64, i32> {
    if border > SAMPLER_BORDER_OPAQUE_WHITE {
        return Err(-1);
    }
    s.validate(true)?;
    let request = s.encode(Some(border));
    let mut reply = [0; 8];
    if call(135, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn surface_readback(target: u64, area: [u32; 4]) -> std::result::Result<u64, i32> {
    let mut request = target.to_le_bytes().to_vec();
    for n in area {
        request.extend(n.to_le_bytes());
    }
    let mut reply = [0; 8];
    if call(124, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn readback_poll(ticket: u64, rgba: &mut [u8]) -> std::result::Result<usize, i32> {
    call(125, &ticket.to_le_bytes(), rgba)
}
pub fn nv2a_validate(block: &[u8], cube_mask: u32) -> std::result::Result<(), i32> {
    if block.len() != 13_072 || cube_mask > 15 {
        return Err(-1);
    }
    let mut request = cube_mask.to_le_bytes().to_vec();
    request.extend(block);
    call(126, &request, &mut []).map(|_| ())
}
/// Canonical 27-word generic render state; see PORT_SERVICES.md. Template
/// index names verified host-prepared shaders, never game shader source.
pub fn pipeline_prepare(template: u32, state: &[u32; 27]) -> std::result::Result<u64, i32> {
    let request = [template]
        .into_iter()
        .chain(*state)
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let mut reply = [0; 8];
    if call(127, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn pipeline_poll(variant: u64) -> std::result::Result<[u8; 32], i32> {
    let mut hash = [0; 32];
    if call(128, &variant.to_le_bytes(), &mut hash)? != 32 {
        return Err(-3);
    }
    Ok(hash)
}
pub fn target_pass_state(
    target: u64,
    mask: u32,
    color: u32,
    depth: f32,
    draws: &[IndexedDraw<'_>],
    states: &[DrawState<'_>],
    query: Option<u64>,
) -> std::result::Result<(), i32> {
    if draws.len() != states.len() || draws.len() > 4096 {
        return Err(-1);
    }
    let mut request = [target.to_le_bytes(), query.unwrap_or(0).to_le_bytes()].concat();
    for n in [mask, color, depth.to_bits(), draws.len() as u32] {
        request.extend(n.to_le_bytes());
    }
    for (draw, state) in draws.iter().zip(states) {
        if !state.samplers.is_empty() && state.samplers.len() != draw.textures.len() {
            return Err(-1);
        }
        let record = indexed_bytes(0, 0, 0, 0., std::slice::from_ref(draw))?;
        if state.pipeline_variant == 0 {
            request.extend(&record[20..24]);
        } else {
            request.extend(u32::MAX.to_le_bytes());
            request.extend(state.pipeline_variant.to_le_bytes());
        }
        for f in state.blend_constant {
            request.extend(f.to_le_bytes());
        }
        request.extend(state.stencil_reference.to_le_bytes());
        request.extend(&record[24..80]);
        for (slot, binding) in draw.textures.iter().enumerate() {
            request.extend(binding.texture.to_le_bytes());
            let sampler = state.samplers.get(slot).copied().unwrap_or(0);
            request.extend(
                if sampler == 0 {
                    binding.sampler
                } else {
                    0x8000_0000u32
                }
                .to_le_bytes(),
            );
            if sampler != 0 {
                request.extend(sampler.to_le_bytes());
            }
        }
    }
    call(123, &request, &mut []).map(|_| ())
}
pub fn draw_indexed(
    width: u32,
    height: u32,
    clear: u32,
    depth: f32,
    draws: &[IndexedDraw<'_>],
) -> std::result::Result<(), i32> {
    let request = indexed_bytes(width, height, clear, depth, draws)?;
    call(105, &request, &mut [])?;
    Ok(())
}
/// Ordered retained pass. Mask bits 1/2 clear color/depth; zero loads both.
/// Optional query brackets the complete pass. Pipelines remain host-installed.
pub fn target_pass(
    target: u64,
    clear_mask: u32,
    color: u32,
    depth: f32,
    draws: &[IndexedDraw<'_>],
    query: Option<u64>,
) -> std::result::Result<(), i32> {
    let encoded = indexed_bytes(0, 0, color, depth, draws)?;
    let mut request = target.to_le_bytes().to_vec();
    if let Some(id) = query {
        request.extend(id.to_le_bytes());
    }
    request.extend(clear_mask.to_le_bytes());
    request.extend(&encoded[8..]);
    call(if query.is_some() { 115 } else { 108 }, &request, &mut []).map(|_| ())
}
fn indexed_bytes(
    width: u32,
    height: u32,
    clear: u32,
    depth: f32,
    draws: &[IndexedDraw<'_>],
) -> std::result::Result<Vec<u8>, i32> {
    if draws.len() > 4096 || draws.iter().any(|d| d.textures.len() > 8) {
        return Err(-1);
    }
    let mut request = [width, height, clear, depth.to_bits(), draws.len() as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    for d in draws {
        request.extend(d.pipeline.to_le_bytes());
        for id in [d.vertex, d.index, d.uniform] {
            request.extend(id.to_le_bytes());
        }
        for n in [
            d.first_index,
            d.index_count,
            d.base_vertex as u32,
            d.scissor[0],
            d.scissor[1],
            d.scissor[2],
            d.scissor[3],
            d.textures.len() as u32,
        ] {
            request.extend(n.to_le_bytes());
        }
        for binding in d.textures {
            request.extend(binding.texture.to_le_bytes());
            request.extend(binding.sampler.to_le_bytes());
        }
    }
    Ok(request)
}

/// Clear a caller-owned byte slice with non-elidable stores. No transport,
/// allocation, pointer exposure, lock or native system call is involved.
/// Oversized slices are rejected before any write. This covers this slice,
/// not other copies, registers, swap, crash dumps or historical allocations.
pub fn zeroize(bytes: &mut [u8]) -> std::result::Result<(), i32> {
    if bytes.len() > 1024 * 1024 {
        return Err(-1);
    }
    for byte in bytes {
        // SAFETY: each byte is exclusively borrowed and valid for one write.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

// Local services execute in the confined CHILD, not the remote window owner.
// Bootstrap installs fixed windows and a reviewed task table before game code.
unsafe extern "C" {
    #[link_name = "gamepkg_local_call"]
    fn local_trampoline(
        operation: u32,
        request: *const u8,
        length: u32,
        reply: *mut u8,
        capacity: u32,
    ) -> i32;
}
pub fn local_call(
    operation: u32,
    request: &[u8],
    reply: &mut [u8],
) -> std::result::Result<usize, i32> {
    if request.len() > 1024 * 1024 || reply.len() > 1024 * 1024 {
        return Err(-1);
    }
    let result = unsafe {
        local_trampoline(
            operation,
            request.as_ptr(),
            request.len() as u32,
            reply.as_mut_ptr(),
            reply.len() as u32,
        )
    };
    if result < 0 {
        Err(result)
    } else if result as usize > reply.len() {
        Err(-3)
    } else {
        Ok(result as usize)
    }
}
/// Create a session-local opaque record, 1..4096 bytes. At most 64 records
/// and 64 KiB payload are retained by the trusted local runtime.
pub fn local_record_create(bytes: &[u8]) -> std::result::Result<u64, i32> {
    if bytes.is_empty() || bytes.len() > 4096 {
        return Err(-1);
    }
    let mut reply = [0u8; 8];
    if local_call(34, bytes, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn local_record_snapshot(
    record: u64,
    maximum: usize,
) -> std::result::Result<(u64, Vec<u8>), i32> {
    if maximum == 0 || maximum > 4096 {
        return Err(-1);
    }
    let mut reply = vec![0u8; maximum + 8];
    let length = local_call(35, &record.to_le_bytes(), &mut reply)?;
    if !(9..=maximum + 8).contains(&length) {
        return Err(-3);
    }
    Ok((
        u64::from_le_bytes(fixed8(&reply, 0)),
        reply[8..length].to_vec(),
    ))
}
/// Busy is a stale snapshot, without any write. Overflow fails without wrap.
pub fn local_record_compare_exchange(
    record: u64,
    version: u64,
    bytes: &[u8],
) -> std::result::Result<u64, i32> {
    if bytes.is_empty() || bytes.len() > 4096 {
        return Err(-1);
    }
    let mut request = record.to_le_bytes().to_vec();
    request.extend(version.to_le_bytes());
    request.extend(bytes);
    let mut reply = [0u8; 8];
    if local_call(36, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
/// Revoke this record ID and every copied reference to it; IDs never reuse.
pub fn local_record_release(record: u64) -> std::result::Result<(), i32> {
    if local_call(37, &record.to_le_bytes(), &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Copy at most 64 MiB between live child-local RAM windows. Both complete
/// ranges/permissions are validated before writing; overlap is safe. No pointer.
pub fn local_memory_copy(
    source: u64,
    source_offset: u64,
    target: u64,
    target_offset: u64,
    bytes: u64,
) -> std::result::Result<(), i32> {
    if bytes > 64 * 1024 * 1024 {
        return Err(-1);
    }
    let request = [
        source.to_le_bytes(),
        source_offset.to_le_bytes(),
        target.to_le_bytes(),
        target_offset.to_le_bytes(),
        bytes.to_le_bytes(),
    ]
    .concat();
    if local_call(7, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Compare and replace 1..65536 bytes atomically in a live child-local window.
/// Both slices must have the same length. True means replaced; false means a
/// stale comparison with no write. Bounds and all write permissions are checked
/// before comparison; no pointer or mapped slice is exposed. Larger copied
/// game metadata belongs in explicitly budgeted local memory, not opaque records.
pub fn local_memory_compare_exchange(
    window: u64,
    offset: u64,
    expected: &[u8],
    replacement: &[u8],
) -> std::result::Result<bool, i32> {
    if expected.is_empty() || expected.len() > 65536 || expected.len() != replacement.len() {
        return Err(-1);
    }
    let mut request = window.to_le_bytes().to_vec();
    request.extend(offset.to_le_bytes());
    request.extend((expected.len() as u32).to_le_bytes());
    request.extend(expected);
    request.extend(replacement);
    let mut output = [0u8; 4];
    if local_call(42, &request, &mut output)? != 4 {
        return Err(-3);
    }
    match u32::from_le_bytes(output) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(-3),
    }
}
/// Fill at most 64 MiB in a live child-local RAM window. The whole destination
/// must be committed and writable before any byte changes. No native pointer.
pub fn local_memory_fill(
    window: u64,
    offset: u64,
    bytes: u64,
    value: u8,
) -> std::result::Result<(), i32> {
    if bytes > 64 * 1024 * 1024 {
        return Err(-1);
    }
    let request = [
        window.to_le_bytes(),
        offset.to_le_bytes(),
        bytes.to_le_bytes(),
        u64::from(value).to_le_bytes(),
    ]
    .concat();
    if local_call(8, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
// Encode bounded opaque descriptors. This is trusted generated binding code,
// injected only after the complete dependency-free game source was checked.
fn memory_segments_request(segments: &[[u64; 3]]) -> std::result::Result<(Vec<u8>, usize), i32> {
    if segments.is_empty() || segments.len() > 32 {
        return Err(-1);
    }
    let mut request = (segments.len() as u32).to_le_bytes().to_vec();
    let mut total = 0u64;
    for segment in segments {
        if segment[2] == 0 {
            return Err(-1);
        }
        total = total.checked_add(segment[2]).ok_or(-1)?;
        if total > 1024 * 1024 {
            return Err(-1);
        }
        for value in segment {
            request.extend(value.to_le_bytes());
        }
    }
    Ok((request, total as usize))
}
/// Concatenate 1..32 opaque RAM ranges into an exact-size output (<=1 MiB).
/// All descriptors/permissions are checked before any read under one lock.
pub fn local_memory_read_segments(
    segments: &[[u64; 3]],
    output: &mut [u8],
) -> std::result::Result<(), i32> {
    let (request, total) = memory_segments_request(segments)?;
    if output.len() != total {
        return Err(-1);
    }
    if local_call(9, &request, output)? != total {
        return Err(-3);
    }
    Ok(())
}
/// Scatter one copied payload in descriptor order; later aliases win. All
/// ranges must be writable before any change. Header plus payload <=1 MiB.
pub fn local_memory_write_segments(
    segments: &[[u64; 3]],
    input: &[u8],
) -> std::result::Result<(), i32> {
    let (mut request, total) = memory_segments_request(segments)?;
    if input.len() != total || request.len() + total > 1024 * 1024 {
        return Err(-1);
    }
    request.extend(input);
    if local_call(15, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Copy 1..256 page states from an opaque child-local RAM window. Offset
/// must be 4 KiB aligned. Values: 0 uncommitted, 1 no-access, 2 read-only,
/// 3 read/write. This changes no memory/permission and grants no host address.
pub fn local_memory_page_states(
    window: u64,
    offset: u64,
    pages: u32,
) -> std::result::Result<Vec<u8>, i32> {
    if !offset.is_multiple_of(4096) || !(1..=256).contains(&pages) {
        return Err(-1);
    }
    let request = [
        window.to_le_bytes().as_slice(),
        &offset.to_le_bytes(),
        &pages.to_le_bytes(),
        &0u32.to_le_bytes(),
    ]
    .concat();
    let mut output = vec![0u8; pages as usize];
    if local_call(17, &request, &mut output)? != output.len()
        || output.iter().any(|state| *state > 3)
    {
        return Err(-3);
    }
    Ok(output)
}
/// Acquire only an actual child-local recursive mutex (0..1000 ms). Events
/// reject without consuming their signal. Cancelled reviewed tasks are denied.
pub fn local_mutex_lock(mutex: u64, milliseconds: u32) -> std::result::Result<(), i32> {
    if milliseconds > 1000 {
        return Err(-1);
    }
    let request = [mutex.to_le_bytes().as_slice(), &milliseconds.to_le_bytes()].concat();
    if local_call(26, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Wait only on an actual child-local event (0..1000 ms). A mutex is rejected
/// without acquiring it. Auto-reset signals are consumed only on success.
pub fn local_event_wait(event: u64, milliseconds: u32) -> std::result::Result<(), i32> {
    if milliseconds > 1000 {
        return Err(-1);
    }
    let request = [event.to_le_bytes().as_slice(), &milliseconds.to_le_bytes()].concat();
    if local_call(27, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalEventState {
    pub manual: bool,
    pub signaled: bool,
}
/// Snapshot event kind/state without consuming or resetting a signal. This
/// value is not a lease; subsequent use rechecks revocation and cancellation.
pub fn local_event_state(event: u64) -> std::result::Result<LocalEventState, i32> {
    let mut output = [0u8; 8];
    if local_call(28, &event.to_le_bytes(), &mut output)? != 8 {
        return Err(-3);
    }
    let manual = u32::from_le_bytes(fixed4(&output, 0));
    let signaled = u32::from_le_bytes(fixed4(&output, 4));
    if manual > 1 || signaled > 1 {
        return Err(-3);
    }
    Ok(LocalEventState {
        manual: manual != 0,
        signaled: signaled != 0,
    })
}
/// Create a child-local counted semaphore. Maximum is 1..=i32::MAX, and initial
/// must not exceed it. Uses the shared 128 synchronization-object budget.
pub fn local_semaphore_create(initial: u32, maximum: u32) -> std::result::Result<u64, i32> {
    if maximum == 0 || maximum > 0x7fffffff || initial > maximum {
        return Err(-1);
    }
    let mut output = [0u8; 8];
    if local_call(
        43,
        &[initial.to_le_bytes(), maximum.to_le_bytes()].concat(),
        &mut output,
    )? != 8
    {
        return Err(-3);
    }
    let id = u64::from_le_bytes(output);
    if id == 0 {
        return Err(-3);
    }
    Ok(id)
}
/// Atomically release 1..=i32::MAX permits and return the previous count.
/// Overflow/exceeding the maximum fails without a partial release.
pub fn local_semaphore_release(semaphore: u64, permits: u32) -> std::result::Result<u32, i32> {
    if permits == 0 || permits > 0x7fffffff {
        return Err(-1);
    }
    let mut output = [0u8; 4];
    let request = [semaphore.to_le_bytes().as_slice(), &permits.to_le_bytes()].concat();
    if local_call(44, &request, &mut output)? != 4 {
        return Err(-3);
    }
    let previous = u32::from_le_bytes(output);
    if previous > 0x7fffffff {
        return Err(-3);
    }
    Ok(previous)
}
/// Acquire one permit, with a cancellable 0..1000 ms wait. Other synchronization
/// kinds reject without changing their state. Busy means no permit at deadline.
pub fn local_semaphore_wait(semaphore: u64, milliseconds: u32) -> std::result::Result<(), i32> {
    if milliseconds > 1000 {
        return Err(-1);
    }
    let request = [
        semaphore.to_le_bytes().as_slice(),
        &milliseconds.to_le_bytes(),
    ]
    .concat();
    if local_call(45, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Retire only an actual event (1), mutex (2), or semaphore (3). Unlike an
/// ownership unlock, this refuses a held mutex. Available for cancelled-task
/// cleanup while the runtime is open; copied observations grant no lifetime.
pub fn local_sync_release(id: u64, kind: u32) -> std::result::Result<(), i32> {
    if !(1..=3).contains(&kind) {
        return Err(-1);
    }
    let request = [id.to_le_bytes().as_slice(), &kind.to_le_bytes()].concat();
    if local_call(49, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}
/// Non-consuming copied mutex state, not an ownership token or lifetime lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalMutexState {
    pub locked: bool,
    pub owned_by_caller: bool,
    pub abandoned: bool,
    pub depth: u32,
}
pub fn local_mutex_state(mutex: u64) -> std::result::Result<LocalMutexState, i32> {
    let mut output = [0u8; 16];
    if local_call(48, &mutex.to_le_bytes(), &mut output)? != 16 {
        return Err(-3);
    }
    let locked = u32::from_le_bytes(fixed4(&output, 0));
    let owned = u32::from_le_bytes(fixed4(&output, 4));
    let abandoned = u32::from_le_bytes(fixed4(&output, 8));
    let depth = u32::from_le_bytes(fixed4(&output, 12));
    if locked > 1
        || owned > 1
        || abandoned > 1
        || (owned != 0 && locked == 0)
        || (locked != 0) != (depth != 0)
        || (abandoned != 0 && locked != 0)
    {
        return Err(-3);
    }
    Ok(LocalMutexState {
        locked: locked != 0,
        owned_by_caller: owned != 0,
        abandoned: abandoned != 0,
        depth,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalSemaphoreState {
    pub count: u32,
    pub maximum: u32,
}
/// Non-consuming copied state, not a lease. Release with existing local op 25.
pub fn local_semaphore_state(semaphore: u64) -> std::result::Result<LocalSemaphoreState, i32> {
    let mut output = [0u8; 8];
    if local_call(46, &semaphore.to_le_bytes(), &mut output)? != 8 {
        return Err(-3);
    }
    let count = u32::from_le_bytes(fixed4(&output, 0));
    let maximum = u32::from_le_bytes(fixed4(&output, 4));
    if maximum == 0 || maximum > 0x7fffffff || count > maximum {
        return Err(-3);
    }
    Ok(LocalSemaphoreState { count, maximum })
}
/// Typed opaque child-local object. Kinds: event=1, mutex=2, semaphore=3,
/// reviewed task completion=4. The runtime verifies the actual kind/lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalWaitObject {
    pub id: u64,
    pub kind: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalWaitResult {
    pub index: u32,
    pub abandoned: bool,
}
/// Atomically acquire all, or the first available in caller order. Task entries
/// are non-consuming completion observations, not joins. Busy is a deadline.
/// Abandoned mutexes are acquired and explicitly reported, never normal success.
pub fn local_wait_many(
    objects: &[LocalWaitObject],
    all: bool,
    milliseconds: u32,
) -> std::result::Result<LocalWaitResult, i32> {
    if objects.is_empty() || objects.len() > 64 || milliseconds > 1000 {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(12 + objects.len() * 12);
    request.extend((objects.len() as u32).to_le_bytes());
    request.extend(u32::from(all).to_le_bytes());
    request.extend(milliseconds.to_le_bytes());
    for (index, object) in objects.iter().enumerate() {
        if object.id == 0
            || !(1..=4).contains(&object.kind)
            || objects[..index].iter().any(|old| old.id == object.id)
        {
            return Err(-1);
        }
        request.extend(object.id.to_le_bytes());
        request.extend(object.kind.to_le_bytes());
    }
    let mut output = [0u8; 8];
    if local_call(47, &request, &mut output)? != 8 {
        return Err(-3);
    }
    let index = u32::from_le_bytes(fixed4(&output, 0));
    let reason = u32::from_le_bytes(fixed4(&output, 4));
    if index as usize >= objects.len()
        || reason > 1
        || all && reason == 0 && index != 0
        || reason == 1 && objects[index as usize].kind != 2
    {
        return Err(-3);
    }
    Ok(LocalWaitResult {
        index,
        abandoned: reason == 1,
    })
}
/// Current reviewed task ID and cooperative cancellation flag. ID zero is the
/// bootstrap thread. Revocation returns Denied rather than a stale status.
pub fn local_task_status() -> std::result::Result<(u64, bool), i32> {
    let mut reply = [0; 12];
    if local_call(14, &[], &mut reply)? != 12 {
        return Err(-3);
    }
    let cancelled = u32::from_le_bytes(fixed4(&reply, 8));
    if cancelled > 1 {
        return Err(-3);
    }
    Ok((u64::from_le_bytes(fixed8(&reply, 0)), cancelled != 0))
}
/// Evidence of one successful consuming local join. The private fields can
/// only be constructed by this host-generated binding, not checked game code.
/// It owns no native object and does not keep a job alive or make it joinable.
pub struct LocalTaskJoin {
    task: u64,
    value: u64,
}
impl LocalTaskJoin {
    pub fn task_id(&self) -> u64 {
        self.task
    }
    pub fn result(&self) -> u64 {
        self.value
    }
}
/// Nonblocking actual join (local operation 11). Busy preserves the live job;
/// success consumes it exactly once and returns evidence for shared owners.
pub fn local_task_join(task: u64) -> std::result::Result<LocalTaskJoin, i32> {
    let mut output = [0u8; 8];
    if local_call(11, &task.to_le_bytes(), &mut output)? != 8 {
        return Err(-3);
    }
    Ok(LocalTaskJoin {
        task,
        value: u64::from_le_bytes(output),
    })
}
/// Non-consuming completion snapshot. A finished task remains joinable; a
/// missing/revoked task is Denied. This never resumes a suspended task.
pub fn local_task_finished(task: u64) -> std::result::Result<bool, i32> {
    let mut reply = [0u8; 4];
    if local_call(16, &task.to_le_bytes(), &mut reply)? != 4 {
        return Err(-3);
    }
    match u32::from_le_bytes(reply) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(-3),
    }
}
/// Child-local bounded copied-message queue. No raw threads or OS endpoints.
pub fn local_mailbox_create(maximum: u32, depth: u32) -> std::result::Result<u64, i32> {
    let request = [maximum.to_le_bytes(), depth.to_le_bytes()].concat();
    let mut reply = [0; 8];
    if local_call(30, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn local_mailbox_send(id: u64, message: &[u8]) -> std::result::Result<(), i32> {
    if message.len() > 65536 {
        return Err(-1);
    }
    let mut request = id.to_le_bytes().to_vec();
    request.extend(message);
    local_call(31, &request, &mut []).map(|_| ())
}
/// Timeout is at most one second. Busy means empty at timeout; Invalid for a
/// short reply buffer preserves the queued message. Empty messages are valid.
pub fn local_mailbox_receive(
    id: u64,
    milliseconds: u32,
    reply: &mut [u8],
) -> std::result::Result<usize, i32> {
    let mut request = id.to_le_bytes().to_vec();
    request.extend(milliseconds.to_le_bytes());
    local_call(32, &request, reply)
}
pub fn local_mailbox_release(id: u64) -> std::result::Result<(), i32> {
    local_call(33, &id.to_le_bytes(), &mut []).map(|_| ())
}
/// Create a paused PCM16 output stream at the original 48,000 Hz rate.
pub fn audio_stream_create(layout: u32, frames: u32) -> std::result::Result<u64, i32> {
    audio_stream_create_with_rate(48_000, layout, frames)
}

/// Create a paused PCM16 output stream. Supported source rates in Hz:
/// 22,050, 24,000, 32,000, 44,100 and 48,000. `frames` is queue capacity in
/// source frames. An unrecognized rate returns Unsupported (`-5`); older hosts
/// also return Unsupported for rates other than 48,000.
pub fn audio_stream_create_with_rate(
    sample_rate: u32,
    layout: u32,
    frames: u32,
) -> std::result::Result<u64, i32> {
    let bytes = [0u32, sample_rate, layout, frames]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let mut reply = [0; 8];
    if call(130, &bytes, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn audio_stream_submit(id: u64, pcm: &[i16]) -> std::result::Result<(), i32> {
    if pcm.len() > 1600 * 6 {
        return Err(-1);
    }
    let mut request = id.to_le_bytes().to_vec();
    request.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
    call(131, &request, &mut [])?;
    Ok(())
}
pub fn audio_stream_status(id: u64) -> std::result::Result<[u64; 4], i32> {
    let mut reply = [0; 40];
    if call(132, &id.to_le_bytes(), &mut reply)? != 40 {
        return Err(-3);
    }
    Ok(std::array::from_fn(|i| {
        u64::from_le_bytes(fixed8(&reply, i * 8))
    }))
}
pub fn audio_stream_control(id: u64, action: u32) -> std::result::Result<(), i32> {
    let mut bytes = id.to_le_bytes().to_vec();
    bytes.extend(action.to_le_bytes());
    call(133, &bytes, &mut [])?;
    Ok(())
}
pub fn audio_stream_release(id: u64) -> std::result::Result<(), i32> {
    call(134, &id.to_le_bytes(), &mut [])?;
    Ok(())
}
/// Change the stream's mix gain, with 0 silent and 128 full gain.
pub fn audio_stream_gain(id: u64, gain: u32) -> std::result::Result<(), i32> {
    if gain > 128 {
        return Err(-1);
    }
    let request = [id.to_le_bytes().as_slice(), &gain.to_le_bytes()].concat();
    call(136, &request, &mut []).map(|_| ())
}
pub fn audio_record_create(frames: u32) -> std::result::Result<u64, i32> {
    let mut reply = [0; 8];
    if call(137, &frames.to_le_bytes(), &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
/// Read stereo 48 kHz PCM16 in little-endian order from this session's mix.
pub fn audio_record_read(
    id: u64,
    frames: u32,
    reply: &mut [u8],
) -> std::result::Result<usize, i32> {
    let request = [id.to_le_bytes().as_slice(), &frames.to_le_bytes()].concat();
    call(138, &request, reply)
}
pub fn audio_record_release(id: u64) -> std::result::Result<(), i32> {
    call(139, &id.to_le_bytes(), &mut []).map(|_| ())
}
pub fn capture_create(layout: u32, frames: u32) -> std::result::Result<u64, i32> {
    let bytes = [0u32, 48000, layout, frames]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let mut reply = [0; 8];
    if call(140, &bytes, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}
pub fn capture_read(id: u64, frames: u32, reply: &mut [u8]) -> std::result::Result<usize, i32> {
    let mut bytes = id.to_le_bytes().to_vec();
    bytes.extend(frames.to_le_bytes());
    call(141, &bytes, reply)
}
pub fn capture_status(id: u64) -> std::result::Result<[u64; 4], i32> {
    let mut reply = [0; 32];
    if call(142, &id.to_le_bytes(), &mut reply)? != 32 {
        return Err(-3);
    }
    Ok(std::array::from_fn(|i| {
        u64::from_le_bytes(fixed8(&reply, i * 8))
    }))
}
pub fn capture_release(id: u64) -> std::result::Result<(), i32> {
    call(143, &id.to_le_bytes(), &mut [])?;
    Ok(())
}

/// One reviewed JAudio-style DSP/event record: kind 1 rate, 2 play state,
/// 3 sample count, 4 subframe, 5 logical channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JAudioEvent {
    pub kind: u32,
    pub channel: u32,
    pub value: u32,
    pub tick: u64,
}

/// One timed voice parameter point. `tick` is a host-owned logical DSP tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JAudioPoint {
    pub tick: u64,
    pub pitch: i32,
    pub pan: i32,
    pub volume: u32,
    pub expression: u32,
    pub filter: u32,
}

/// Allocate a logical voice. The returned ID is a stable table index; pass
/// `u32::MAX` to force-stop all voices. Priority-based stealing emits a logical
/// channel event for the stopped voice.
pub fn jaudio_allocate(
    priority: u32,
    bus: u32,
    pitch: i32,
    pan: i32,
    volume: u32,
    expression: u32,
    filter: u32,
) -> std::result::Result<u32, i32> {
    if priority > 255
        || bus >= 8
        || !(-1024..=1024).contains(&pitch)
        || !(-128..=128).contains(&pan)
        || volume > 128
        || expression > 128
        || filter > 128
    {
        return Err(-1);
    }
    let request = [
        priority.to_le_bytes(),
        bus.to_le_bytes(),
        (pitch as u32).to_le_bytes(),
        (pan as u32).to_le_bytes(),
        volume.to_le_bytes(),
        expression.to_le_bytes(),
        filter.to_le_bytes(),
    ]
    .concat();
    let mut reply = [0u8; 4];
    if call(166, &request, &mut reply)? != 4 {
        return Err(-3);
    }
    Ok(u32::from_le_bytes(reply))
}

/// Force-stop one voice, or every voice when `id == u32::MAX`. A stopped slot
/// emits a play-state event and becomes available for a later allocation.
pub fn jaudio_stop(id: u32) -> std::result::Result<(), i32> {
    if call(167, &id.to_le_bytes(), &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Set immediate voice pitch/pan/volume/expression/filter parameters.
pub fn jaudio_voice_params(
    id: u32,
    pitch: i32,
    pan: i32,
    volume: u32,
    expression: u32,
    filter: u32,
) -> std::result::Result<(), i32> {
    if !(-1024..=1024).contains(&pitch)
        || !(-128..=128).contains(&pan)
        || volume > 128
        || expression > 128
        || filter > 128
    {
        return Err(-1);
    }
    let request = [
        id.to_le_bytes(),
        (pitch as u32).to_le_bytes(),
        (pan as u32).to_le_bytes(),
        volume.to_le_bytes(),
        expression.to_le_bytes(),
        filter.to_le_bytes(),
    ]
    .concat();
    if call(168, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Add up to 16 deterministic timed parameter points to a voice.
pub fn jaudio_voice_automation(id: u32, points: &[JAudioPoint]) -> std::result::Result<(), i32> {
    if points.is_empty() || points.len() > 16 {
        return Err(-1);
    }
    let mut request = [id.to_le_bytes(), (points.len() as u32).to_le_bytes()].concat();
    for point in points {
        if !(-1024..=1024).contains(&point.pitch)
            || !(-128..=128).contains(&point.pan)
            || point.volume > 128
            || point.expression > 128
            || point.filter > 128
        {
            return Err(-1);
        }
        request.extend(point.tick.to_le_bytes());
        request.extend((point.pitch as u32).to_le_bytes());
        request.extend((point.pan as u32).to_le_bytes());
        request.extend(point.volume.to_le_bytes());
        request.extend(point.expression.to_le_bytes());
        request.extend(point.filter.to_le_bytes());
    }
    if call(169, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Configure a DSP bus. `route == None` disables routing; otherwise it names a
/// reviewed bus index. Pan power/switch, volume mode and oscillator are modes
/// from the host vocabulary, not game-supplied DSP code.
#[allow(clippy::too_many_arguments)]
pub fn jaudio_bus_params(
    bus: u32,
    pitch: i32,
    pan: i32,
    volume: u32,
    expression: u32,
    filter: u32,
    pan_power: u32,
    pan_switch: u32,
    volume_mode: u32,
    oscillator: u32,
    route: Option<u32>,
) -> std::result::Result<(), i32> {
    if bus >= 8
        || !(-1024..=1024).contains(&pitch)
        || !(-128..=128).contains(&pan)
        || volume > 128
        || expression > 128
        || filter > 128
        || !(1..=4).contains(&pan_power)
        || pan_switch > 2
        || volume_mode > 2
        || oscillator > 2
        || route.is_some_and(|route| route >= 8 || route == bus)
    {
        return Err(-1);
    }
    let request = [
        bus.to_le_bytes(),
        (pitch as u32).to_le_bytes(),
        (pan as u32).to_le_bytes(),
        volume.to_le_bytes(),
        expression.to_le_bytes(),
        filter.to_le_bytes(),
        pan_power.to_le_bytes(),
        pan_switch.to_le_bytes(),
        volume_mode.to_le_bytes(),
        oscillator.to_le_bytes(),
        route.unwrap_or(u32::MAX).to_le_bytes(),
    ]
    .concat();
    if call(170, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Advance the reviewed DSP tick and apply due voice automation.
pub fn jaudio_advance(tick: u64) -> std::result::Result<(), i32> {
    if call(171, &tick.to_le_bytes(), &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Report a reviewed AI/DSP event value. No callback pointer crosses the ABI.
pub fn jaudio_notify(kind: u32, channel: u32, value: u32) -> std::result::Result<(), i32> {
    if !(1..=5).contains(&kind) || channel >= 32 || value > 96_000 {
        return Err(-1);
    }
    let request = [
        kind.to_le_bytes(),
        channel.to_le_bytes(),
        value.to_le_bytes(),
    ]
    .concat();
    if call(172, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Disc-stream pause/prepare hook. `prepared` is a reviewed generation number.
pub fn jaudio_disc_stream(pause: bool, prepared: u32) -> std::result::Result<(), i32> {
    if prepared > 4096 {
        return Err(-1);
    }
    let request = [(pause as u32).to_le_bytes(), prepared.to_le_bytes()].concat();
    if call(173, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Drain all pending JAudio-style events in emission order.
pub fn jaudio_events() -> std::result::Result<Vec<JAudioEvent>, i32> {
    let mut reply = [0u8; 24 * 256];
    let used = call(174, &[], &mut reply)?;
    if used % 24 != 0 {
        return Err(-3);
    }
    Ok(reply[..used]
        .as_chunks::<24>()
        .0
        .iter()
        .map(|record| JAudioEvent {
            kind: u32::from_le_bytes(record[0..4].try_into().unwrap()),
            channel: u32::from_le_bytes(record[4..8].try_into().unwrap()),
            value: u32::from_le_bytes(record[8..12].try_into().unwrap()),
            tick: u64::from_le_bytes(record[16..24].try_into().unwrap()),
        })
        .collect())
}

/// One copied raster vertex. All floats are finite host-reviewed values; the
/// color word is RGBA8 in little-endian byte order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct J3DVertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub u: f32,
    pub v: f32,
    pub lod: f32,
    pub ndl: f32,
    pub fog: f32,
    pub color: u32,
    /// Four little-endian signed bytes: normal x/y and tangent x/y. The host
    /// reconstructs positive Z and derives the bitangent.
    pub nbt: u32,
}

/// Three fixed-size mip levels: 4x4, 2x2 and 1x1 RGBA8 texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct J3DTexture {
    pub base: [u8; 64],
    pub mip1: [u8; 16],
    pub mip2: [u8; 4],
}

/// Return the deterministic compiler profile for a retained J3D/GX state.
pub fn j3d_profile(identity: &[u8; 32]) -> std::result::Result<[u8; 32], i32> {
    let mut reply = [0u8; 32];
    if call(176, identity, &mut reply)? != 32 {
        return Err(-3);
    }
    Ok(reply)
}

/// Render a bounded triangle list with a retained J3D/GX state. The host owns
/// all raster state and returns only copied RGBA8 pixels.
pub fn j3d_raster(
    identity: &[u8; 32],
    width: u32,
    height: u32,
    clear: u32,
    triangles: &[[J3DVertex; 3]],
    textures: &[J3DTexture],
) -> std::result::Result<Vec<u8>, i32> {
    if width == 0
        || width > 512
        || height == 0
        || height > 512
        || triangles.len() > 512
        || textures.len() > 8
        || triangles.iter().flatten().any(|vertex| {
            !vertex.x.is_finite()
                || !vertex.y.is_finite()
                || !vertex.z.is_finite()
                || !vertex.u.is_finite()
                || !vertex.v.is_finite()
                || !vertex.lod.is_finite()
                || !vertex.ndl.is_finite()
                || !vertex.fog.is_finite()
        })
    {
        return Err(-1);
    }
    let needed = (width as usize) * (height as usize) * 4;
    let mut request = Vec::with_capacity(52 + triangles.len() * 360 + textures.len() * 84);
    request.extend_from_slice(identity);
    request.extend(width.to_le_bytes());
    request.extend(height.to_le_bytes());
    request.extend((triangles.len() as u32).to_le_bytes());
    request.extend((textures.len() as u32).to_le_bytes());
    request.extend(clear.to_le_bytes());
    for triangle in triangles {
        for vertex in triangle {
            for value in [
                vertex.x.to_bits(),
                vertex.y.to_bits(),
                vertex.z.to_bits(),
                vertex.u.to_bits(),
                vertex.v.to_bits(),
                vertex.lod.to_bits(),
                vertex.ndl.to_bits(),
                vertex.fog.to_bits(),
                vertex.color,
                vertex.nbt,
            ] {
                request.extend(value.to_le_bytes());
            }
        }
    }
    for texture in textures {
        request.extend_from_slice(&texture.base);
        request.extend_from_slice(&texture.mip1);
        request.extend_from_slice(&texture.mip2);
    }
    let mut reply = vec![0u8; needed];
    if call(175, &request, &mut reply)? != needed {
        return Err(-3);
    }
    Ok(reply)
}

/// One copied v2 raster vertex. The first nine words are finite IEEE floats;
/// the last two are the packed RGBA color and four signed NBT bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct J3DVertexV2 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
    pub u: f32,
    pub v: f32,
    pub lod: f32,
    pub ndl: f32,
    pub fog: f32,
    pub color: u32,
    pub nbt: u32,
}

/// Three fixed mip levels and an optional bounded TLUT. Format 0 has no TLUT;
/// formats 1..=3 carry exactly 512 copied bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct J3DTextureV2 {
    pub base: [u8; 64],
    pub mip1: [u8; 16],
    pub mip2: [u8; 4],
    pub tlut_format: u32,
    pub tlut: Vec<u8>,
}

/// The exact 32-byte identity followed by 226 canonical state words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct J3DMaterialRecall {
    pub identity: [u8; 32],
    pub state: Vec<u32>,
}

/// Planes selected by a v2 raster reply mask. Unselected planes are empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct J3DRasterV2Reply {
    pub rgba: Vec<u8>,
    pub depth: Vec<u8>,
    pub stencil: Vec<u8>,
}

/// Host-owned callback capability snapshot. `flags` bit 0 reports queue
/// overflow; every other field is a copied numeric fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackCapabilities {
    pub supported_mask: u32,
    pub active_mask: u32,
    pub max_dac_frames: u32,
    pub flags: u32,
}

/// Exact host VI observation returned by operation 187.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostViState {
    pub present_field: u64,
    pub parity: u32,
    pub standard: u32,
    pub present_ns: u64,
    pub source_flags: u32,
    pub reserved: u32,
}

/// Exact host AI observation returned by operation 188.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostAiState {
    pub output_rate_hz: u32,
    pub dac_rate_hz: u32,
    pub running_streams: u32,
    pub flags: u32,
    pub mixed_frames: u64,
    pub consumed_samples: u64,
}

/// One fixed 40-byte host callback record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackRecord {
    pub kind: u32,
    pub logical_id: u32,
    pub seq: u64,
    pub host_ns: u64,
    pub field_or_sample: u64,
    pub value0: u32,
    pub value1: u32,
}

/// A 28-byte header followed by interleaved stereo PCM16LE samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PcmRead {
    pub seq: u64,
    pub sample_rate_hz: u32,
    pub channels: u32,
    pub frames: u32,
    pub flags: u32,
    pub samples: Vec<i16>,
}

/// One copied THP chunk with its host timeline facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThpChunk {
    pub seq: u64,
    pub offset: u64,
    pub bytes: Vec<u8>,
    pub flags: u32,
    pub field: u64,
    pub dac_sample: u64,
}

/// Exact THP read-ahead status returned by operation 193.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThpReadStatus {
    pub stream: u64,
    pub total: u64,
    pub consumed: u64,
    pub queued: u32,
    pub flags: u32,
    pub field: u64,
    pub dac_sample: u64,
}

/// One 32-byte font glyph record. Bearing words are signed little-endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontGlyphRecord {
    pub codepoint: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub advance: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
}

/// One 12-byte signed kerning pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontKernRecord {
    pub first: u32,
    pub second: u32,
    pub offset: i32,
}

/// A copied RGBA8 atlas with fixed-width glyph and kern records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontAtlas<'a> {
    pub width: u32,
    pub height: u32,
    pub flags: u32,
    pub reserved: u32,
    pub rgba: &'a [u8],
    pub glyphs: &'a [FontGlyphRecord],
    pub kerns: &'a [FontKernRecord],
}

/// A scaled font glyph: 24-byte metrics header followed by RGBA8 pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontAtlasGlyph {
    pub width: u32,
    pub height: u32,
    pub advance: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
    pub reserved: u32,
    pub rgba: Vec<u8>,
}

/// Exact 16-byte font measurement result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontMeasure {
    pub advance: u32,
    pub glyph_count: u32,
    pub reserved0: u32,
    pub reserved1: u32,
}

const J3D_STATE_V2_WORDS: usize = 226;
const J3D_STATE_V2_BYTES: usize = J3D_STATE_V2_WORDS * 4;
const J3D_FRAMEBUFFER_MAX_DIMENSION: u32 = 512;
const CALLBACK_EVENT_BYTES: usize = 40;
const MAX_DAC_FRAMES: u32 = 560;
const PCM_HEADER_BYTES: usize = 28;
const THP_CHUNK_HEADER_BYTES: usize = 44;
const THP_STATUS_BYTES: usize = 48;
const FONT_GLYPH_REPLY_HEADER_BYTES: usize = 24;

/// Derive the stable 32-byte identity of 226 canonical v2 state words.
pub fn j3d_material_identity_v2(
    template: u32,
    state: &[u32; J3D_STATE_V2_WORDS],
) -> std::result::Result<[u8; 32], i32> {
    let mut request = Vec::with_capacity(8 + J3D_STATE_V2_BYTES);
    request.extend_from_slice(&template.to_le_bytes());
    request.extend_from_slice(&2u32.to_le_bytes());
    for word in state {
        request.extend_from_slice(&word.to_le_bytes());
    }
    let mut reply = [0u8; 32];
    if call(177, &request, &mut reply)? != 32 {
        return Err(-3);
    }
    Ok(reply)
}

/// Install a reviewed v2 identity as a stable, never-reused material ID.
pub fn j3d_material_create(identity: &[u8; 32]) -> std::result::Result<u64, i32> {
    let mut reply = [0u8; 8];
    if call(178, identity, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}

/// Recall the exact identity and canonical state words of a retained material.
pub fn j3d_material_recall(material: u64) -> std::result::Result<J3DMaterialRecall, i32> {
    let mut reply = [0u8; 32 + J3D_STATE_V2_BYTES];
    if call(179, &material.to_le_bytes(), &mut reply)? != reply.len() {
        return Err(-3);
    }
    j3d_material_recall_decode(&reply)
}

fn j3d_material_recall_decode(reply: &[u8]) -> std::result::Result<J3DMaterialRecall, i32> {
    if reply.len() != 32 + J3D_STATE_V2_BYTES {
        return Err(-3);
    }
    let mut identity = [0u8; 32];
    identity.copy_from_slice(&reply[..32]);
    let state = reply[32..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_le_bytes(*word))
        .collect();
    Ok(J3DMaterialRecall { identity, state })
}

/// Release a v2 material. Release is not idempotent and IDs are never reused.
pub fn j3d_material_release(material: u64) -> std::result::Result<(), i32> {
    if call(180, &material.to_le_bytes(), &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

/// Create a bounded host-owned software framebuffer for v2 raster replies.
pub fn j3d_framebuffer_create(
    width: u32,
    height: u32,
    format: u32,
) -> std::result::Result<u64, i32> {
    if width == 0
        || height == 0
        || width > J3D_FRAMEBUFFER_MAX_DIMENSION
        || height > J3D_FRAMEBUFFER_MAX_DIMENSION
        || format > 2
    {
        return Err(-1);
    }
    let request = [
        width.to_le_bytes(),
        height.to_le_bytes(),
        format.to_le_bytes(),
    ]
    .concat();
    let mut reply = [0u8; 8];
    if call(181, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}

/// Clear selected RGBA, depth and stencil planes with exact copied values.
pub fn j3d_framebuffer_clear(
    framebuffer: u64,
    flags: u32,
    rgba: u32,
    depth: f32,
    stencil: u32,
) -> std::result::Result<(), i32> {
    if flags > 7 || !depth.is_finite() || stencil > 255 {
        return Err(-1);
    }
    let request = [
        framebuffer.to_le_bytes().as_slice(),
        flags.to_le_bytes().as_slice(),
        rgba.to_le_bytes().as_slice(),
        depth.to_bits().to_le_bytes().as_slice(),
        stencil.to_le_bytes().as_slice(),
    ]
    .concat();
    if call(182, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

fn j3d_raster_v2_reply_shape(reply_mask: u32, reply_len: usize) -> std::result::Result<usize, i32> {
    if reply_mask > 7 {
        return Err(-1);
    }
    if reply_mask == 0 {
        return if reply_len == 0 { Ok(0) } else { Err(-1) };
    }
    let units = ((reply_mask & 1 != 0) as usize) * 4
        + ((reply_mask & 2 != 0) as usize) * 4
        + ((reply_mask & 4 != 0) as usize);
    if reply_len == 0
        || !reply_len.is_multiple_of(units)
        || reply_len / units == 0
        || reply_len / units > (J3D_FRAMEBUFFER_MAX_DIMENSION as usize) * 512
    {
        return Err(-1);
    }
    Ok(reply_len / units)
}

fn j3d_raster_v2_decode(
    reply: &[u8],
    reply_mask: u32,
) -> std::result::Result<J3DRasterV2Reply, i32> {
    let pixels = j3d_raster_v2_reply_shape(reply_mask, reply.len())?;
    let mut out = J3DRasterV2Reply::default();
    let mut offset = 0;
    if reply_mask & 1 != 0 {
        let end = offset + pixels * 4;
        out.rgba.extend_from_slice(&reply[offset..end]);
        offset = end;
    }
    if reply_mask & 2 != 0 {
        let end = offset + pixels * 4;
        out.depth.extend_from_slice(&reply[offset..end]);
        offset = end;
    }
    if reply_mask & 4 != 0 {
        let end = offset + pixels;
        out.stencil.extend_from_slice(&reply[offset..end]);
        offset = end;
    }
    if offset != reply.len() {
        return Err(-3);
    }
    Ok(out)
}

/// Render a bounded v2 triangle list into a retained framebuffer. The caller
/// supplies the exact host reply length derived from the framebuffer size and
/// mask; selected planes are returned in mask order RGBA, depth, stencil.
pub fn j3d_raster_v2(
    material: u64,
    framebuffer: u64,
    triangles: &[[J3DVertexV2; 3]],
    textures: &[J3DTextureV2],
    reply_mask: u32,
    reply_len: usize,
) -> std::result::Result<J3DRasterV2Reply, i32> {
    if triangles.len() > 512 || textures.len() > 8 {
        return Err(-1);
    }
    j3d_raster_v2_reply_shape(reply_mask, reply_len)?;
    if triangles.iter().flatten().any(|vertex| {
        !vertex.x.is_finite()
            || !vertex.y.is_finite()
            || !vertex.z.is_finite()
            || vertex.w <= 0.0
            || !vertex.w.is_finite()
            || !vertex.u.is_finite()
            || !vertex.v.is_finite()
            || !vertex.lod.is_finite()
            || !vertex.ndl.is_finite()
            || !vertex.fog.is_finite()
    }) || textures.iter().any(|texture| {
        texture.tlut_format > 3
            || (texture.tlut_format == 0 && !texture.tlut.is_empty())
            || (texture.tlut_format != 0 && texture.tlut.len() != 512)
    }) {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(
        28 + triangles.len() * 132
            + textures
                .iter()
                .map(|texture| 88 + texture.tlut.len())
                .sum::<usize>(),
    );
    request.extend_from_slice(&material.to_le_bytes());
    request.extend_from_slice(&framebuffer.to_le_bytes());
    request.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    request.extend_from_slice(&(textures.len() as u32).to_le_bytes());
    request.extend_from_slice(&reply_mask.to_le_bytes());
    for triangle in triangles {
        for vertex in triangle {
            for value in [
                vertex.x.to_bits(),
                vertex.y.to_bits(),
                vertex.z.to_bits(),
                vertex.w.to_bits(),
                vertex.u.to_bits(),
                vertex.v.to_bits(),
                vertex.lod.to_bits(),
                vertex.ndl.to_bits(),
                vertex.fog.to_bits(),
                vertex.color,
                vertex.nbt,
            ] {
                request.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    for texture in textures {
        request.extend_from_slice(&texture.base);
        request.extend_from_slice(&texture.mip1);
        request.extend_from_slice(&texture.mip2);
        request.extend_from_slice(&texture.tlut_format.to_le_bytes());
        request.extend_from_slice(&(texture.tlut.len() as u32).to_le_bytes());
        request.extend_from_slice(&texture.tlut);
    }
    let mut reply = vec![0u8; reply_len];
    if call(183, &request, &mut reply)? != reply_len {
        return Err(-3);
    }
    j3d_raster_v2_decode(&reply, reply_mask)
}

/// Return the deterministic compiler profile of a retained v2 material.
pub fn j3d_profile_v2(material: u64) -> std::result::Result<[u8; 32], i32> {
    let mut reply = [0u8; 32];
    if call(184, &material.to_le_bytes(), &mut reply)? != 32 {
        return Err(-3);
    }
    Ok(reply)
}

/// Register a host-invoked logical callback ID. Kinds are 1 VI retrace, 2 DAC
/// mix, 3 AI/DSP mix and 4 subframe. No pointer or native handle crosses.
pub fn callback_register(kind: u32, logical_id: u32) -> std::result::Result<(), i32> {
    if !(1..=4).contains(&kind) || logical_id == 0 {
        return Err(-1);
    }
    let request = [kind.to_le_bytes(), logical_id.to_le_bytes()].concat();
    if call(185, &request, &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

fn callback_capabilities_decode(reply: &[u8]) -> std::result::Result<CallbackCapabilities, i32> {
    if reply.len() != 16 {
        return Err(-3);
    }
    let capabilities = CallbackCapabilities {
        supported_mask: u32_at(reply, 0),
        active_mask: u32_at(reply, 4),
        max_dac_frames: u32_at(reply, 8),
        flags: u32_at(reply, 12),
    };
    if capabilities.supported_mask & !0x1e != 0
        || capabilities.active_mask & !capabilities.supported_mask != 0
        || capabilities.max_dac_frames == 0
        || capabilities.flags & !1 != 0
    {
        return Err(-3);
    }
    Ok(capabilities)
}

/// Read the bounded set of host callback kinds and queue limits.
pub fn callback_capabilities() -> std::result::Result<CallbackCapabilities, i32> {
    let mut reply = [0u8; 16];
    if call(186, &[], &mut reply)? != 16 {
        return Err(-3);
    }
    callback_capabilities_decode(&reply)
}

fn host_vi_state_decode(reply: &[u8]) -> std::result::Result<HostViState, i32> {
    if reply.len() != 32 || u32_at(reply, 28) != 0 {
        return Err(-3);
    }
    Ok(HostViState {
        present_field: u64_at(reply, 0),
        parity: u32_at(reply, 8),
        standard: u32_at(reply, 12),
        present_ns: u64_at(reply, 16),
        source_flags: u32_at(reply, 24),
        reserved: u32_at(reply, 28),
    })
}

/// Copy the host VI facts observed at the actual present site.
pub fn host_vi_state() -> std::result::Result<HostViState, i32> {
    let mut reply = [0u8; 32];
    if call(187, &[], &mut reply)? != 32 {
        return Err(-3);
    }
    host_vi_state_decode(&reply)
}

fn host_ai_state_decode(reply: &[u8]) -> std::result::Result<HostAiState, i32> {
    if reply.len() != 32 {
        return Err(-3);
    }
    Ok(HostAiState {
        output_rate_hz: u32_at(reply, 0),
        dac_rate_hz: u32_at(reply, 4),
        running_streams: u32_at(reply, 8),
        flags: u32_at(reply, 12),
        mixed_frames: u64_at(reply, 16),
        consumed_samples: u64_at(reply, 24),
    })
}

/// Copy the host AI facts observed at the actual audio mix site.
pub fn host_ai_state() -> std::result::Result<HostAiState, i32> {
    let mut reply = [0u8; 32];
    if call(188, &[], &mut reply)? != 32 {
        return Err(-3);
    }
    host_ai_state_decode(&reply)
}

fn callback_record_decode(record: &[u8]) -> std::result::Result<CallbackRecord, i32> {
    if record.len() != CALLBACK_EVENT_BYTES {
        return Err(-3);
    }
    let decoded = CallbackRecord {
        kind: u32_at(record, 0),
        logical_id: u32_at(record, 4),
        seq: u64_at(record, 8),
        host_ns: u64_at(record, 16),
        field_or_sample: u64_at(record, 24),
        value0: u32_at(record, 32),
        value1: u32_at(record, 36),
    };
    if !(1..=4).contains(&decoded.kind) || decoded.logical_id == 0 {
        return Err(-3);
    }
    Ok(decoded)
}

fn callback_drain_decode(reply: &[u8]) -> std::result::Result<Vec<CallbackRecord>, i32> {
    if !reply.len().is_multiple_of(CALLBACK_EVENT_BYTES) {
        return Err(-3);
    }
    reply
        .as_chunks::<CALLBACK_EVENT_BYTES>()
        .0
        .iter()
        .map(|record| callback_record_decode(record))
        .collect()
}

/// Drain at most `max_records` fixed-size callback records into an exact byte
/// capacity. Unregistered kinds are consumed but never exposed to the guest.
pub fn callback_drain(
    max_records: u32,
    capacity: u32,
) -> std::result::Result<Vec<CallbackRecord>, i32> {
    if max_records == 0
        || capacity as usize > MAX
        || capacity < CALLBACK_EVENT_BYTES as u32
        || !(capacity as usize).is_multiple_of(CALLBACK_EVENT_BYTES)
    {
        return Err(-1);
    }
    let request = [max_records.to_le_bytes(), capacity.to_le_bytes()].concat();
    let mut reply = vec![0u8; capacity as usize];
    let used = call(189, &request, &mut reply)?;
    if used % CALLBACK_EVENT_BYTES != 0 {
        return Err(-3);
    }
    callback_drain_decode(&reply[..used])
}

fn callback_pcm_read_decode(reply: &[u8], max_frames: u32) -> std::result::Result<PcmRead, i32> {
    if reply.len() < PCM_HEADER_BYTES {
        return Err(-3);
    }
    let sample_rate_hz = u32_at(reply, 8);
    let channels = u32_at(reply, 12);
    let frames = u32_at(reply, 16);
    if !(8_000..=192_000).contains(&sample_rate_hz)
        || channels != 2
        || frames == 0
        || frames > max_frames
        || frames > MAX_DAC_FRAMES
        || u32_at(reply, 24) != 0
        || reply.len() != PCM_HEADER_BYTES + frames as usize * 4
    {
        return Err(-3);
    }
    Ok(PcmRead {
        seq: u64_at(reply, 0),
        sample_rate_hz,
        channels,
        frames,
        flags: u32_at(reply, 20),
        samples: reply[PCM_HEADER_BYTES..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| i16::from_le_bytes(*sample))
            .collect(),
    })
}

/// Read one bounded interleaved stereo PCM16LE snapshot by host sequence.
pub fn callback_pcm_read(
    seq: u32,
    max_frames: u32,
    capacity: u32,
) -> std::result::Result<PcmRead, i32> {
    if max_frames == 0
        || max_frames > MAX_DAC_FRAMES
        || capacity as usize > MAX
        || (capacity as usize) < PCM_HEADER_BYTES + max_frames as usize * 4
    {
        return Err(-1);
    }
    let request = [
        seq.to_le_bytes(),
        max_frames.to_le_bytes(),
        capacity.to_le_bytes(),
    ]
    .concat();
    let mut reply = vec![0u8; capacity as usize];
    let used = call(190, &request, &mut reply)?;
    callback_pcm_read_decode(&reply[..used], max_frames)
}

/// Create a bounded host read-ahead stream over a reviewed read-only grant.
pub fn thp_read_stream_create(
    grant: u64,
    start: u64,
    length: u64,
    chunk: u32,
    slots: u32,
    name: &str,
) -> std::result::Result<u64, i32> {
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 4096
        || text_component(bytes).is_err()
        || chunk == 0
        || chunk > 65_536
        || !(2..=4).contains(&slots)
        || length == 0
        || length > 67_108_864
        || start.checked_add(length).is_none()
    {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(28 + bytes.len());
    request.extend_from_slice(&grant.to_le_bytes());
    request.extend_from_slice(&start.to_le_bytes());
    request.extend_from_slice(&length.to_le_bytes());
    request.extend_from_slice(&chunk.to_le_bytes());
    request.extend_from_slice(&slots.to_le_bytes());
    request.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    request.extend_from_slice(bytes);
    let mut reply = [0u8; 8];
    if call(191, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}

fn thp_chunk_decode(reply: &[u8], max_bytes: u32) -> std::result::Result<ThpChunk, i32> {
    if reply.len() < THP_CHUNK_HEADER_BYTES {
        return Err(-3);
    }
    let bytes = u32_at(reply, 16) as usize;
    if bytes == 0
        || bytes > max_bytes as usize
        || reply.len() != THP_CHUNK_HEADER_BYTES + bytes
        || u32_at(reply, 40) != 0
        || u32_at(reply, 20) > 7
    {
        return Err(-3);
    }
    Ok(ThpChunk {
        seq: u64_at(reply, 0),
        offset: u64_at(reply, 8),
        bytes: reply[THP_CHUNK_HEADER_BYTES..].to_vec(),
        flags: u32_at(reply, 20),
        field: u64_at(reply, 24),
        dac_sample: u64_at(reply, 32),
    })
}

/// Drain one encoded THP chunk with its fixed 44-byte copied header.
pub fn thp_read_chunk(
    stream: u64,
    max_bytes: u32,
    capacity: u32,
) -> std::result::Result<ThpChunk, i32> {
    if max_bytes == 0
        || max_bytes > 65_536
        || capacity as usize > MAX
        || (capacity as usize) < THP_CHUNK_HEADER_BYTES + max_bytes as usize
    {
        return Err(-1);
    }
    let request = [
        stream.to_le_bytes().as_slice(),
        max_bytes.to_le_bytes().as_slice(),
        capacity.to_le_bytes().as_slice(),
    ]
    .concat();
    let mut reply = vec![0u8; capacity as usize];
    let used = call(192, &request, &mut reply)?;
    thp_chunk_decode(&reply[..used], max_bytes)
}

fn thp_status_decode(reply: &[u8], stream: u64) -> std::result::Result<ThpReadStatus, i32> {
    if reply.len() != THP_STATUS_BYTES || u64_at(reply, 0) != stream || u32_at(reply, 28) > 7 {
        return Err(-3);
    }
    Ok(ThpReadStatus {
        stream: u64_at(reply, 0),
        total: u64_at(reply, 8),
        consumed: u64_at(reply, 16),
        queued: u32_at(reply, 24),
        flags: u32_at(reply, 28),
        field: u64_at(reply, 32),
        dac_sample: u64_at(reply, 40),
    })
}

/// Read the exact 48-byte THP read-ahead status record.
pub fn thp_read_status(stream: u64) -> std::result::Result<ThpReadStatus, i32> {
    let mut reply = [0u8; THP_STATUS_BYTES];
    if call(193, &stream.to_le_bytes(), &mut reply)? != THP_STATUS_BYTES {
        return Err(-3);
    }
    thp_status_decode(&reply, stream)
}

/// Stop the host worker and release a THP stream. Release is not idempotent.
pub fn thp_read_release(stream: u64) -> std::result::Result<(), i32> {
    if call(194, &stream.to_le_bytes(), &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

fn font_atlas_create_request(atlas: &FontAtlas<'_>) -> std::result::Result<Vec<u8>, i32> {
    if atlas.width == 0
        || atlas.height == 0
        || atlas.width > 1024
        || atlas.height > 1024
        || atlas.flags != 0
        || atlas.reserved != 0
        || atlas.glyphs.len() > 512
        || atlas.kerns.len() > 8192
    {
        return Err(-1);
    }
    let pixels = (atlas.width as usize)
        .checked_mul(atlas.height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or(-1)?;
    if pixels > 4 * 1024 * 1024 || atlas.rgba.len() != pixels {
        return Err(-1);
    }
    let request_len = 24 + pixels + atlas.glyphs.len() * 32 + atlas.kerns.len() * 12;
    if request_len > MAX {
        return Err(-1);
    }
    for (index, glyph) in atlas.glyphs.iter().enumerate() {
        if u64::from(glyph.x) + u64::from(glyph.w) > u64::from(atlas.width)
            || u64::from(glyph.y) + u64::from(glyph.h) > u64::from(atlas.height)
            || atlas.glyphs[..index]
                .iter()
                .any(|other| other.codepoint == glyph.codepoint)
        {
            return Err(-1);
        }
        if glyph.w != 0 && glyph.h != 0 {
            for other in &atlas.glyphs[..index] {
                if other.w != 0
                    && other.h != 0
                    && u64::from(other.x) < u64::from(glyph.x) + u64::from(glyph.w)
                    && u64::from(glyph.x) < u64::from(other.x) + u64::from(other.w)
                    && u64::from(other.y) < u64::from(glyph.y) + u64::from(glyph.h)
                    && u64::from(glyph.y) < u64::from(other.y) + u64::from(other.h)
                {
                    return Err(-1);
                }
            }
        }
    }
    let mut request = Vec::with_capacity(request_len);
    request.extend_from_slice(&atlas.width.to_le_bytes());
    request.extend_from_slice(&atlas.height.to_le_bytes());
    request.extend_from_slice(&(atlas.glyphs.len() as u32).to_le_bytes());
    request.extend_from_slice(&(atlas.kerns.len() as u32).to_le_bytes());
    request.extend_from_slice(&atlas.flags.to_le_bytes());
    request.extend_from_slice(&atlas.reserved.to_le_bytes());
    request.extend_from_slice(atlas.rgba);
    for glyph in atlas.glyphs {
        request.extend_from_slice(&glyph.codepoint.to_le_bytes());
        request.extend_from_slice(&glyph.x.to_le_bytes());
        request.extend_from_slice(&glyph.y.to_le_bytes());
        request.extend_from_slice(&glyph.w.to_le_bytes());
        request.extend_from_slice(&glyph.h.to_le_bytes());
        request.extend_from_slice(&glyph.advance.to_le_bytes());
        request.extend_from_slice(&glyph.bearing_x.to_le_bytes());
        request.extend_from_slice(&glyph.bearing_y.to_le_bytes());
    }
    for (index, kern) in atlas.kerns.iter().enumerate() {
        if atlas.kerns[..index]
            .iter()
            .any(|other| other.first == kern.first && other.second == kern.second)
        {
            return Err(-1);
        }
        request.extend_from_slice(&kern.first.to_le_bytes());
        request.extend_from_slice(&kern.second.to_le_bytes());
        request.extend_from_slice(&kern.offset.to_le_bytes());
    }
    Ok(request)
}

/// Install a copied RGBA8 glyph atlas with exact records; no native font API,
/// file handle or pointer survives the call.
pub fn font_atlas_create(atlas: &FontAtlas<'_>) -> std::result::Result<u64, i32> {
    let request = font_atlas_create_request(atlas)?;
    let mut reply = [0u8; 8];
    if call(195, &request, &mut reply)? != 8 {
        return Err(-3);
    }
    Ok(u64::from_le_bytes(reply))
}

fn font_atlas_glyph_decode(reply: &[u8]) -> std::result::Result<FontAtlasGlyph, i32> {
    if reply.len() < FONT_GLYPH_REPLY_HEADER_BYTES || u32_at(reply, 20) != 0 {
        return Err(-3);
    }
    let width = u32_at(reply, 0);
    let height = u32_at(reply, 4);
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or(-3)?;
    if reply.len() != FONT_GLYPH_REPLY_HEADER_BYTES + pixels {
        return Err(-3);
    }
    Ok(FontAtlasGlyph {
        width,
        height,
        advance: u32_at(reply, 8),
        bearing_x: i32::from_le_bytes(fixed4(reply, 12)),
        bearing_y: i32::from_le_bytes(fixed4(reply, 16)),
        reserved: u32_at(reply, 20),
        rgba: reply[FONT_GLYPH_REPLY_HEADER_BYTES..].to_vec(),
    })
}

/// Rasterize one atlas glyph at an integer scale (0 means original size). The
/// caller supplies the exact metrics-plus-pixels reply length.
pub fn font_atlas_glyph(
    font: u64,
    codepoint: u32,
    scale: u32,
    reply_len: usize,
) -> std::result::Result<FontAtlasGlyph, i32> {
    if scale > 4 || !(FONT_GLYPH_REPLY_HEADER_BYTES..=MAX).contains(&reply_len) {
        return Err(-1);
    }
    let request = [
        font.to_le_bytes().as_slice(),
        codepoint.to_le_bytes().as_slice(),
        scale.to_le_bytes().as_slice(),
    ]
    .concat();
    let mut reply = vec![0u8; reply_len];
    if call(196, &request, &mut reply)? != reply_len {
        return Err(-3);
    }
    font_atlas_glyph_decode(&reply)
}

fn font_atlas_measure_decode(reply: &[u8]) -> std::result::Result<FontMeasure, i32> {
    if reply.len() != 16 || u32_at(reply, 8) != 0 || u32_at(reply, 12) != 0 {
        return Err(-3);
    }
    Ok(FontMeasure {
        advance: u32_at(reply, 0),
        glyph_count: u32_at(reply, 4),
        reserved0: u32_at(reply, 8),
        reserved1: u32_at(reply, 12),
    })
}

/// Measure copied codepoints with optional signed kerning between neighbours.
pub fn font_atlas_measure(
    font: u64,
    codepoints: &[u32],
    flags: u32,
) -> std::result::Result<FontMeasure, i32> {
    if flags & !1 != 0 || codepoints.len() > 4096 {
        return Err(-1);
    }
    let mut request = Vec::with_capacity(16 + codepoints.len() * 4);
    request.extend_from_slice(&font.to_le_bytes());
    request.extend_from_slice(&(codepoints.len() as u32).to_le_bytes());
    request.extend_from_slice(&flags.to_le_bytes());
    for codepoint in codepoints {
        request.extend_from_slice(&codepoint.to_le_bytes());
    }
    let mut reply = [0u8; 16];
    if call(197, &request, &mut reply)? != 16 {
        return Err(-3);
    }
    font_atlas_measure_decode(&reply)
}

/// Release a copied font atlas. Release is not idempotent.
pub fn font_atlas_release(font: u64) -> std::result::Result<(), i32> {
    if call(198, &font.to_le_bytes(), &mut [])? != 0 {
        return Err(-3);
    }
    Ok(())
}

// Shared by every test module that embeds this binding, including generated
// bootstrap fixtures: they all contend for the same CLIENT slot.
#[cfg(test)]
pub(crate) static TEST_BINDING_LOCK: Mutex<()> = Mutex::new(());

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    fn file(s: UnixStream) -> File {
        File::from(OwnedFd::from(s))
    }
    #[test]
    fn generated_simd_helpers_are_direct_fixed_width_operations() {
        assert_eq!(
            simd_u32x4_add([1, 2, 3, 4], [10, 20, 30, 40]),
            [11, 22, 33, 44]
        );
        assert_eq!(
            simd_u32x8_add([1, 2, 3, 4, 5, 6, 7, 8], [10, 20, 30, 40, 50, 60, 70, 80]),
            [11, 22, 33, 44, 55, 66, 77, 88]
        );
        assert_eq!(simd_u32x8_wrapping_sum([1, 2, 3, 4, 5, 6, 7, 8]), 36);
        assert_eq!(
            simd_f32x4_add([1.0, 2.0, 3.0, 4.0], [10.0, 20.0, 30.0, 40.0]),
            [11.0, 22.0, 33.0, 44.0]
        );
        assert_eq!(
            simd_f32x4_mul([1.0, 2.0, 3.0, 4.0], [10.0, 20.0, 30.0, 40.0]),
            [10.0, 40.0, 90.0, 160.0]
        );
        assert_eq!(simd_f32x4_sum([1.0, 2.0, 3.0, 4.0]), 10.0);
        assert_eq!(
            simd_f32x8_add(
                [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
                [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0]
            ),
            [11.0, 22.0, 33.0, 44.0, 55.0, 66.0, 77.0, 88.0]
        );
        assert_eq!(
            simd_f32x8_mul(
                [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
                [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0]
            ),
            [10.0, 40.0, 90.0, 160.0, 250.0, 360.0, 490.0, 640.0]
        );
        assert_eq!(
            simd_f32x8_sum([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]),
            36.0
        );
        assert_eq!(simd_u32x4_wrapping_sum([1, 2, 3, 4]), 10);
        assert_eq!(
            simd_u32x4_sub([10, 20, 30, 40], [1, 2, 3, 4]),
            [9, 18, 27, 36]
        );
        assert_eq!(
            simd_u32x8_sub([10, 20, 30, 40, 50, 60, 70, 80], [1, 2, 3, 4, 5, 6, 7, 8]),
            [9, 18, 27, 36, 45, 54, 63, 72]
        );
        assert_eq!(
            simd_u32x4_and([0xf0, 0x0f, 0xaa, 0x55], [0xff, 0x0f, 0x55, 0xaa]),
            [0xf0, 0x0f, 0x00, 0x00]
        );
        assert_eq!(
            simd_u32x4_or([0xf0, 0x0f, 0xaa, 0x55], [0x0f, 0x10, 0x55, 0xaa]),
            [0xff, 0x1f, 0xff, 0xff]
        );
        assert_eq!(
            simd_u32x4_xor([0xff, 0x0f, 0xaa, 0x55], [0x0f, 0x0f, 0x55, 0xaa]),
            [0xf0, 0x00, 0xff, 0xff]
        );
        assert_eq!(
            simd_u32x8_xor([1, 2, 3, 4, 5, 6, 7, 8], [0, 1, 0, 1, 0, 1, 0, 1]),
            [1, 3, 3, 5, 5, 7, 7, 9]
        );
        assert_eq!(simd_u32x4_shl([1, 2, 3, 4], 2), [4, 8, 12, 16]);
        assert_eq!(simd_u32x4_shr([16, 32, 64, 128], 4), [1, 2, 4, 8]);
        assert_eq!(
            simd_f32x4_sub([10.0, 20.0, 30.0, 40.0], [2.0, 4.0, 5.0, 8.0]),
            [8.0, 16.0, 25.0, 32.0]
        );
        assert_eq!(
            simd_f32x4_div([10.0, 20.0, 30.0, 40.0], [2.0, 4.0, 5.0, 8.0]),
            [5.0, 5.0, 6.0, 5.0]
        );
        assert_eq!(
            simd_f32x8_div(
                [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0],
                [2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0]
            ),
            [5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0]
        );
        assert_eq!(simd_f32x4_abs([-1.0, 2.0, -3.0, 4.0]), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            simd_f32x4_neg([-1.0, 2.0, -3.0, 4.0]),
            [1.0, -2.0, 3.0, -4.0]
        );
        assert_eq!(
            simd_f32x4_mul_add(
                [1.0, 2.0, 3.0, 4.0],
                [10.0, 20.0, 30.0, 40.0],
                [1.0, 2.0, 3.0, 4.0]
            ),
            [11.0, 42.0, 93.0, 164.0]
        );
        assert_eq!(simd_f32x4_product([1.0, 2.0, 3.0, 4.0]), 24.0);
        assert_eq!(
            simd_f32x8_product([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]),
            40320.0
        );
        assert_eq!(
            simd_f32x4_dot([1.0, 2.0, 3.0, 4.0], [10.0, 20.0, 30.0, 40.0]),
            300.0
        );
        assert_eq!(simd_f32x4_min([3.0, 1.0, 4.0, 2.0]), 1.0);
        assert_eq!(simd_f32x4_max([3.0, 1.0, 4.0, 2.0]), 4.0);
        assert!(simd_f32x8_min([3.0, f32::NAN, 4.0, 2.0, 0.0, 9.0, 8.0, 7.0]).is_nan());
        assert!(simd_f32x8_max([3.0, 1.0, 4.0, 2.0, 0.0, 9.0, f32::NAN, 7.0]).is_nan());
    }
    #[test]
    fn audio_create_reuses_existing_wire_format_and_propagates_unsupported() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let id = 0x1234_5678_9abc_def0u64;
        let mut rates = [48_000u32, 32_000, 96_000].into_iter();
        connect_local(move |operation, request, capacity| {
            assert_eq!(operation, 130);
            assert_eq!(capacity, 8);
            let rate = rates.next().unwrap();
            let expected = [0u32, rate, 1, 512]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>();
            assert_eq!(request, expected);
            if rate == 96_000 {
                Err(-5)
            } else {
                Ok(id.to_le_bytes().to_vec())
            }
        })
        .unwrap();
        assert_eq!(audio_stream_create(1, 512), Ok(id));
        assert_eq!(audio_stream_create_with_rate(32_000, 1, 512), Ok(id));
        assert_eq!(audio_stream_create_with_rate(96_000, 1, 512), Err(-5));
        disconnect();
    }
    #[test]
    fn performance_samples_validate_exact_shape_and_unaligned_units() {
        let expected = PerformanceSample {
            counter: 0x123456789abcdef,
            frequency: 3_579_545,
            uptime_ms: u64::MAX,
        };
        let mut bytes = vec![0xee];
        for value in [expected.counter, expected.frequency, expected.uptime_ms] {
            bytes.extend(value.to_le_bytes());
        }
        assert_eq!(performance_sample_decode(&bytes[1..]), Ok(expected));
        for length in 0..24 {
            assert_eq!(performance_sample_decode(&bytes[1..1 + length]), Err(-3));
        }
        assert_eq!(performance_sample_decode(&[0u8; 25]), Err(-3));
        for (counter, frequency) in [(1u64, 0u64), (u64::MAX, 1), (1, u64::MAX)] {
            let mut bytes = [0u8; 24];
            bytes[..8].copy_from_slice(&counter.to_le_bytes());
            bytes[8..16].copy_from_slice(&frequency.to_le_bytes());
            assert_eq!(performance_sample_decode(&bytes), Err(-3));
        }
    }
    #[test]
    fn clock_samples_decode_unaligned_fixed_width_fields_and_reject_malformed_values() {
        let expected = ClockSample {
            counter: 0x123456789abcdef,
            frequency: 1_000_000_000,
            uptime_ms: 0x23456789abcdef01,
            utc_100ns: 0x3456789abcdef012,
        };
        let mut data = vec![0xa5];
        for value in [
            expected.counter,
            expected.frequency,
            expected.uptime_ms,
            expected.utc_100ns,
        ] {
            data.extend(value.to_le_bytes());
        }
        assert_eq!(clock_sample_decode(&data[1..]), Ok(expected));
        for length in 0..32 {
            assert_eq!(clock_sample_decode(&data[1..1 + length]), Err(-3));
        }
        assert_eq!(clock_sample_decode(&[0u8; 33]), Err(-3));
        for (counter, frequency) in [(1u64, 0u64), (u64::MAX, 1), (1, u64::MAX)] {
            let mut bytes = [0u8; 32];
            bytes[..8].copy_from_slice(&counter.to_le_bytes());
            bytes[8..16].copy_from_slice(&frequency.to_le_bytes());
            assert_eq!(clock_sample_decode(&bytes), Err(-3));
        }
    }
    #[test]
    fn fixed_decoders_preserve_unaligned_little_endian_bits_and_trap_short_buffers() {
        let wire = [0xee, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xdd];
        assert_eq!(u16::from_le_bytes(fixed2(&wire, 1)), 0x2301);
        assert_eq!(u32_at(&wire, 1), 0x67452301);
        assert_eq!(u64_at(&wire, 1), 0xefcdab8967452301);
        for length in 0..8 {
            assert!(std::panic::catch_unwind(|| fixed8(&wire[..length], 0)).is_err());
        }
        for length in 0..4 {
            assert!(std::panic::catch_unwind(|| fixed4(&wire[..length], 0)).is_err());
        }
        for length in 0..2 {
            assert!(std::panic::catch_unwind(|| fixed2(&wire[..length], 0)).is_err());
        }
    }
    #[test]
    fn local_text_validation_is_bounded_and_matches_standard_utf8_for_binary_inputs() {
        for value in 0..=u16::MAX {
            let bytes = value.to_le_bytes();
            assert_eq!(
                text_from_utf8(&bytes).is_ok(),
                std::str::from_utf8(&bytes).is_ok()
            );
        }
        for bytes in [
            b"".as_slice(),
            b"plain",
            "café 日本語 🎮".as_bytes(),
            &[0xf4, 0x8f, 0xbf, 0xbf],
            &[0xf4, 0x90, 0x80, 0x80],
            &[0xed, 0xa0, 0x80],
            &[0xc0, 0x80],
            &[0xe2, 0x82],
            &[0xff],
        ] {
            assert_eq!(text_from_utf8(bytes).ok(), std::str::from_utf8(bytes).ok());
        }
        assert_eq!(
            unsafe { gamepkg_port_utf8_validate(std::ptr::null(), 0, 0) },
            0
        );
        assert_eq!(
            unsafe { gamepkg_port_utf8_validate(std::ptr::null(), 1, 0) },
            -1
        );
        assert_eq!(
            unsafe { gamepkg_port_utf8_validate(std::ptr::null(), MAX as u32 + 1, 0) },
            -1
        );
        assert_eq!(text_from_utf8(&vec![0; MAX + 1]), Err(-1));
        assert_eq!(
            unsafe { gamepkg_port_utf8_validate(std::ptr::null(), 0, 2) },
            -1
        );
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a\0",
            "line\n",
            "control\u{85}",
        ] {
            assert_eq!(text_component(name.as_bytes()), Err(-1));
        }
        assert_eq!(text_component("日本語".as_bytes()), Ok("日本語"));
    }
    #[test]
    fn malformed_directory_entries_fail_before_they_become_game_paths() {
        let wire = |kind: u32, name: &[u8]| {
            [
                kind.to_le_bytes().as_slice(),
                &(name.len() as u32).to_le_bytes(),
                name,
            ]
            .concat()
        };
        let mut valid = wire(1, "café".as_bytes());
        valid.extend(wire(2, b"folder"));
        let entries = decode_directory_entries(&valid).unwrap();
        assert_eq!(entries[0].name, "café");
        assert!(!entries[0].directory);
        assert!(entries[1].directory);
        assert!(decode_directory_entries(&[]).unwrap().is_empty());
        for invalid in [
            vec![0; 7],
            wire(0, b"file"),
            wire(3, b"file"),
            wire(1, b""),
            wire(1, &[b'a'; 256]),
            wire(1, b"a/b"),
            wire(1, b".."),
            wire(1, &[0xff]),
            wire(1, b"a\0"),
            wire(1, "\u{85}".as_bytes()),
            [1u32.to_le_bytes(), 5u32.to_le_bytes()].concat(),
            wire(1, b"x").repeat(4097),
        ] {
            assert!(decode_directory_entries(&invalid).is_err());
        }
    }
    #[test]
    fn malformed_host_replies_are_rejected_before_copying_or_allocating_payloads() {
        for (status, len) in [(0i32, MAX as u32 + 1), (1, 0), (-9, 0), (-4, 1)] {
            let (local, mut remote) = UnixStream::pair().unwrap();
            let worker = std::thread::spawn(move || {
                let mut header = [0; 16];
                remote.read_exact(&mut header).unwrap();
                remote.write_all(&status.to_le_bytes()).unwrap();
                remote.write_all(&len.to_le_bytes()).unwrap();
            });
            let mut client = Pipe {
                input: file(local.try_clone().unwrap()),
                output: file(local),
            };
            assert!(client.call(0, &[], 4).is_err());
            worker.join().unwrap();
        }
    }
    #[test]
    fn concurrent_callers_are_serialized_and_broken_transport_stays_revoked() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let (local, mut remote) = UnixStream::pair().unwrap();
        connect(file(local.try_clone().unwrap()), file(local)).unwrap();
        let worker = std::thread::spawn(move || {
            for _ in 0..32 {
                let mut header = [0; 16];
                remote.read_exact(&mut header).unwrap();
                assert_eq!(&header[..4], b"GPH1");
                let len = u32::from_le_bytes(header[8..12].try_into().unwrap());
                assert_eq!(len, 4);
                let mut payload = [0; 4];
                remote.read_exact(&mut payload).unwrap();
                remote.write_all(&0i32.to_le_bytes()).unwrap();
                remote.write_all(&4u32.to_le_bytes()).unwrap();
                remote.write_all(&payload).unwrap();
            }
            let mut header = [0; 16];
            remote.read_exact(&mut header).unwrap();
            remote.write_all(&0i32.to_le_bytes()).unwrap();
            remote.write_all(&u32::MAX.to_le_bytes()).unwrap();
        });
        let callers: Vec<_> = (0..32u32)
            .map(|n| {
                std::thread::spawn(move || {
                    let mut out = [0; 4];
                    assert_eq!(call(99, &n.to_le_bytes(), &mut out), Ok(4));
                    assert_eq!(out, n.to_le_bytes());
                })
            })
            .collect();
        for c in callers {
            c.join().unwrap();
        }
        assert_eq!(call(0, &[], &mut [0; 4]), Err(-3));
        assert_eq!(call(0, &[], &mut [0; 4]), Err(-4));
        worker.join().unwrap();
        disconnect();
        // Verify the advanced binding against the documented wire offsets,
        // including an owned sampler after the fixed 80-byte draw record.
        let (local, mut remote) = UnixStream::pair().unwrap();
        connect(file(local.try_clone().unwrap()), file(local)).unwrap();
        let worker = std::thread::spawn(move || {
            let mut header = [0; 16];
            remote.read_exact(&mut header).unwrap();
            assert_eq!(u32::from_le_bytes(header[4..8].try_into().unwrap()), 123);
            assert_eq!(u32::from_le_bytes(header[8..12].try_into().unwrap()), 132);
            let mut bytes = [0; 132];
            remote.read_exact(&mut bytes).unwrap();
            assert_eq!(u64::from_le_bytes(bytes[..8].try_into().unwrap()), 7);
            assert_eq!(u64::from_le_bytes(bytes[8..16].try_into().unwrap()), 9);
            assert_eq!(u32::from_le_bytes(bytes[28..32].try_into().unwrap()), 1);
            assert_eq!(u32::from_le_bytes(bytes[32..36].try_into().unwrap()), 3);
            assert_eq!(f32::from_le_bytes(bytes[36..40].try_into().unwrap()), 0.25);
            assert_eq!(u32::from_le_bytes(bytes[52..56].try_into().unwrap()), 17);
            assert_eq!(u64::from_le_bytes(bytes[56..64].try_into().unwrap()), 4);
            assert_eq!(u32::from_le_bytes(bytes[108..112].try_into().unwrap()), 1);
            assert_eq!(u64::from_le_bytes(bytes[112..120].try_into().unwrap()), 11);
            assert_eq!(
                u32::from_le_bytes(bytes[120..124].try_into().unwrap()),
                0x80000000
            );
            assert_eq!(u64::from_le_bytes(bytes[124..132].try_into().unwrap()), 13);
            remote.write_all(&[0; 8]).unwrap();
            remote.read_exact(&mut header).unwrap();
            assert_eq!(u32::from_le_bytes(header[8..12].try_into().unwrap()), 140);
            let mut variant = [0; 140];
            remote.read_exact(&mut variant).unwrap();
            assert_eq!(
                u32::from_le_bytes(variant[32..36].try_into().unwrap()),
                u32::MAX
            );
            assert_eq!(u64::from_le_bytes(variant[36..44].try_into().unwrap()), 29);
            assert_eq!(
                f32::from_le_bytes(variant[44..48].try_into().unwrap()),
                0.25
            );
            assert_eq!(u32::from_le_bytes(variant[60..64].try_into().unwrap()), 17);
            assert_eq!(
                u64::from_le_bytes(variant[132..140].try_into().unwrap()),
                13
            );
            remote.write_all(&[0; 8]).unwrap();
        });
        let textures = [TextureBinding {
            texture: 11,
            sampler: 0,
        }];
        let draw = IndexedDraw {
            pipeline: 3,
            vertex: 4,
            index: 5,
            uniform: 6,
            first_index: 0,
            index_count: 3,
            base_vertex: 0,
            scissor: [0, 0, 16, 16],
            textures: &textures,
        };
        let samplers = [13];
        let state = DrawState {
            pipeline_variant: 0,
            blend_constant: [0.25, 0.5, 0.75, 1.],
            stencil_reference: 17,
            samplers: &samplers,
        };
        target_pass_state(7, 3, 0, 1., &[draw], &[state], Some(9)).unwrap();
        target_pass_state(
            7,
            3,
            0,
            1.,
            &[draw],
            &[DrawState {
                pipeline_variant: 29,
                ..state
            }],
            Some(9),
        )
        .unwrap();
        worker.join().unwrap();
        disconnect();
    }
    #[test]
    fn committed_durability_error_is_a_valid_reply_not_a_transport_failure() {
        let (local, mut remote) = UnixStream::pair().unwrap();
        let worker = std::thread::spawn(move || {
            let mut header = [0; 16];
            remote.read_exact(&mut header).unwrap();
            remote.write_all(&(-6i32).to_le_bytes()).unwrap();
            remote.write_all(&0u32.to_le_bytes()).unwrap();
        });
        let mut client = Pipe {
            input: file(local.try_clone().unwrap()),
            output: file(local),
        };
        assert_eq!(client.call(14, &[], 0).unwrap(), Err(-6));
        worker.join().unwrap();
    }
}

#[cfg(test)]
mod local_clock_decode_tests {
    use super::*;
    fn state(counter: u64, frequency: u64, generation: u64) -> Vec<u8> {
        [
            counter.to_le_bytes(),
            frequency.to_le_bytes(),
            123u64.to_le_bytes(),
            generation.to_le_bytes(),
        ]
        .concat()
    }
    #[test]
    fn local_clock_state_is_exact_unaligned_and_fixed_width() {
        let value = state(500, 1000, 7);
        let mut padded = vec![0xff];
        padded.extend(&value);
        let decoded = local_clock_state_decode(&padded[1..]).unwrap();
        assert_eq!(decoded.sample.counter, 500);
        assert_eq!(decoded.sample.frequency, 1000);
        assert_eq!(decoded.sample.uptime_ms, 123);
        assert_eq!(decoded.generation, 7);
        for length in 0..32 {
            assert_eq!(local_clock_state_decode(&value[..length]), Err(-3));
        }
        assert_eq!(
            local_clock_state_decode(&[value.clone(), vec![0]].concat()),
            Err(-3)
        );
        for value in [
            state(u64::MAX, 1000, 0),
            state(0, 0, 0),
            state(0, u64::MAX, 0),
        ] {
            assert_eq!(local_clock_state_decode(&value), Err(-3));
        }
    }
    #[test]
    fn vsync_helpers_use_exact_tick_window_control_wire_layout() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let calls = [
            (9u32, 0u32, vec![1u8, 0, 0, 0]),
            (9, 1, vec![1, 0, 0, 0]),
            (9, 0, vec![1, 0, 0, 0]),
            (9, 1, vec![0, 0, 0, 0]),
            (9, 0, vec![1, 0, 0, 0]),
            (9, 1, vec![2, 0, 0, 0]),
            (9, 0, vec![0, 0, 0, 0]),
            (9, 0, vec![2, 0, 0, 0]),
            (10, 0, vec![1, 0, 0, 0]),
            (10, 1, vec![0, 0, 0, 0]),
            (10, 1, vec![5, 0, 0, 0]),
        ];
        let count = calls.len();
        let index = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = index.clone();
        connect_local(move |operation, request, capacity| {
            let at = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (expected_operation, expected_value, reply) = &calls[at];
            assert_eq!(operation, 71);
            assert_eq!(
                request,
                [
                    expected_operation.to_le_bytes(),
                    expected_value.to_le_bytes()
                ]
                .concat()
            );
            assert_eq!(capacity, 4);
            Ok(reply.clone())
        })
        .unwrap();
        assert_eq!(window_vsync_preference(), Some(true));
        assert_eq!(window_vsync_preference(), Some(false));
        assert_eq!(window_vsync_preference(), None);
        assert_eq!(window_vsync_preference(), None);
        assert_eq!(window_vsync_preference(), None);
        assert!(window_set_vsync(false));
        assert!(!window_set_vsync(true));
        assert!(!window_set_vsync(true));
        disconnect();
        assert_eq!(index.load(std::sync::atomic::Ordering::SeqCst), count);
    }

    #[test]
    fn presentation_mode_helpers_use_exact_window_control_operations() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let calls = [
            (11u32, 0u32, vec![1, 0, 0, 0]),
            (11, 1, vec![0, 0, 0, 0]),
            (11, 2, vec![1, 0, 0, 0]),
            (11, 0, vec![0, 0, 0, 0]),
            (12, 1, vec![1, 0, 0, 0]),
            (12, 2, vec![0, 0, 0, 0]),
        ];
        let count = calls.len();
        let index = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = index.clone();
        connect_local(move |operation, request, capacity| {
            let at = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (expected_operation, expected_value, reply) = &calls[at];
            assert_eq!(operation, 71);
            assert_eq!(
                request,
                [
                    expected_operation.to_le_bytes(),
                    expected_value.to_le_bytes()
                ]
                .concat()
            );
            assert_eq!(capacity, 4);
            Ok(reply.clone())
        })
        .unwrap();
        assert_eq!(window_presentation_mode(), Some(PresentationMode::Adaptive));
        assert_eq!(window_presentation_mode(), None);
        assert!(window_set_presentation_mode(PresentationMode::Adaptive));
        assert!(!window_set_presentation_mode(PresentationMode::Uncapped));
        disconnect();
        assert_eq!(index.load(std::sync::atomic::Ordering::SeqCst), count);
    }

    #[test]
    fn host_font_and_vi_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connect_local(|operation, request, capacity| match operation {
            58 => {
                assert_eq!(request, 0u32.to_le_bytes());
                assert_eq!(capacity, 16);
                Ok([
                    16_683_350u64.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    2u32.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            57 => {
                assert_eq!(
                    request,
                    [
                        1u32.to_le_bytes().as_slice(),
                        20u32.to_le_bytes().as_slice(),
                        30u32.to_le_bytes().as_slice(),
                        9u64.to_le_bytes().as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            75 => {
                assert_eq!(
                    request,
                    [
                        0u32.to_le_bytes(),
                        u32::from(b'A').to_le_bytes(),
                        1u32.to_le_bytes(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 12 + 5 * 7 * 4);
                Ok([
                    5u32.to_le_bytes().as_slice(),
                    7u32.to_le_bytes().as_slice(),
                    6u32.to_le_bytes().as_slice(),
                    vec![0xffu8; 5 * 7 * 4].as_slice(),
                ]
                .concat())
            }
            _ => Err(-5),
        })
        .unwrap();
        let cadence = select_vi_cadence(0).unwrap();
        assert_eq!(cadence.period_ns, 16_683_350);
        assert_eq!(cadence.fields_per_frame, 2);
        let dac = dac_timing(cadence);
        assert_eq!(dac.sample_rate, 32_028);
        assert_eq!(dac.block_samples, 560);
        assert_eq!(dac.callback_blocks, 1);
        assert_eq!(rumble_frame(1, 20, 30, 9), Ok(()));
        assert_eq!(rumble_frame(4, 20, 30, 9), Err(-1));
        let glyph = font_glyph(0, u32::from(b'A'), 1).unwrap();
        assert_eq!((glyph.width, glyph.height, glyph.advance), (5, 7, 6));
        assert_eq!(glyph.rgba, vec![0xff; 5 * 7 * 4]);
        assert_eq!(font_glyph(1, u32::from(b'A'), 1), Err(-1));
        disconnect();
    }

    #[test]
    fn j3d_and_thp_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut canonical = [0u32; 48];
        canonical[10] = 1;
        let canonical_bytes: Vec<u8> = canonical
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        connect_local(move |operation, request, capacity| match operation {
            156 => {
                assert_eq!(request.len(), 196);
                assert_eq!(u32::from_le_bytes(request[..4].try_into().unwrap()), 3);
                assert_eq!(&request[4..], canonical_bytes.as_slice());
                assert_eq!(capacity, 32);
                Ok(vec![0x11; 32])
            }
            157 => {
                assert_eq!(request, vec![0x11; 32]);
                assert_eq!(capacity, 192);
                Ok(canonical_bytes.clone())
            }
            158 => {
                assert_eq!(
                    request,
                    [
                        0u32.to_le_bytes().as_slice(),
                        100u64.to_le_bytes().as_slice(),
                        2u64.to_le_bytes().as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 24);
                Ok([
                    2u64.to_le_bytes().as_slice(),
                    (100 + 2 * 16_683_350u64).to_le_bytes().as_slice(),
                    1u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            159 => {
                assert_eq!(
                    request,
                    [
                        2u32.to_le_bytes().as_slice(),
                        2u32.to_le_bytes().as_slice(),
                        [16u8; 4].as_slice(),
                        [128u8].as_slice(),
                        [128u8].as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 16);
                Ok(vec![0; 16])
            }
            _ => Err(-5),
        })
        .unwrap();
        assert_eq!(j3d_state_identity(3, &canonical), Ok([0x11; 32]));
        assert_eq!(j3d_state(&[0x11; 32]), Ok(canonical));
        let plan = thp_frame_plan(0, 100, 2).unwrap();
        assert_eq!(plan.vi_deadline_ns, 100 + 2 * 16_683_350);
        assert_eq!(plan.dac_callbacks, 1);
        assert_eq!(
            thp_display_rgba(2, 2, &[16; 4], &[128], &[128]),
            Ok(vec![0; 16])
        );
        assert_eq!(thp_display_rgba(3, 2, &[16; 6], &[128], &[128]), Err(-1));
        disconnect();
    }

    #[test]
    fn local_clock_wait_replies_cannot_fabricate_expiry_or_wakeup() {
        let deadline = [state(500, 1000, 7), 0u32.to_le_bytes().to_vec()].concat();
        assert_eq!(
            local_clock_wait_decode(&deadline, 400, 1000, 7)
                .unwrap()
                .reason,
            0
        );
        let wake = [state(500, 1000, 8), 1u32.to_le_bytes().to_vec()].concat();
        assert_eq!(
            local_clock_wait_decode(&wake, 600, 1000, 7).unwrap().reason,
            1
        );
        for length in 0..36 {
            assert_eq!(
                local_clock_wait_decode(&deadline[..length], 400, 1000, 7),
                Err(-3)
            );
        }
        assert_eq!(
            local_clock_wait_decode(&[deadline, vec![0]].concat(), 400, 1000, 7),
            Err(-3)
        );
        for (counter, frequency, generation, reason) in [
            (399, 1000, 7, 0u32),
            (500, 999, 7, 0),
            (500, 1000, 6, 1),
            (500, 1000, 8, 0),
            (500, 1000, 7, 1),
            (500, 1000, 7, 2),
        ] {
            let value = [
                state(counter, frequency, generation),
                reason.to_le_bytes().to_vec(),
            ]
            .concat();
            assert_eq!(local_clock_wait_decode(&value, 400, 1000, 7), Err(-3));
        }
    }
}

#[cfg(test)]
mod presentation_audio_raster_wire_tests {
    use super::*;

    #[test]
    fn presentation_and_rumble_stop_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connect_local(|operation, request, capacity| match operation {
            160 => {
                assert_eq!(
                    request,
                    [0u32, 3, 560, 3]
                        .into_iter()
                        .flat_map(u32::to_le_bytes)
                        .collect::<Vec<_>>()
                );
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            161 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 32);
                Ok([
                    0u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    4u64.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    8u64.to_le_bytes().as_slice(),
                    2u32.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            162 => {
                assert_eq!(request, 100u64.to_le_bytes());
                assert_eq!(capacity, 16);
                Ok([100u64, 3].into_iter().flat_map(u64::to_le_bytes).collect())
            }
            163 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 24 * 256);
                Ok([
                    2u32.to_le_bytes().as_slice(),
                    3u32.to_le_bytes().as_slice(),
                    560u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    7u64.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            164 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            165 => {
                assert_eq!(
                    request,
                    [2u32.to_le_bytes().as_slice(), 9u64.to_le_bytes().as_slice()].concat()
                );
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            _ => unreachable!(),
        })
        .unwrap();
        present_configure(0, 3, 560, 3).unwrap();
        assert_eq!(
            present_query().unwrap(),
            PresentationState {
                standard: 0,
                video_type: 0,
                field: 4,
                parity: 0,
                now_ns: 8,
                pending: 2,
            }
        );
        assert_eq!(present_advance(100).unwrap(), (100, 3));
        assert_eq!(
            present_events().unwrap(),
            vec![PresentationEvent {
                kind: 2,
                priority: 3,
                samples: 560,
                field: 7,
            }]
        );
        present_clear().unwrap();
        rumble_stop(2, 9).unwrap();
        disconnect();
    }

    #[test]
    fn jaudio_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connect_local(|operation, request, capacity| match operation {
            166 => {
                assert_eq!(
                    request,
                    [5u32, 0, 100, -20i32 as u32, 120, 96, 64]
                        .into_iter()
                        .flat_map(u32::to_le_bytes)
                        .collect::<Vec<_>>()
                );
                assert_eq!(capacity, 4);
                Ok(3u32.to_le_bytes().to_vec())
            }
            167 => {
                assert_eq!(request, u32::MAX.to_le_bytes());
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            171 => {
                assert_eq!(request, 44u64.to_le_bytes());
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            173 => {
                assert_eq!(
                    request,
                    [1u32, 7]
                        .into_iter()
                        .flat_map(u32::to_le_bytes)
                        .collect::<Vec<_>>()
                );
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            174 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 24 * 256);
                Ok([
                    5u32.to_le_bytes().as_slice(),
                    2u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    44u64.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            _ => unreachable!(),
        })
        .unwrap();
        assert_eq!(jaudio_allocate(5, 0, 100, -20, 120, 96, 64).unwrap(), 3);
        jaudio_stop(u32::MAX).unwrap();
        jaudio_advance(44).unwrap();
        jaudio_disc_stream(true, 7).unwrap();
        assert_eq!(
            jaudio_events().unwrap(),
            vec![JAudioEvent {
                kind: 5,
                channel: 2,
                value: 0,
                tick: 44,
            }]
        );
        disconnect();
    }

    #[test]
    fn j3d_profile_and_raster_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let identity = [7u8; 32];
        connect_local(move |operation, request, capacity| match operation {
            176 => {
                assert_eq!(request, identity);
                assert_eq!(capacity, 32);
                Ok([9u8; 32].to_vec())
            }
            175 => {
                assert_eq!(&request[..32], &identity);
                assert_eq!(u32::from_le_bytes(request[32..36].try_into().unwrap()), 1);
                assert_eq!(u32::from_le_bytes(request[36..40].try_into().unwrap()), 1);
                let triangles = u32::from_le_bytes(request[40..44].try_into().unwrap());
                assert_eq!(u32::from_le_bytes(request[44..48].try_into().unwrap()), 0);
                match triangles {
                    0 => assert_eq!(request.len(), 52),
                    1 => assert_eq!(request.len(), 52 + 3 * 40),
                    _ => unreachable!(),
                }
                assert_eq!(capacity, 4);
                Ok(vec![if triangles == 0 { 12 } else { 11 }; 4])
            }
            _ => unreachable!(),
        })
        .unwrap();
        assert_eq!(j3d_profile(&identity).unwrap(), [9u8; 32]);
        let vertex = J3DVertex {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            u: 0.0,
            v: 0.0,
            lod: 0.0,
            ndl: 0.0,
            fog: 0.0,
            color: 0,
            nbt: 0,
        };
        assert_eq!(
            j3d_raster(&identity, 1, 1, 0, &[[vertex; 3]], &[]).unwrap(),
            vec![11; 4]
        );
        assert_eq!(
            j3d_raster(&identity, 1, 1, 0, &[], &[]).unwrap(),
            vec![12; 4]
        );
        disconnect();
    }
}

#[cfg(test)]
mod v2_callback_thp_font_wire_tests {
    use super::*;

    fn le_words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn le_i16(samples: &[i16]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| (*sample as u16).to_le_bytes())
            .collect()
    }

    fn callback_record(
        kind: u32,
        logical_id: u32,
        seq: u64,
        host_ns: u64,
        field_or_sample: u64,
        value0: u32,
        value1: u32,
    ) -> Vec<u8> {
        [
            kind.to_le_bytes().as_slice(),
            logical_id.to_le_bytes().as_slice(),
            seq.to_le_bytes().as_slice(),
            host_ns.to_le_bytes().as_slice(),
            field_or_sample.to_le_bytes().as_slice(),
            value0.to_le_bytes().as_slice(),
            value1.to_le_bytes().as_slice(),
        ]
        .concat()
    }

    #[test]
    fn j3d_v2_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state: Vec<u32> = (0..J3D_STATE_V2_WORDS as u32)
            .map(|index| index.wrapping_mul(0x0102_0304))
            .collect();
        let words: [u32; J3D_STATE_V2_WORDS] = state.clone().try_into().unwrap();
        let reply_state = state.clone();
        let identity = [0x11u8; 32];
        let material = 0x0102_0304_0506_0708u64;
        let framebuffer = 0x1112_1314_1516_1718u64;
        let depth_bits = 0.5f32.to_bits();
        connect_local(move |operation, request, capacity| match operation {
            177 => {
                let mut expected = le_words(&[3u32, 2u32]);
                expected.extend_from_slice(&le_words(&reply_state));
                assert_eq!(request, expected);
                assert_eq!(request.len(), 8 + J3D_STATE_V2_BYTES);
                assert_eq!(capacity, 32);
                Ok(identity.to_vec())
            }
            178 => {
                assert_eq!(request, identity);
                assert_eq!(capacity, 8);
                Ok(material.to_le_bytes().to_vec())
            }
            179 => {
                assert_eq!(request, material.to_le_bytes());
                assert_eq!(capacity, (32 + J3D_STATE_V2_BYTES) as u32);
                Ok([identity.as_slice(), le_words(&reply_state).as_slice()].concat())
            }
            180 => {
                assert_eq!(request, material.to_le_bytes());
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            181 => {
                assert_eq!(request, le_words(&[2u32, 3, 1]));
                assert_eq!(capacity, 8);
                Ok(framebuffer.to_le_bytes().to_vec())
            }
            182 => {
                assert_eq!(
                    request,
                    [
                        framebuffer.to_le_bytes().as_slice(),
                        7u32.to_le_bytes().as_slice(),
                        0x1020_3040u32.to_le_bytes().as_slice(),
                        depth_bits.to_le_bytes().as_slice(),
                        5u32.to_le_bytes().as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            184 => {
                assert_eq!(request, material.to_le_bytes());
                assert_eq!(capacity, 32);
                Ok([0x44u8; 32].to_vec())
            }
            _ => unreachable!(),
        })
        .unwrap();
        assert_eq!(j3d_material_identity_v2(3, &words).unwrap(), identity);
        assert_eq!(j3d_material_create(&identity).unwrap(), material);
        let recalled = j3d_material_recall(material).unwrap();
        assert_eq!(recalled.identity, identity);
        assert_eq!(recalled.state, state);
        j3d_material_release(material).unwrap();
        assert_eq!(j3d_framebuffer_create(2, 3, 1).unwrap(), framebuffer);
        j3d_framebuffer_clear(framebuffer, 7, 0x1020_3040, 0.5, 5).unwrap();
        assert_eq!(j3d_profile_v2(material).unwrap(), [0x44u8; 32]);
        disconnect();
    }

    #[test]
    fn j3d_raster_v2_helper_uses_exact_wire_layout_and_mask_order() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let material = 0x0102_0304_0506_0708u64;
        let framebuffer = 0x1112_1314_1516_1718u64;
        let vertex = J3DVertexV2 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
            w: 4.0,
            u: 5.0,
            v: 6.0,
            lod: 7.0,
            ndl: 8.0,
            fog: 9.0,
            color: 0x0a0b_0c0d,
            nbt: 0x0e0f_1011,
        };
        let texture = J3DTextureV2 {
            base: core::array::from_fn(|index| index as u8),
            mip1: core::array::from_fn(|index| 16 + index as u8),
            mip2: [33, 34, 35, 36],
            tlut_format: 1,
            tlut: vec![0xa5; 512],
        };
        let mut expected = [
            material.to_le_bytes().as_slice(),
            framebuffer.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            7u32.to_le_bytes().as_slice(),
        ]
        .concat();
        for current in [vertex; 3] {
            expected.extend_from_slice(&le_words(&[
                current.x.to_bits(),
                current.y.to_bits(),
                current.z.to_bits(),
                current.w.to_bits(),
                current.u.to_bits(),
                current.v.to_bits(),
                current.lod.to_bits(),
                current.ndl.to_bits(),
                current.fog.to_bits(),
                current.color,
                current.nbt,
            ]));
        }
        expected.extend_from_slice(&texture.base);
        expected.extend_from_slice(&texture.mip1);
        expected.extend_from_slice(&texture.mip2);
        expected.extend_from_slice(&texture.tlut_format.to_le_bytes());
        expected.extend_from_slice(&512u32.to_le_bytes());
        expected.extend_from_slice(&texture.tlut);
        let reply = [
            [1, 2, 3, 4].as_slice(),
            [5, 6, 7, 8].as_slice(),
            [9].as_slice(),
        ]
        .concat();
        let expected_copy = expected.clone();
        let reply_copy = reply.clone();
        connect_local(move |operation, request, capacity| {
            assert_eq!(operation, 183);
            assert_eq!(request, expected_copy);
            assert_eq!(capacity, 9);
            Ok(reply_copy.clone())
        })
        .unwrap();
        let decoded =
            j3d_raster_v2(material, framebuffer, &[[vertex; 3]], &[texture], 7, 9).unwrap();
        assert_eq!(decoded.rgba, vec![1, 2, 3, 4]);
        assert_eq!(decoded.depth, vec![5, 6, 7, 8]);
        assert_eq!(decoded.stencil, vec![9]);
        disconnect();
    }

    #[test]
    fn j3d_raster_v2_zero_mask_uses_empty_exact_reply() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        connect_local(|operation, request, capacity| {
            assert_eq!(operation, 183);
            assert_eq!(request.len(), 28);
            assert_eq!(
                request,
                [
                    5u64.to_le_bytes().as_slice(),
                    6u64.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                ]
                .concat()
            );
            assert_eq!(capacity, 0);
            Ok(Vec::new())
        })
        .unwrap();
        assert_eq!(
            j3d_raster_v2(5, 6, &[], &[], 0, 0).unwrap(),
            J3DRasterV2Reply::default()
        );
        disconnect();
    }

    #[test]
    fn callback_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let first = callback_record(1, 11, 1, 100, 2, 3, 4);
        let second = callback_record(4, 44, 2, 200, 5, 6, 7);
        let drain = [first.clone(), second.clone()].concat();
        let pcm = [
            7u64.to_le_bytes().as_slice(),
            48_000u32.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            le_i16(&[-1, 2, 3, 4]).as_slice(),
        ]
        .concat();
        let pcm_copy = pcm.clone();
        let drain_copy = drain.clone();
        connect_local(move |operation, request, capacity| match operation {
            185 => {
                assert_eq!(request, le_words(&[4u32, 9]));
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            186 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 16);
                Ok(le_words(&[0x1eu32, 0x06, MAX_DAC_FRAMES, 1]))
            }
            187 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 32);
                Ok([
                    4u64.to_le_bytes().as_slice(),
                    1u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                    16683350u64.to_le_bytes().as_slice(),
                    2u32.to_le_bytes().as_slice(),
                    0u32.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            188 => {
                assert!(request.is_empty());
                assert_eq!(capacity, 32);
                Ok([
                    48_000u32.to_le_bytes().as_slice(),
                    32_028u32.to_le_bytes().as_slice(),
                    2u32.to_le_bytes().as_slice(),
                    1u32.to_le_bytes().as_slice(),
                    99u64.to_le_bytes().as_slice(),
                    198u64.to_le_bytes().as_slice(),
                ]
                .concat())
            }
            189 => {
                assert_eq!(request, le_words(&[3u32, 120]));
                assert_eq!(capacity, 120);
                Ok(drain_copy.clone())
            }
            190 => {
                assert_eq!(request, le_words(&[7u32, 2, 36]));
                assert_eq!(capacity, 36);
                Ok(pcm_copy.clone())
            }
            _ => unreachable!(),
        })
        .unwrap();
        callback_register(4, 9).unwrap();
        assert_eq!(
            callback_capabilities().unwrap(),
            CallbackCapabilities {
                supported_mask: 0x1e,
                active_mask: 0x06,
                max_dac_frames: MAX_DAC_FRAMES,
                flags: 1,
            }
        );
        assert_eq!(
            host_vi_state().unwrap(),
            HostViState {
                present_field: 4,
                parity: 1,
                standard: 0,
                present_ns: 16683350,
                source_flags: 2,
                reserved: 0,
            }
        );
        assert_eq!(
            host_ai_state().unwrap(),
            HostAiState {
                output_rate_hz: 48_000,
                dac_rate_hz: 32_028,
                running_streams: 2,
                flags: 1,
                mixed_frames: 99,
                consumed_samples: 198,
            }
        );
        assert_eq!(
            callback_drain(3, 120).unwrap(),
            vec![
                CallbackRecord {
                    kind: 1,
                    logical_id: 11,
                    seq: 1,
                    host_ns: 100,
                    field_or_sample: 2,
                    value0: 3,
                    value1: 4,
                },
                CallbackRecord {
                    kind: 4,
                    logical_id: 44,
                    seq: 2,
                    host_ns: 200,
                    field_or_sample: 5,
                    value0: 6,
                    value1: 7,
                },
            ]
        );
        assert_eq!(
            callback_pcm_read(7, 2, 36).unwrap(),
            PcmRead {
                seq: 7,
                sample_rate_hz: 48_000,
                channels: 2,
                frames: 2,
                flags: 1,
                samples: vec![-1, 2, 3, 4],
            }
        );
        assert_eq!(drain.len(), 80);
        disconnect();
    }

    #[test]
    fn thp_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let grant = 0x1122_3344_5566_7788u64;
        let stream = 0x99aa_bbcc_ddee_ff00u64;
        let name = b"clip.thp";
        let mut create = [
            grant.to_le_bytes().as_slice(),
            100u64.to_le_bytes().as_slice(),
            4096u64.to_le_bytes().as_slice(),
            512u32.to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            (name.len() as u32).to_le_bytes().as_slice(),
        ]
        .concat();
        create.extend_from_slice(name);
        let chunk = [
            11u64.to_le_bytes().as_slice(),
            22u64.to_le_bytes().as_slice(),
            8u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            33u64.to_le_bytes().as_slice(),
            44u64.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            [0xa1u8, 0xa2, 0xa3, 0xa4, 0xb1, 0xb2, 0xb3, 0xb4].as_slice(),
        ]
        .concat();
        let status = [
            stream.to_le_bytes().as_slice(),
            4096u64.to_le_bytes().as_slice(),
            512u64.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            6u32.to_le_bytes().as_slice(),
            33u64.to_le_bytes().as_slice(),
            44u64.to_le_bytes().as_slice(),
        ]
        .concat();
        let create_copy = create.clone();
        let chunk_copy = chunk.clone();
        let status_copy = status.clone();
        connect_local(move |operation, request, capacity| match operation {
            191 => {
                assert_eq!(request, create_copy);
                assert_eq!(capacity, 8);
                Ok(stream.to_le_bytes().to_vec())
            }
            192 => {
                assert_eq!(
                    request,
                    [
                        stream.to_le_bytes().as_slice(),
                        8u32.to_le_bytes().as_slice(),
                        52u32.to_le_bytes().as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(request.len(), 16);
                assert_eq!(capacity, 52);
                Ok(chunk_copy.clone())
            }
            193 => {
                assert_eq!(request, stream.to_le_bytes());
                assert_eq!(capacity, 48);
                Ok(status_copy.clone())
            }
            194 => {
                assert_eq!(request, stream.to_le_bytes());
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            _ => unreachable!(),
        })
        .unwrap();
        assert_eq!(
            thp_read_stream_create(grant, 100, 4096, 512, 3, "clip.thp").unwrap(),
            stream
        );
        assert_eq!(
            thp_read_chunk(stream, 8, 52).unwrap(),
            ThpChunk {
                seq: 11,
                offset: 22,
                bytes: vec![0xa1, 0xa2, 0xa3, 0xa4, 0xb1, 0xb2, 0xb3, 0xb4],
                flags: 1,
                field: 33,
                dac_sample: 44,
            }
        );
        assert_eq!(
            thp_read_status(stream).unwrap(),
            ThpReadStatus {
                stream,
                total: 4096,
                consumed: 512,
                queued: 2,
                flags: 6,
                field: 33,
                dac_sample: 44,
            }
        );
        thp_read_release(stream).unwrap();
        assert_eq!(chunk.len(), 52);
        disconnect();
    }

    #[test]
    fn font_helpers_use_exact_wire_layouts() {
        let _exclusive = TEST_BINDING_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let font = 0x0123_4567_89ab_cdefu64;
        let glyph = FontGlyphRecord {
            codepoint: 65,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            advance: 6,
            bearing_x: -1,
            bearing_y: 2,
        };
        let kern = FontKernRecord {
            first: 65,
            second: 66,
            offset: -3,
        };
        let rgba = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let atlas = FontAtlas {
            width: 2,
            height: 1,
            flags: 0,
            reserved: 0,
            rgba: &rgba,
            glyphs: &[glyph],
            kerns: &[kern],
        };
        let expected = [
            2u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            rgba.as_slice(),
            le_words(&[
                glyph.codepoint,
                glyph.x,
                glyph.y,
                glyph.w,
                glyph.h,
                glyph.advance,
                glyph.bearing_x as u32,
                glyph.bearing_y as u32,
            ])
            .as_slice(),
            le_words(&[kern.first, kern.second, kern.offset as u32]).as_slice(),
        ]
        .concat();
        let glyph_reply = [
            1u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            6u32.to_le_bytes().as_slice(),
            (-2i32 as u32).to_le_bytes().as_slice(),
            3u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            [9u8, 10, 11, 12].as_slice(),
        ]
        .concat();
        let expected_copy = expected.clone();
        let glyph_reply_copy = glyph_reply.clone();
        connect_local(move |operation, request, capacity| match operation {
            195 => {
                assert_eq!(request, expected_copy);
                assert_eq!(capacity, 8);
                Ok(font.to_le_bytes().to_vec())
            }
            196 => {
                assert_eq!(
                    request,
                    [
                        font.to_le_bytes().as_slice(),
                        65u32.to_le_bytes().as_slice(),
                        2u32.to_le_bytes().as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 28);
                Ok(glyph_reply_copy.clone())
            }
            197 => {
                assert_eq!(
                    request,
                    [
                        font.to_le_bytes().as_slice(),
                        2u32.to_le_bytes().as_slice(),
                        1u32.to_le_bytes().as_slice(),
                        65u32.to_le_bytes().as_slice(),
                        66u32.to_le_bytes().as_slice(),
                    ]
                    .concat()
                );
                assert_eq!(capacity, 16);
                Ok(le_words(&[12u32, 2, 0, 0]))
            }
            198 => {
                assert_eq!(request, font.to_le_bytes());
                assert_eq!(capacity, 0);
                Ok(Vec::new())
            }
            _ => unreachable!(),
        })
        .unwrap();
        assert_eq!(font_atlas_create(&atlas).unwrap(), font);
        assert_eq!(
            font_atlas_glyph(font, 65, 2, 28).unwrap(),
            FontAtlasGlyph {
                width: 1,
                height: 1,
                advance: 6,
                bearing_x: -2,
                bearing_y: 3,
                reserved: 0,
                rgba: vec![9, 10, 11, 12],
            }
        );
        assert_eq!(
            font_atlas_measure(font, &[65, 66], 1).unwrap(),
            FontMeasure {
                advance: 12,
                glyph_count: 2,
                reserved0: 0,
                reserved1: 0,
            }
        );
        font_atlas_release(font).unwrap();
        disconnect();
    }

    #[test]
    fn j3d_v2_decode_helpers_reject_bad_reply_shapes() {
        assert_eq!(j3d_material_recall_decode(&[0u8; 935]), Err(-3));
        assert_eq!(j3d_raster_v2_reply_shape(0, 1), Err(-1));
        assert_eq!(j3d_raster_v2_reply_shape(8, 0), Err(-1));
        assert_eq!(j3d_raster_v2_reply_shape(1, 5), Err(-1));
        assert_eq!(j3d_raster_v2_decode(&[0u8; 5], 1), Err(-1));
    }

    #[test]
    fn callback_decode_helpers_reject_bad_replies() {
        assert_eq!(callback_capabilities_decode(&[0u8; 15]), Err(-3));
        assert_eq!(
            callback_capabilities_decode(&le_words(&[0x1fu32, 0, MAX_DAC_FRAMES, 0])),
            Err(-3)
        );
        assert_eq!(
            callback_capabilities_decode(&le_words(&[0x1eu32, 0x20, MAX_DAC_FRAMES, 0])),
            Err(-3)
        );
        assert_eq!(
            callback_capabilities_decode(&le_words(&[0x1eu32, 0, 0, 0])),
            Err(-3)
        );
        assert_eq!(
            callback_capabilities_decode(&le_words(&[0x1eu32, 0, MAX_DAC_FRAMES, 2])),
            Err(-3)
        );
        let mut vi = [
            4u64.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            16_683_350u64.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
        ]
        .concat();
        assert!(host_vi_state_decode(&vi).is_ok());
        vi.truncate(31);
        assert_eq!(host_vi_state_decode(&vi), Err(-3));
        let vi_reserved = [
            4u64.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            16_683_350u64.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            1u32.to_le_bytes().as_slice(),
        ]
        .concat();
        assert_eq!(host_vi_state_decode(&vi_reserved), Err(-3));
        assert_eq!(host_ai_state_decode(&[0u8; 31]), Err(-3));
        assert_eq!(callback_drain_decode(&[0u8; 39]), Err(-3));
        assert_eq!(
            callback_record_decode(&callback_record(0, 1, 1, 1, 1, 1, 1)),
            Err(-3)
        );
        assert_eq!(
            callback_record_decode(&callback_record(1, 0, 1, 1, 1, 1, 1)),
            Err(-3)
        );
        let pcm = [
            7u64.to_le_bytes().as_slice(),
            48_000u32.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            2u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            le_i16(&[1, 2, 3, 4]).as_slice(),
        ]
        .concat();
        assert_eq!(callback_pcm_read_decode(&pcm[..27], 2), Err(-3));
        assert_eq!(callback_pcm_read_decode(&pcm, 1), Err(-3));
        let mut bad_rate = pcm.clone();
        bad_rate[8..12].copy_from_slice(&7999u32.to_le_bytes());
        assert_eq!(callback_pcm_read_decode(&bad_rate, 2), Err(-3));
        let mut bad_channels = pcm.clone();
        bad_channels[12..16].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(callback_pcm_read_decode(&bad_channels, 2), Err(-3));
        let mut bad_reserved = pcm.clone();
        bad_reserved[24..28].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(callback_pcm_read_decode(&bad_reserved, 2), Err(-3));
        assert_eq!(callback_pcm_read_decode(&pcm[..pcm.len() - 2], 2), Err(-3));
    }

    #[test]
    fn thp_decode_helpers_reject_bad_replies() {
        assert_eq!(thp_chunk_decode(&[0u8; 43], 8), Err(-3));
        let mut chunk = [
            1u64.to_le_bytes().as_slice(),
            2u64.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
            3u64.to_le_bytes().as_slice(),
            4u64.to_le_bytes().as_slice(),
            0u32.to_le_bytes().as_slice(),
        ]
        .concat();
        assert_eq!(thp_chunk_decode(&chunk, 8), Err(-3));
        chunk[16..20].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(thp_chunk_decode(&chunk, 8), Err(-3));
        chunk.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        chunk[16..20].copy_from_slice(&8u32.to_le_bytes());
        chunk[40..44].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(thp_chunk_decode(&chunk, 8), Err(-3));
        chunk[40..44].copy_from_slice(&0u32.to_le_bytes());
        chunk[20..24].copy_from_slice(&8u32.to_le_bytes());
        assert_eq!(thp_chunk_decode(&chunk, 8), Err(-3));
        assert_eq!(thp_status_decode(&[0u8; 47], 9), Err(-3));
        let mut status = [0u8; 48];
        assert_eq!(thp_status_decode(&status, 9), Err(-3));
        status[..8].copy_from_slice(&9u64.to_le_bytes());
        status[28..32].copy_from_slice(&8u32.to_le_bytes());
        assert_eq!(thp_status_decode(&status, 9), Err(-3));
    }

    #[test]
    fn font_decode_helpers_reject_bad_replies_and_atlases() {
        assert_eq!(font_atlas_glyph_decode(&[0u8; 23]), Err(-3));
        let mut glyph = [0u8; 28];
        glyph[20..24].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(font_atlas_glyph_decode(&glyph), Err(-3));
        glyph[20..24].copy_from_slice(&0u32.to_le_bytes());
        glyph[..4].copy_from_slice(&2u32.to_le_bytes());
        glyph[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(font_atlas_glyph_decode(&glyph), Err(-3));
        assert_eq!(font_atlas_measure_decode(&[0u8; 15]), Err(-3));
        let mut measure = [0u8; 16];
        measure[8..12].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(font_atlas_measure_decode(&measure), Err(-3));
        let rgba = [0u8; 8];
        let good = FontAtlas {
            width: 2,
            height: 1,
            flags: 0,
            reserved: 0,
            rgba: &rgba,
            glyphs: &[],
            kerns: &[],
        };
        assert_eq!(font_atlas_create_request(&good).unwrap().len(), 32);
        assert_eq!(
            font_atlas_create_request(&FontAtlas { width: 0, ..good }),
            Err(-1)
        );
        assert_eq!(
            font_atlas_create_request(&FontAtlas {
                rgba: &rgba[..7],
                ..good
            }),
            Err(-1)
        );
        let duplicate = FontGlyphRecord {
            codepoint: 65,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            advance: 1,
            bearing_x: 0,
            bearing_y: 0,
        };
        assert_eq!(
            font_atlas_create_request(&FontAtlas {
                glyphs: &[duplicate, duplicate],
                ..good
            }),
            Err(-1)
        );
        let overlapping = FontGlyphRecord {
            codepoint: 66,
            ..duplicate
        };
        assert_eq!(
            font_atlas_create_request(&FontAtlas {
                glyphs: &[duplicate, overlapping],
                ..good
            }),
            Err(-1)
        );
        let kern = FontKernRecord {
            first: 65,
            second: 66,
            offset: -1,
        };
        assert_eq!(
            font_atlas_create_request(&FontAtlas {
                kerns: &[kern, kern],
                ..good
            }),
            Err(-1)
        );
    }

    #[test]
    fn v2_callback_thp_font_helpers_reject_local_validation_errors() {
        assert!(j3d_framebuffer_create(0, 1, 0).is_err());
        assert!(j3d_framebuffer_create(513, 1, 0).is_err());
        assert!(j3d_framebuffer_create(1, 1, 3).is_err());
        assert!(j3d_framebuffer_clear(1, 8, 0, 0.5, 0).is_err());
        assert!(j3d_framebuffer_clear(1, 1, 0, f32::NAN, 0).is_err());
        assert!(j3d_framebuffer_clear(1, 1, 0, 0.5, 256).is_err());
        let vertex = J3DVertexV2 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
            u: 0.0,
            v: 0.0,
            lod: 0.0,
            ndl: 0.0,
            fog: 0.0,
            color: 0,
            nbt: 0,
        };
        let texture = J3DTextureV2 {
            base: [0; 64],
            mip1: [0; 16],
            mip2: [0; 4],
            tlut_format: 0,
            tlut: vec![],
        };
        assert_eq!(j3d_raster_v2(1, 2, &[], &[], 0, 5), Err(-1));
        assert_eq!(
            j3d_raster_v2(1, 2, &[[J3DVertexV2 { w: 0.0, ..vertex }; 3]], &[], 0, 0),
            Err(-1)
        );
        assert_eq!(
            j3d_raster_v2(
                1,
                2,
                &[[J3DVertexV2 {
                    x: f32::NAN,
                    ..vertex
                }; 3]],
                &[],
                0,
                0
            ),
            Err(-1)
        );
        assert_eq!(
            j3d_raster_v2(
                1,
                2,
                &[],
                &[J3DTextureV2 {
                    tlut: vec![0; 512],
                    ..texture.clone()
                }],
                0,
                0
            ),
            Err(-1)
        );
        assert_eq!(j3d_raster_v2(1, 2, &[[vertex; 3]; 513], &[], 0, 0), Err(-1));
        assert_eq!(j3d_raster_v2(1, 2, &[], &vec![texture; 9], 0, 0), Err(-1));
        assert_eq!(callback_register(0, 1), Err(-1));
        assert_eq!(callback_register(5, 1), Err(-1));
        assert_eq!(callback_register(1, 0), Err(-1));
        assert_eq!(callback_drain(0, 40), Err(-1));
        assert_eq!(callback_drain(1, 39), Err(-1));
        assert_eq!(callback_drain(1, (MAX + 1) as u32), Err(-1));
        assert_eq!(callback_pcm_read(1, 0, 36), Err(-1));
        assert_eq!(callback_pcm_read(1, 561, 2268), Err(-1));
        assert_eq!(callback_pcm_read(1, 2, 35), Err(-1));
        assert_eq!(thp_read_stream_create(1, 0, 1, 0, 2, "a"), Err(-1));
        assert_eq!(thp_read_stream_create(1, 0, 1, 65_537, 2, "a"), Err(-1));
        assert_eq!(thp_read_stream_create(1, 0, 1, 512, 1, "a"), Err(-1));
        assert_eq!(thp_read_stream_create(1, 0, 0, 512, 2, "a"), Err(-1));
        assert_eq!(
            thp_read_stream_create(1, 0, 67_108_865, 512, 2, "a"),
            Err(-1)
        );
        assert_eq!(thp_read_stream_create(1, u64::MAX, 2, 512, 2, "a"), Err(-1));
        assert_eq!(thp_read_stream_create(1, 0, 1, 512, 2, ""), Err(-1));
        assert_eq!(thp_read_stream_create(1, 0, 1, 512, 2, "bad/name"), Err(-1));
        assert_eq!(thp_read_chunk(1, 0, 44), Err(-1));
        assert_eq!(thp_read_chunk(1, 65_537, 65_581), Err(-1));
        assert_eq!(thp_read_chunk(1, 8, 51), Err(-1));
        assert_eq!(font_atlas_glyph(1, 65, 5, 28), Err(-1));
        assert_eq!(font_atlas_glyph(1, 65, 2, 23), Err(-1));
        assert_eq!(font_atlas_measure(1, &[], 2), Err(-1));
        assert_eq!(font_atlas_measure(1, &[0; 4097], 0), Err(-1));
    }
}
