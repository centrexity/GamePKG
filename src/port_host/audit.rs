//! Build gate for game objects, before linking the audited host runtime.
//! This complements source validation and OS confinement; it cannot establish
//! the safety of arbitrary precompiled code or detect embedded raw syscalls.
use anyhow::{bail, ensure, Context, Result};
use std::{collections::BTreeSet, path::Path, time::Duration};

const I686_COFF_STACK_PROBE: &str = "__alloca";

fn reserved(symbol: &str) -> bool {
    if symbol.starts_with("__imp_") || symbol.starts_with("__IMPORT_DESCRIPTOR_") {
        return true;
    }
    let s = symbol.trim_start_matches(['_', '@']);
    if s.starts_with("imp_") || s.starts_with("IMPORT_DESCRIPTOR_") {
        return true;
    }
    let s = s.split('@').next().unwrap_or(s);
    s.starts_with("gamepkg_")
        || s.starts_with("SDL")
        || s.starts_with("vk")
        || s.starts_with("glX")
        || s.starts_with("wgl")
        || (s.starts_with("gl") && s.as_bytes().get(2).is_some_and(u8::is_ascii_uppercase))
        || matches!(
            s,
            "open"
                | "open64"
                | "openat"
                | "fopen"
                | "fopen64"
                | "freopen"
                | "read"
                | "write"
                | "pread"
                | "pwrite"
                | "socket"
                | "connect"
                | "bind"
                | "send"
                | "recv"
                | "syscall"
                | "system"
                | "execve"
                | "dlopen"
                | "dlsym"
                | "getenv"
                | "putenv"
                | "setenv"
                | "clock_gettime"
                | "gettimeofday"
                | "time"
                | "nanosleep"
                | "ioctl"
                | "mmap"
                | "mprotect"
                | "CreateFileA"
                | "CreateFileW"
                | "ReadFile"
                | "WriteFile"
                | "LoadLibraryA"
                | "LoadLibraryW"
                | "GetProcAddress"
                | "VirtualAlloc"
                | "VirtualProtect"
                | "XInputGetState"
        )
}

// Closed compiler ABI vocabulary for already source-checked Rust collections,
// Unicode, and implicit bounds/arithmetic traps. These helpers operate on
// in-memory values only. Never accept a crate or namespace prefix.
// The final builder pins panic=abort and the exact compiler/sysroot identity.
// Collection growth is the one place where the compiler substitutes concrete
// types into an otherwise reviewed helper. Admit only that exact semantic
// shape, never a crate/namespace prefix or a monomorphized hash.
fn audited_collection_helper(name: &str) -> bool {
    if name == "alloc::raw_vec::RawVec<T,A>::grow_one" {
        return true;
    }
    let Some(args) = name
        .strip_prefix("<alloc::raw_vec::RawVec<")
        .and_then(|rest| rest.strip_suffix(">>::grow_one"))
    else {
        return false;
    };
    let mut depth = 0i32;
    for byte in args.bytes() {
        match byte {
            b'<' => depth += 1,
            b'>' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    !args.is_empty()
        && args.len() <= 512
        && depth == 0
        && !args.contains("grow_one")
        && args.split(',').count() <= 2
        && args.split(',').all(|argument| {
            !argument.is_empty()
                && argument.len() <= 256
                && argument
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() || byte == b' ')
        })
}

/// The collection helper that pass-2 LTO may instantiate inside an optimized
/// guest object. Its monomorphized hash names the concrete element type and
/// the instantiating crate, so every game and every toolchain produces a
/// different compiler-emitted symbol. Admit only the reviewed semantic shape
/// (the same shape already accepted for imports), never a crate/namespace
/// prefix and never one hard-coded hash.
fn audited_collection_definition(symbol: &str) -> bool {
    let symbol = symbol
        .strip_prefix('_')
        .filter(|_| symbol.starts_with("__R") || symbol.starts_with("__ZN"))
        .unwrap_or(symbol);
    let Ok(name) = rustc_demangle::try_demangle(symbol) else {
        return false;
    };
    audited_collection_helper(&format!("{name:#}"))
}

fn rust_runtime(symbol: &str) -> bool {
    let symbol = symbol
        .strip_prefix('_')
        .filter(|_| symbol.starts_with("__R") || symbol.starts_with("__ZN"))
        .unwrap_or(symbol);
    let Ok(name) = rustc_demangle::try_demangle(symbol) else {
        return false;
    };
    let demangled = format!("{name:#}");
    if audited_collection_helper(&demangled) {
        return true;
    }
    matches!(
        demangled.as_str(),
        "__rustc::__rust_alloc"
            | "__rustc::__rust_dealloc"
            | "__rustc::__rust_realloc"
            | "__rustc::__rust_alloc_zeroed"
            | "__rustc::__rust_no_alloc_shim_is_unstable_v2"
            | "__rustc::__rust_alloc_error_handler"
            | "alloc::raw_vec::handle_error"
            | "alloc::alloc::handle_alloc_error"
            | "alloc::vec::Vec<T,A>::insert::assert_failed"
            | "alloc::vec::Vec<T,A>::remove::assert_failed"
            | "alloc::sync::arcinner_layout_for_value_layout"
            | "<alloc::string::String as core::clone::Clone>::clone"
            | "core::char::methods::encode_utf8_raw::do_panic::runtime"
            | "core::slice::<impl [T]>::copy_from_slice::len_mismatch_fail"
            // Rust 1.89's v0 mangling demangles the same in-bounds helper under
            // the internal `copy_from_slice_impl` module. Keep both stable
            // names; arbitrary `core` symbols remain rejected.
            | "core::slice::copy_from_slice_impl::len_mismatch_fail"
            | "core::slice::sort::shared::smallsort::panic_on_ord_violation"
            | "core::slice::sort::stable::drift::sqrt_approx"
            | "core::slice::memchr::memchr_aligned"
            | "core::slice::memchr::memrchr"
            // In-memory UTF-8 validation behind the reviewed text helpers.
            | "core::str::converts::from_utf8"
            // Formatting primitives reached by dead monomorphizations that
            // multi-CGU codegen still emits; they write into a caller buffer.
            | "core::fmt::Formatter::pad"
            | "core::unicode::unicode_data::white_space::WHITESPACE_MAP"
            | "core::unicode::unicode_data::cc::lookup"
            | "core::panicking::panic_bounds_check"
            | "core::slice::index::slice_end_index_len_fail"
            | "core::slice::index::slice_start_index_len_fail"
            | "core::slice::index::slice_index_order_fail"
            | "core::slice::index::slice_index_fail"
            | "core::panicking::panic_fmt"
            | "core::panicking::panic_const::panic_const_add_overflow"
            | "core::panicking::panic_const::panic_const_sub_overflow"
            | "core::panicking::panic_const::panic_const_mul_overflow"
            | "core::panicking::panic_const::panic_const_div_by_zero"
            | "core::panicking::panic_const::panic_const_rem_by_zero"
            | "core::panicking::panic_const::panic_const_div_overflow"
            | "core::panicking::panic_const::panic_const_rem_overflow"
    )
}

// Return whether the validated object uses the i686 COFF ABI.
fn object_header(path: &Path) -> Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut header = [0u8; 64];
    let mut file =
        crate::files::open_regular(path, super::admission::MAX_GAME_OBJECT_BYTES, false)?;
    let length = file.read(&mut header)?;
    let elf = length >= 52
        && &header[..4] == b"\x7fELF"
        && matches!(header[4], 1 | 2)
        && header[6] == 1
        && match header[5] {
            1 => u16::from_le_bytes([header[16], header[17]]) == 1,
            2 => u16::from_be_bytes([header[16], header[17]]) == 1,
            _ => false,
        };
    let coff = length >= 20
        && matches!(
            u16::from_le_bytes([header[0], header[1]]),
            0x14c | 0x8664 | 0x1c4 | 0xaa64
        )
        && u16::from_le_bytes([header[2], header[3]]) > 0
        && header[16..18] == [0, 0];
    ensure!(elf||coff,"game audit requires individual relocatable ELF/COFF objects; archives, libraries, executables and bitcode are not permitted");
    let disallowed = |s: &str| {
        [
            ".init",
            ".fini",
            ".preinit_array",
            ".ctors",
            ".dtors",
            ".CRT",
            ".drectve",
            ".llvmbc",
            ".llvmcmd",
            ".gnu.lto",
        ]
        .iter()
        .any(|p| s.starts_with(p))
            || matches!(s, ".dynamic" | ".interp")
    };
    if coff {
        file.seek(SeekFrom::Start(20))?;
        let mut names = Vec::new();
        for _ in 0..u16::from_le_bytes([header[2], header[3]]) {
            let mut section = [0; 40];
            file.read_exact(&mut section)?;
            names.push(section);
        }
        let mut strings = Vec::new();
        for raw in names {
            let short = std::str::from_utf8(&raw[..8])?.trim_end_matches('\0');
            let name = if let Some(number) = short.strip_prefix('/') {
                if strings.is_empty() {
                    let at = u64::from(u32::from_le_bytes(header[8..12].try_into().unwrap()))
                        + u64::from(u32::from_le_bytes(header[12..16].try_into().unwrap())) * 18;
                    file.seek(SeekFrom::Start(at))?;
                    let mut size = [0; 4];
                    file.read_exact(&mut size)?;
                    let size = u32::from_le_bytes(size);
                    ensure!(
                        (4..=16 * 1024 * 1024).contains(&size)
                            && at.checked_add(u64::from(size)).is_some_and(
                                |end| end <= file.metadata().map(|m| m.len()).unwrap_or(0)
                            ),
                        "invalid COFF string table"
                    );
                    strings = vec![0; size as usize];
                    strings[..4].copy_from_slice(&size.to_le_bytes());
                    file.read_exact(&mut strings[4..])?;
                }
                let offset = number.parse::<usize>()?;
                ensure!(offset >= 4, "invalid COFF name offset");
                let name = strings
                    .get(offset..)
                    .context("COFF name outside string table")?;
                let end = name
                    .iter()
                    .take(4097)
                    .position(|b| *b == 0)
                    .context("unterminated COFF name")?;
                std::str::from_utf8(&name[..end])?
            } else {
                short
            };
            ensure!(
                !disallowed(name),
                "game object contains a linker directive or startup section: {name}"
            );
            if name == ".gpkmeta" {
                ensure!(
                    u32::from_le_bytes(raw[36..40].try_into().unwrap()) == 0x00100800
                        && raw[24..36].iter().all(|b| *b == 0),
                    "invalid inert compiler metadata flags or relocations"
                );
                let size = u32::from_le_bytes(raw[16..20].try_into().unwrap()) as usize;
                let offset = u32::from_le_bytes(raw[20..24].try_into().unwrap()) as u64;
                ensure!(size<=1024*1024 && offset>=20+40*u64::from(u16::from_le_bytes(header[2..4].try_into().unwrap())) && offset.checked_add(size as u64).is_some_and(|end|end<=file.metadata().map(|m|m.len()).unwrap_or(0)),"inert metadata outside object");
                file.seek(SeekFrom::Start(offset))?;
                let mut metadata = vec![0; size];
                file.read_exact(&mut metadata)?;
                ensure!(
                    metadata.iter().all(|b| *b == 0),
                    "inert compiler metadata contains data"
                );
            }
        }
    } else {
        let big = header[5] == 2;
        let u16_at = |b: &[u8], n| {
            let a = [b[n], b[n + 1]];
            if big {
                u16::from_be_bytes(a)
            } else {
                u16::from_le_bytes(a)
            }
        };
        let u32_at = |b: &[u8], n| {
            let a: [u8; 4] = b[n..n + 4].try_into().unwrap();
            if big {
                u32::from_be_bytes(a)
            } else {
                u32::from_le_bytes(a)
            }
        };
        let u64_at = |b: &[u8], n| {
            let a: [u8; 8] = b[n..n + 8].try_into().unwrap();
            if big {
                u64::from_be_bytes(a)
            } else {
                u64::from_le_bytes(a)
            }
        };
        let wide = header[4] == 2;
        ensure!(!wide || length == 64, "truncated ELF64 header");
        let (offset, size, count, names) = if wide {
            (
                u64_at(&header, 40),
                u16_at(&header, 58),
                u16_at(&header, 60),
                u16_at(&header, 62),
            )
        } else {
            (
                u64::from(u32_at(&header, 32)),
                u16_at(&header, 46),
                u16_at(&header, 48),
                u16_at(&header, 50),
            )
        };
        ensure!(
            size == if wide { 64 } else { 40 } && count > 0 && names > 0 && names < count,
            "unsupported ELF section table"
        );
        ensure!(
            offset
                .checked_add(u64::from(size) * u64::from(count))
                .is_some_and(|n| n <= file.metadata().map(|m| m.len()).unwrap_or(0)),
            "ELF section table outside object"
        );
        let mut sections = Vec::new();
        file.seek(SeekFrom::Start(offset))?;
        for _ in 0..count {
            let mut s = vec![0; size as usize];
            file.read_exact(&mut s)?;
            sections.push(s);
        }
        let table = &sections[names as usize];
        let (at, len) = if wide {
            (u64_at(table, 24), u64_at(table, 32))
        } else {
            (u64::from(u32_at(table, 16)), u64::from(u32_at(table, 20)))
        };
        ensure!(
            len <= 16 * 1024 * 1024
                && at
                    .checked_add(len)
                    .is_some_and(|n| n <= file.metadata().map(|m| m.len()).unwrap_or(0)),
            "invalid ELF section names"
        );
        let mut strings = vec![0; len as usize];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut strings)?;
        for s in sections {
            let name = strings
                .get(u32_at(&s, 0) as usize..)
                .context("invalid ELF section name")?;
            let end = name
                .iter()
                .take(4097)
                .position(|b| *b == 0)
                .context("unterminated ELF section name")?;
            let name = std::str::from_utf8(&name[..end])?;
            ensure!(
                !disallowed(name),
                "game object contains a startup or dynamic-link section: {name}"
            );
        }
    }
    Ok(coff && header[..2] == [0x4c, 0x01])
}

const RUNTIME: &[&str] = &[
    "__rust_alloc",
    "__rust_dealloc",
    "__rust_realloc",
    "__rust_alloc_zeroed",
    "__rust_no_alloc_shim_is_unstable",
    "__rust_alloc_error_handler",
    "sinf",
    "sin",
    "cosf",
    "cos",
    "sincos",
    "sincosf",
    "tanf",
    "tan",
    "asinf",
    "asin",
    "acosf",
    "acos",
    "atanf",
    "atan",
    "atan2f",
    "atan2",
    "sinhf",
    "sinh",
    "coshf",
    "cosh",
    "tanhf",
    "tanh",
    "sqrtf",
    "sqrt",
    "powf",
    "pow",
    "expf",
    "exp",
    "exp2f",
    "exp2",
    "logf",
    "log",
    "log2f",
    "log2",
    "log10f",
    "log10",
    "floorf",
    "floor",
    "ceilf",
    "ceil",
    "roundf",
    "round",
    "truncf",
    "trunc",
    "fmodf",
    "fmod",
    "copysignf",
    "copysign",
    "fmaf",
    "fma",
    "_GLOBAL_OFFSET_TABLE_",
    "memcpy",
    "memmove",
    "memset",
    "memcmp",
    "bcmp",
    "malloc",
    "calloc",
    "realloc",
    "free",
    "__stack_chk_fail",
    "__stack_chk_fail_local",
    "__stack_chk_guard",
    "__chkstk",
    "___chkstk_ms",
    "__divdi3",
    "__udivdi3",
    "__moddi3",
    "__umoddi3",
    "__divti3",
    "__udivti3",
    "__modti3",
    "__umodti3",
    "__udivmoddi4",
    "__udivmodti4",
    "__muldi3",
    "__multi3",
];

/// `definitions` must be external-linkage definitions from the exact game objects being checked, never
/// from an arbitrary extra library. All remaining imports must be the broker
/// entry points (private transport, local services and text validation) or the
/// small audited memory/compiler runtime above.
pub fn check_symbols<'a>(
    undefined: impl IntoIterator<Item = &'a str>,
    definitions: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    check_symbols_for_abi(undefined, definitions, false)
}

fn check_symbols_for_abi<'a>(
    undefined: impl IntoIterator<Item = &'a str>,
    definitions: impl IntoIterator<Item = &'a str>,
    i686_coff: bool,
) -> Result<()> {
    let definitions: BTreeSet<_> = definitions.into_iter().collect();
    for symbol in &definitions {
        ensure!(
            symbol.len() <= 4096 && !symbol.chars().any(char::is_whitespace),
            "invalid object definition symbol"
        );
        ensure!(
            !reserved(symbol)
                && (!rust_runtime(symbol) || audited_collection_definition(symbol))
                && !RUNTIME.contains(symbol)
                && *symbol != I686_COFF_STACK_PROBE
                && !symbol
                    .strip_prefix('_')
                    .is_some_and(|s| RUNTIME.contains(&s)),
            "game object defines reserved host/runtime symbol: {symbol}"
        );
    }
    for symbol in undefined {
        ensure!(
            !symbol.is_empty() && symbol.len() <= 4096 && !symbol.chars().any(char::is_whitespace),
            "invalid object symbol"
        );
        ensure!(
            matches!(
                symbol,
                "gamepkg_port_call"
                    | "_gamepkg_port_call"
                    | "gamepkg_local_call"
                    | "_gamepkg_local_call"
                    | "gamepkg_port_utf8_validate"
                    | "_gamepkg_port_utf8_validate"
            ) || !reserved(symbol),
            "game object calls a system/host-private function: {symbol}"
        );
        if definitions.contains(symbol)
            || symbol == "gamepkg_port_call"
            || symbol == "gamepkg_local_call"
            || symbol == "gamepkg_port_utf8_validate"
            // The MinGW libgcc stack probe is an alias of its i686 chkstk.
            || (i686_coff && symbol == I686_COFF_STACK_PROBE)
            || RUNTIME.contains(&symbol)
            || rust_runtime(symbol)
        {
            continue;
        }
        // i686 COFF C symbols have one leading underscore. Import-table thunk
        // names (__imp_...) and stdcall suffixes are deliberately not accepted.
        if let Some(c) = symbol.strip_prefix('_') {
            if matches!(
                c,
                "gamepkg_port_call" | "gamepkg_local_call" | "gamepkg_port_utf8_validate"
            ) || RUNTIME.contains(&c)
            {
                continue;
            }
        }
        bail!("game object imports unapproved function: {symbol}");
    }
    Ok(())
}

/// Inspect actual object files with a host-selected pinned LLVM nm. Use the
/// complete set of game objects; host/backend objects are linked only after
/// this check. No shell, plugins, demangling or game-selected tool is used.
pub fn objects(nm: &Path, objects: &[std::path::PathBuf]) -> Result<()> {
    ensure!(
        !objects.is_empty() && objects.len() <= 4096,
        "invalid game object count"
    );
    let mut undefined = Vec::new();
    let mut defined = Vec::new();
    let mut i686_coff = true;
    for object in objects {
        i686_coff &= object_header(object)?;
        for (flag, output) in [
            ("--undefined-only", &mut undefined),
            ("--defined-only", &mut defined),
        ] {
            let mut command = std::process::Command::new(nm);
            command
                .args([
                    flag,
                    "--extern-only",
                    "--format=just-symbols",
                    "--no-demangle",
                ])
                .arg(object.canonicalize()?);
            let result = crate::compiler::run_timed(&mut command, Duration::from_secs(30))?;
            ensure!(
                result.status.success(),
                "cannot inspect game object: {}",
                result.stderr
            );
            ensure!(
                result.stdout_bytes.len() < crate::compiler::DIAGNOSTICS
                    && result.stderr.is_empty(),
                "object audit output is incomplete or contains tool diagnostics"
            );
            let text = std::str::from_utf8(&result.stdout_bytes)?;
            output.extend(text.lines().filter(|s| !s.is_empty()).map(str::to_owned));
        }
    }
    check_symbols_for_abi(
        undefined.iter().map(String::as_str),
        defined.iter().map(String::as_str),
        i686_coff,
    )
}

const LINKED_BINARY_BYTES: u64 = 256 * 1024 * 1024;

fn linked_section_disallowed(name: &str) -> bool {
    name.starts_with(".llvmbc") || name.starts_with(".llvmcmd") || name.starts_with(".gnu.lto")
}

/// Parse only the executable headers. The linker has already resolved LTO; any
/// bitcode section still present means an unreviewed payload reached the image.
pub(crate) fn check_linked_sections(path: &Path) -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = crate::files::open_regular(path, LINKED_BINARY_BYTES, false)?;
    let size = file.metadata()?.len();
    let mut header = [0u8; 64];
    let length = file.read(&mut header)?;
    let elf = length >= 52
        && &header[..4] == b"\x7fELF"
        && matches!(header[4], 1 | 2)
        && matches!(header[5], 1 | 2)
        && header[6] == 1
        && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3);
    let pe = length >= 64 && &header[..2] == b"MZ";
    ensure!(
        elf || pe,
        "linked binary is not a recognizable ELF/PE executable"
    );
    if elf {
        let big = header[5] == 2;
        let u16_at = |b: &[u8], n: usize| {
            let pair = [b[n], b[n + 1]];
            if big {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        };
        let u32_at = |b: &[u8], n: usize| {
            let bytes: [u8; 4] = b[n..n + 4].try_into().unwrap();
            if big {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            }
        };
        let u64_at = |b: &[u8], n: usize| {
            let bytes: [u8; 8] = b[n..n + 8].try_into().unwrap();
            if big {
                u64::from_be_bytes(bytes)
            } else {
                u64::from_le_bytes(bytes)
            }
        };
        let wide = header[4] == 2;
        ensure!(!wide || length == 64, "truncated linked ELF64 header");
        let (offset, entry, count, names) = if wide {
            (
                u64_at(&header, 40),
                u16_at(&header, 58),
                u16_at(&header, 60),
                u16_at(&header, 62),
            )
        } else {
            (
                u64::from(u32_at(&header, 32)),
                u16_at(&header, 46),
                u16_at(&header, 48),
                u16_at(&header, 50),
            )
        };
        ensure!(
            entry == if wide { 64 } else { 40 } && count > 0 && names > 0 && names < count,
            "linked ELF has no auditable section table"
        );
        ensure!(
            offset
                .checked_add(u64::from(entry) * u64::from(count))
                .is_some_and(|end| end <= size),
            "linked ELF section table outside binary"
        );
        file.seek(SeekFrom::Start(offset))?;
        let mut sections = Vec::new();
        for _ in 0..count {
            let mut section = vec![0; usize::from(entry)];
            file.read_exact(&mut section)?;
            sections.push(section);
        }
        let table = &sections[usize::from(names)];
        let (at, len) = if wide {
            (u64_at(table, 24), u64_at(table, 32))
        } else {
            (u64::from(u32_at(table, 16)), u64::from(u32_at(table, 20)))
        };
        ensure!(
            len <= 16 * 1024 * 1024 && at.checked_add(len).is_some_and(|end| end <= size),
            "invalid linked ELF section names"
        );
        let mut strings = vec![0; len as usize];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut strings)?;
        for section in &sections {
            let name = strings
                .get(u32_at(section, 0) as usize..)
                .context("invalid linked ELF section name")?;
            let end = name
                .iter()
                .take(4097)
                .position(|byte| *byte == 0)
                .context("unterminated linked ELF section name")?;
            let name = std::str::from_utf8(&name[..end])?;
            ensure!(
                !linked_section_disallowed(name),
                "linked binary retains an embedded LTO/bitcode section: {name}"
            );
        }
    } else {
        let pe_at = u64::from(u32::from_le_bytes(header[0x3c..0x40].try_into().unwrap()));
        ensure!(
            pe_at >= 64 && pe_at.checked_add(24).is_some_and(|end| end <= size),
            "invalid PE header offset"
        );
        file.seek(SeekFrom::Start(pe_at))?;
        let mut header_block = [0u8; 24];
        file.read_exact(&mut header_block)?;
        ensure!(
            &header_block[..4] == b"PE\0\0",
            "linked PE signature missing"
        );
        let optional = u16::from_le_bytes([header_block[20], header_block[21]]);
        let sections = pe_at
            .checked_add(24)
            .and_then(|at| at.checked_add(u64::from(optional)))
            .context("invalid PE optional header size")?;
        ensure!(sections <= size, "invalid PE section table offset");
        let count = u16::from_le_bytes([header_block[6], header_block[7]]);
        let table_end = sections
            .checked_add(u64::from(count) * 40)
            .context("invalid PE section table")?;
        ensure!(count > 0 && table_end <= size, "invalid PE section table");
        let mut strings = Vec::new();
        file.seek(SeekFrom::Start(sections))?;
        for _ in 0..count {
            let mut section = [0u8; 40];
            file.read_exact(&mut section)?;
            let short = std::str::from_utf8(&section[..8])?.trim_end_matches('\0');
            let name = if let Some(number) = short.strip_prefix('/') {
                if strings.is_empty() {
                    file.seek(SeekFrom::Start(table_end))?;
                    let mut length = [0u8; 4];
                    file.read_exact(&mut length)?;
                    let length = u32::from_le_bytes(length);
                    ensure!(
                        (4..=16 * 1024 * 1024).contains(&length)
                            && table_end
                                .checked_add(u64::from(length))
                                .is_some_and(|end| end <= size),
                        "invalid PE section string table"
                    );
                    strings = vec![0; length as usize];
                    strings[..4].copy_from_slice(&length.to_le_bytes());
                    file.read_exact(&mut strings[4..])?;
                }
                let offset = number.parse::<usize>()?;
                ensure!(offset >= 4, "invalid PE section name offset");
                let tail = strings
                    .get(offset..)
                    .context("PE section name outside string table")?;
                let end = tail
                    .iter()
                    .take(4097)
                    .position(|byte| *byte == 0)
                    .context("unterminated PE section name")?;
                std::str::from_utf8(&tail[..end])?
            } else {
                short
            };
            ensure!(
                !linked_section_disallowed(name),
                "linked binary retains an embedded LTO/bitcode section: {name}"
            );
        }
    }
    Ok(())
}

/// Direct platform imports are forbidden even in the final executable: guest
/// code must not reach SDL, Vulkan/OpenGL, windowing, input, high-level files,
/// networking or dynamic loading. The pinned compiler runtime and libc also
/// use low-level allocation/mapping/syscall entry points (`malloc`, `mmap`,
/// `mprotect`, `open64`, `syscall`, `read`, `write`, ...); those are ordinary
/// trusted imports and are allowed by omission. Guest source and object audits
/// remain the primary barrier against direct calls to any of them.
fn linked_import_denied(symbol: &str) -> bool {
    let bare = symbol.split('@').next().unwrap_or(symbol);
    let bare = bare.strip_prefix("__imp_").unwrap_or(bare);
    let bare = bare.strip_prefix('_').unwrap_or(bare);
    bare.starts_with("SDL")
        || bare.starts_with("vk")
        || bare.starts_with("glX")
        || bare.starts_with("wgl")
        || (bare.starts_with("gl") && bare.as_bytes().get(2).is_some_and(u8::is_ascii_uppercase))
        || bare.starts_with("CreateFile")
        || bare.starts_with("LoadLibrary")
        || bare.starts_with("VirtualAlloc")
        || bare.starts_with("VirtualProtect")
        || matches!(
            bare,
            "XInputGetState"
                | "ReadFile"
                | "WriteFile"
                | "GetProcAddress"
                | "socket"
                | "connect"
                | "bind"
                | "send"
                | "recv"
                | "sendto"
                | "recvfrom"
                | "dlopen"
                | "dlsym"
                | "system"
                | "execve"
                | "fopen"
                | "fopen64"
                | "freopen"
                | "ioctl"
        )
}

/// Scope of the final executable audit. Guest objects are audited individually
/// before either bootstrap may link them; this is the last check on the exact
/// image whose hash enters the receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkedAudit {
    /// Standalone image without a linked GamePKG service implementation.
    /// Keep the stricter combined-image check for direct platform imports.
    Confined,
    /// Fixed private-transport bootstrap containing GamePKG local task, memory
    /// and synchronization services. Its platform imports belong to the trusted
    /// runtime; both game compilation passes must pass the object audit first.
    TrustedLocalRuntime,
    /// Checkout-backed runtime that links GamePKG's own host service
    /// implementation in-process. Those trusted host services legitimately
    /// import graphics, window, file and network APIs; pass-1 and pass-2 guest
    /// objects still pass the object audit and cannot add an unreviewed import
    /// through this path.
    TrustedInProcessHost,
}

/// Final audit of the linked executable before its hash enters a receipt. The
/// pinned nm reads undefined dynamic symbols only; bounded output and the
/// version/thunk normalization keep aliases from hiding a forbidden import.
pub fn linked_binary(nm: &Path, path: &Path, policy: LinkedAudit) -> Result<()> {
    check_linked_sections(path)?;
    let mut command = std::process::Command::new(nm);
    command
        .args([
            "--undefined-only",
            "--extern-only",
            "--format=just-symbols",
            "--no-demangle",
        ])
        .arg(path.canonicalize()?);
    let result = crate::compiler::run_timed(&mut command, Duration::from_secs(30))?;
    ensure!(
        result.status.success(),
        "cannot inspect linked binary: {}",
        result.stderr
    );
    ensure!(
        result.stdout_bytes.len() < crate::compiler::DIAGNOSTICS && result.stderr.is_empty(),
        "linked binary audit output is incomplete or contains tool diagnostics"
    );
    let text = std::str::from_utf8(&result.stdout_bytes)?;
    for symbol in text.lines().filter(|symbol| !symbol.is_empty()) {
        ensure!(
            symbol.len() <= 4096 && !symbol.chars().any(char::is_whitespace),
            "invalid linked binary symbol"
        );
        if policy == LinkedAudit::Confined {
            ensure!(
                !linked_import_denied(symbol),
                "linked binary imports a direct platform/graphics/input/file/network service: {symbol}"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fat_lto_collection_helper_definition_is_allowed() {
        for symbol in [
            "_ZN5alloc7raw_vec19RawVec$LT$T$C$A$GT$8grow_one17h4467018feba07cc8E",
            "_ZN5alloc7raw_vec19RawVec$LT$T$C$A$GT$8grow_one17h25a3b6bc11d5e334E",
            "_RNvMs0_NtCs8Ty2CzGA6U3_5alloc7raw_vecINtB5_6RawVecmE8grow_oneCs3Lf5adVEejH_9game_unit",
        ] {
            assert!(audited_collection_definition(symbol), "{symbol}");
            check_symbols([], [symbol]).unwrap();
        }
        assert!(!audited_collection_definition(
            "_ZN4core3ptr13drop_in_place17h0123456789abcdefE"
        ));
    }

    #[test]
    fn i686_coff_stack_probe_is_only_allowed_as_an_exact_import() {
        check_symbols_for_abi([I686_COFF_STACK_PROBE], [], true).unwrap();
        assert!(check_symbols([I686_COFF_STACK_PROBE], []).is_err());
        for i686_coff in [false, true] {
            assert!(check_symbols_for_abi([], [I686_COFF_STACK_PROBE], i686_coff).is_err());
            for symbol in ["_alloca", "___alloca", "__imp___alloca", "__alloca@4"] {
                assert!(check_symbols_for_abi([symbol], [], i686_coff).is_err());
            }
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn raw_directives_and_noninert_metadata_are_rejected() {
        let raw = super::super::coff_exclusions::fixture(
            " -exclude-symbols:_ZN9game_unit4test17h0123456789abcdefE",
        );
        let normalized = super::super::coff_exclusions::normalize(&raw)
            .unwrap()
            .unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &raw).unwrap();
        assert!(object_header(file.path()).is_err());
        std::fs::write(file.path(), &normalized).unwrap();
        object_header(file.path()).unwrap();
        for (at, value) in [(101, 1), (96, 0x20), (84, 1), (80, 1)] {
            let mut bad = normalized.clone();
            bad[at] = value;
            std::fs::write(file.path(), bad).unwrap();
            assert!(object_header(file.path()).is_err(), "byte {at}");
        }
    }

    #[test]
    fn compiler_traps_are_an_exact_vocabulary_and_cannot_replace_runtime_definitions() {
        let bounds = "_ZN4core5slice5index24slice_end_index_len_fail17heb50b9bbe4663132E";
        let v0_bounds = "_RNvNtNtCs8uuN1nrGffB_4core5slice5index16slice_index_fail";
        let alloc = "_RNvCs73fAdSrgOJL_7___rustc12___rust_alloc";
        // Hosted stable 1.100 emits this exact v0 symbol for the same in-memory
        // bounds trap; the crate disambiguator is intentionally not matched.
        let v0_copy_len =
            "_RNvNvNtCsiNekjdl96nZ_4core5slice20copy_from_slice_impl17len_mismatch_fail";
        let grow_one = "_ZN5alloc7raw_vec19RawVec$LT$T$C$A$GT$8grow_one17h61a2706ed3b5fad4E";
        let v0_grow_one =
            "_RNvMs0_NtCs8Ty2CzGA6U3_5alloc7raw_vecINtB5_6RawVecmE8grow_oneCs8JWZv0a4SEs_5probe";
        check_symbols(
            [
                bounds,
                v0_bounds,
                alloc,
                v0_copy_len,
                grow_one,
                v0_grow_one,
                "gamepkg_local_call",
                "gamepkg_port_utf8_validate",
                "_gamepkg_port_utf8_validate",
                "_ZN4core3str8converts9from_utf817h6773281adc79a5aeE",
            ],
            [],
        )
        .unwrap();
        // Collection growth is the one runtime helper the optimizer may
        // instantiate inside the game object itself; its shape is checked
        // separately. Every other trap stays import-only.
        for symbol in [
            bounds,
            v0_bounds,
            alloc,
            v0_copy_len,
            "gamepkg_local_call",
            "gamepkg_port_utf8_validate",
            "_gamepkg_port_utf8_validate",
        ] {
            assert!(check_symbols([], [symbol]).is_err());
        }
        for symbol in [
            "_ZN3std2fs4read17h0123456789abcdefE",
            "_ZN4core5slice5index24slice_end_index_len_fail_extra17h0123456789abcdefE",
            "__imp_gamepkg_local_call",
            "gamepkg_local_call@20",
            "gamepkg_port_utf8_validate_extra",
            "gamepkg_port_utf8_validate@8",
            "__imp_gamepkg_port_utf8_validate",
            "memcpy extra",
            "SDL",
        ] {
            assert!(check_symbols([symbol], []).is_err(), "{symbol}");
        }
    }
    #[test]
    fn direct_platform_and_library_imports_are_rejected_including_thunks_and_mangling() {
        for symbol in [
            "SDL_PollEvent",
            "SDL_CreateWindow",
            "SDL_OpenAudioDevice",
            "vkCreateInstance",
            "glDrawElements",
            "XInputGetState",
            "fopen",
            "open",
            "read",
            "write",
            "socket",
            "connect",
            "CreateFileW",
            "__imp_CreateFileW",
            "_socket@12",
            "getenv",
            "system",
            "dlopen",
            "dlsym",
            "LoadLibraryW",
            "_ZN3std2fs4read",
            "gamepkg_input_connect",
            "gamepkg_host_begin_frame",
        ] {
            assert!(check_symbols([symbol], []).is_err(), "{symbol}");
        }
        check_symbols(
            [
                "gamepkg_port_call",
                "_gamepkg_port_call",
                "memcpy",
                "_memcpy",
                "__udivdi3",
                "game_local",
            ],
            ["game_local"],
        )
        .unwrap();
    }

    #[test]
    fn linked_binary_denylist_ignores_symbol_versions_and_import_thunks() {
        for symbol in [
            "SDL_PollEvent",
            "SDL_PollEvent@SDL_2_0",
            "__imp_SDL_CreateWindow",
            "vkCreateInstance@@VULKAN_1",
            "glDrawElements",
            "glXSwapBuffers",
            "wglCreateContext",
            "XInputGetState",
            "_XInputGetState@8",
            "__imp_CreateFileA",
            "_CreateFileW@20",
            "ReadFile@8",
            "WriteFile",
            "LoadLibraryExW@12",
            "GetProcAddress",
            "VirtualAllocEx",
            "VirtualProtect",
            "socket@GLIBC_2.2.5",
            "_connect@12",
            "bind",
            "sendto",
            "recv",
            "__imp_dlopen",
            "dlsym@GLIBC_2.34",
            "system",
            "execve",
            "fopen",
            "ioctl",
        ] {
            assert!(linked_import_denied(symbol), "{symbol}");
        }
        for symbol in [
            "malloc",
            "free",
            "calloc",
            "realloc",
            "memcpy@GLIBC_2.14",
            "__imp_memmove",
            "memset",
            "read@GLIBC_2.2.5",
            "write@GLIBC_2.2.5",
            "syscall@GLIBC_2.2.5",
            "open64@GLIBC_2.2.5",
            "openat",
            "mmap@GLIBC_2.4",
            "mprotect",
            "clock_gettime@GLIBC_2.17",
            "gettimeofday",
            "nanosleep",
            "futex",
            "pthread_create",
            "__libc_start_main",
            "__stack_chk_fail",
            "gamepkg_port_call",
        ] {
            assert!(!linked_import_denied(symbol), "{symbol}");
        }
    }

    fn bitcode_elf(section: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 256];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        bytes[16..18].copy_from_slice(&2u16.to_le_bytes());
        bytes[18..20].copy_from_slice(&62u16.to_le_bytes());
        bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
        bytes[40..48].copy_from_slice(&64u64.to_le_bytes());
        bytes[58..60].copy_from_slice(&64u16.to_le_bytes());
        bytes[60..62].copy_from_slice(&2u16.to_le_bytes());
        bytes[62..64].copy_from_slice(&1u16.to_le_bytes());
        bytes[128..132].copy_from_slice(&1u32.to_le_bytes());
        bytes[152..160].copy_from_slice(&192u64.to_le_bytes());
        bytes[160..168].copy_from_slice(&(section.len() as u64 + 2).to_le_bytes());
        bytes[193..193 + section.len()].copy_from_slice(section);
        bytes[193 + section.len()] = 0;
        bytes
    }

    fn bitcode_pe(section: &[u8]) -> Vec<u8> {
        assert!(section.len() <= 8);
        let mut bytes = vec![0; 512];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&128u32.to_le_bytes());
        bytes[128..132].copy_from_slice(b"PE\0\0");
        bytes[134..136].copy_from_slice(&1u16.to_le_bytes());
        bytes[148..150].copy_from_slice(&240u16.to_le_bytes());
        bytes[392..392 + section.len()].copy_from_slice(section);
        bytes
    }

    #[test]
    fn linked_binary_rejects_bitcode_sections_in_both_executable_formats() {
        let file = tempfile::NamedTempFile::new().unwrap();
        for name in [b".llvmbc".as_slice(), b".llvmcmd", b".gnu.lto.temp"] {
            std::fs::write(file.path(), bitcode_elf(name)).unwrap();
            assert!(check_linked_sections(file.path()).is_err(), "{name:?}");
        }
        std::fs::write(file.path(), bitcode_elf(b".text")).unwrap();
        check_linked_sections(file.path()).unwrap();
        for name in [b".llvmbc".as_slice(), b".llvmcmd", b".gnu.lto"] {
            std::fs::write(file.path(), bitcode_pe(name)).unwrap();
            assert!(check_linked_sections(file.path()).is_err(), "{name:?}");
        }
        std::fs::write(file.path(), bitcode_pe(b".text")).unwrap();
        check_linked_sections(file.path()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn linked_binary_rejects_forbidden_and_accepts_normal_imports() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let binary = directory.path().join("game");
        std::fs::write(&binary, bitcode_elf(b".text")).unwrap();
        let check = |name: &str, symbols: &str, policy| {
            let script = directory.path().join(name);
            std::fs::write(&script, format!("#!/bin/sh\nprintf '%s\\n' '{symbols}'\n"))?;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
            linked_binary(&script, &binary, policy)
        };
        let denied = check(
            "denied-nm",
            "memcpy\nSDL_PollEvent@SDL_2_0\n",
            LinkedAudit::Confined,
        )
        .unwrap_err()
        .to_string();
        assert!(denied.contains("direct platform"), "{denied}");
        check(
            "normal-nm",
            "malloc\nfree\nmemcpy@GLIBC_2.14\nclock_gettime\nread\nwrite\n",
            LinkedAudit::Confined,
        )
        .unwrap();
        // The fixed private-transport runtime also owns OS services. Pulling
        // in its local dispatch can reach Rust's platform symbol resolver.
        check(
            "local-host-nm",
            "dlsym@GLIBC_2.34\n",
            LinkedAudit::TrustedLocalRuntime,
        )
        .unwrap();
        assert!(check("standalone-nm", "dlsym@GLIBC_2.34\n", LinkedAudit::Confined,).is_err());
        // Trust at the final host link never authorizes a game object to
        // import or replace the same platform or private runtime symbols.
        for symbol in [
            "dlsym",
            "_dlsym",
            "__imp_dlsym",
            "dlopen",
            "gamepkg_local_call",
        ] {
            assert!(check_symbols([], [symbol]).is_err(), "{symbol}");
            if symbol != "gamepkg_local_call" {
                assert!(check_symbols([symbol], []).is_err(), "{symbol}");
            }
        }
        // GamePKG's own in-process host services are allowed to reach the
        // platform. Guest source remains subject to the object audit below.
        check(
            "host-nm",
            "malloc\nbind@GLIBC_2.2.5\nCreateFileW\n",
            LinkedAudit::TrustedInProcessHost,
        )
        .unwrap();
    }
}
