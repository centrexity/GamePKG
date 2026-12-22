// Optional dependency-free 2D drawing helpers. The game owns its loop and explicitly presents each frame.
struct Frame2d {
    clear: u32,
    transform: [f32; 3],
    last_frame_us: u64,

    draws: Vec<FrameDraw>,
    clip: Option<[f32; 4]>,
    keyboard: [bool; 512],
    window_size: [u32; 2],
}

static FRAME_2D: GameState<Frame2d> = GameState::new(Frame2d {
    clear: 0x000000ff,
    transform: [0.0, 0.0, 1.0],
    last_frame_us: 0,

    draws: Vec::new(),
    clip: None,
    keyboard: [false; 512],
    window_size: [640, 480],
});

struct FrameDraw {
    image: u64,
    solid: bool,
    rect: [f32; 4],
    linear: bool,
    clip: Option<[f32; 4]>,
    circle: bool,
    straight: bool,
}

fn frame_window_metrics() -> std::result::Result<([u32; 2], u32), i32> {
    let mut reply = [0; 12];
    if call(11, &[], &mut reply)? != 12 {
        return Err(-3);
    }
    Ok(([u32_at(&reply, 0), u32_at(&reply, 4)], u32_at(&reply, 8)))
}

pub fn frame_begin() -> std::result::Result<Option<[u32; 2]>, i32> {
    let (size, flags) = frame_window_metrics()?;
    if flags & 4 != 0 {
        return Ok(None);
    }
    let (now, _) = monotonic()?;
    let now_us = now / 1000;
    let scale = (size[0] as f32 / 640.0).min(size[1] as f32 / 480.0);
    let mut frame = FRAME_2D.try_lock().ok_or(-3)?;
    frame.window_size = size;
    frame.last_frame_us = now_us;
    frame.transform = [
        (size[0] as f32 - 640.0 * scale) / 2.0,
        (size[1] as f32 - 480.0 * scale) / 2.0,
        scale,
    ];
    Ok(Some(size))
}

pub fn frame_time_us() -> u64 {
    FRAME_2D.try_lock().map_or(0, |frame| frame.last_frame_us)
}

pub fn window_size() -> Option<[u32; 2]> {
    let (size, flags) = frame_window_metrics().ok()?;
    if flags & 4 != 0 || size.contains(&0) {
        return None;
    }
    Some(size)
}

pub fn window_fullscreen() -> Option<bool> {
    let (_, flags) = frame_window_metrics().ok()?;
    (flags & 4 == 0).then_some(flags & 1 != 0)
}

pub fn audio_submit_stereo(samples: &[i16]) -> bool {
    samples.len() <= 1600 && audio(samples, 2).is_ok()
}

fn frame_key_button(code: u32) -> u32 {
    match code {
        80 | 4 => 1,
        79 | 7 => 2,
        82 | 26 => 4,
        81 | 22 => 8,
        29 => 16,
        44 | 27 => 32,
        40 => 64,
        43 => 128,
        6 => 65536,
        19 => 131072,
        20 => 262144,
        8 => 524288,
        _ => 0,
    }
}

fn frame_held(buttons: u32) -> u32 {
    ((buttons & 0xff) << 8) | ((buttons & 0x000f0000) << 4)
}

pub fn frame_input(previous_pad: &mut u32) -> u32 {
    let mut buttons = 0;
    if let (Ok(events), Some(mut frame)) = (input_events(), FRAME_2D.try_lock()) {
        for e in events {
            if e.kind == 0 {
                frame.keyboard.fill(false);
                buttons = 0;
            }
            if matches!(e.kind, 1 | 2) {
                if let Some(key) = frame.keyboard.get_mut(e.code as usize) {
                    *key = e.kind == 1;
                }
                if e.kind == 1 {
                    buttons |= frame_key_button(e.code);
                }
            }
        }
        let held = frame
            .keyboard
            .iter()
            .enumerate()
            .fold(0, |held, (code, down)| {
                held | if *down {
                    frame_key_button(code as u32)
                } else {
                    0
                }
            });
        buttons |= frame_held(held);
    }
    let pad = gamepad(0).ok();
    let logical_pad = pad.map_or(0, |pad| {
        let b = pad.buttons;
        let left = b & 4 != 0 || pad.left_x < -10500;
        let right = b & 8 != 0 || pad.left_x > 10500;
        let up = b & 1 != 0 || pad.left_y > 10500;
        let down = b & 2 != 0 || pad.left_y < -10500;
        u32::from(left)
            | (u32::from(right) << 1)
            | (u32::from(up) << 2)
            | (u32::from(down) << 3)
            | ((b >> 9) & (16 | 32))
            | ((b & 0x30) << 2)
            | ((b & (1 << 12)) << 4)
            | ((b & (1 << 15)) << 2)
            | ((b & 0x300) << 10)
    });
    let pressed = logical_pad & !*previous_pad;
    *previous_pad = logical_pad;
    buttons | pressed | frame_held(logical_pad)
}

pub fn frame_present() -> std::result::Result<(), i32> {
    let (clear, draws) = {
        let mut frame = FRAME_2D.try_lock().ok_or(-3)?;
        frame.clip = None;
        (frame.clear, std::mem::take(&mut frame.draws))
    };
    let result = frame_submit_frame(clear, &draws);
    let mut released = Ok(());
    for draw in draws {
        if !draw.solid {
            released = released.and(image_release(draw.image));
        }
    }
    result.and(released)
}

fn frame_submit_frame(clear: u32, draws: &[FrameDraw]) -> std::result::Result<(), i32> {
    let mut request = clear.to_le_bytes().to_vec();
    request.extend((draws.len() as u32).to_le_bytes());
    for draw in draws {
        request.extend(draw.image.to_le_bytes());
        for value in draw.rect {
            request.extend(value.to_le_bytes());
        }
        request.extend(u32::from(draw.linear).to_le_bytes());
        request.extend(u32::MAX.to_le_bytes());
        let flags = u32::from(draw.clip.is_some())
            | (u32::from(draw.circle) << 1)
            | (u32::from(draw.straight) << 2)
            | (u32::from(draw.solid) << 3);
        request.extend(flags.to_le_bytes());
        for value in draw.clip.unwrap_or([0.0; 4]) {
            request.extend(value.to_le_bytes());
        }
    }
    for _ in 0..128 {
        match call(70, &request, &mut []).map(|_| ()) {
            Err(-2) => {
                let (now, generation) = monotonic()?;
                wait_until(now.saturating_add(1_000_000), generation)?;
            }
            result => return result,
        }
    }
    Err(-2)
}

pub fn frame_wait() -> std::result::Result<(), i32> {
    let (now, generation) = monotonic()?;
    let started = FRAME_2D.try_lock().ok_or(-3)?.last_frame_us;
    let deadline = started.saturating_mul(1000).saturating_add(16_666_667);
    if now < deadline {
        wait_until(deadline, generation)?;
    }
    Ok(())
}

pub fn draw_clear(rgba: u32) -> bool {
    let Some(mut frame) = FRAME_2D.try_lock() else {
        return false;
    };
    for draw in frame.draws.drain(..) {
        if !draw.solid && image_release(draw.image).is_err() {
            return false;
        }
    }
    frame.clear = rgba;
    true
}

pub fn draw_rect(x: f32, y: f32, w: f32, h: f32, rgba: u32) -> bool {
    frame_draw_solid([x, y, w, h], rgba, false)
}

pub fn draw_image(x: f32, y: f32, w: f32, h: f32, pw: u32, ph: u32, pixels: &[u8]) -> bool {
    frame_draw_image([x, y, w, h], [pw, ph], pixels, false)
}

pub fn draw_image_linear(x: f32, y: f32, w: f32, h: f32, pw: u32, ph: u32, pixels: &[u8]) -> bool {
    frame_draw_image([x, y, w, h], [pw, ph], pixels, true)
}

fn frame_draw_image(
    [x, y, w, h]: [f32; 4],
    [pw, ph]: [u32; 2],
    pixels: &[u8],
    linear: bool,
) -> bool {
    if pw > 512
        || ph > 512
        || ![x, y, w, h].iter().all(|value| value.is_finite())
        || w <= 0.0
        || h <= 0.0
    {
        return false;
    }
    let Some(mut frame) = FRAME_2D.try_lock() else {
        return false;
    };
    if frame.draws.len() >= 4096 {
        return false;
    }
    let [left, top, scale] = frame.transform;
    let rect = [left + x * scale, top + y * scale, w * scale, h * scale];
    let Ok(image) = image_create(pw, ph, pixels) else {
        return false;
    };
    let clip = frame.clip;
    frame.draws.push(FrameDraw {
        image,
        solid: false,
        rect,
        linear,
        clip,
        circle: false,
        straight: false,
    });
    true
}

fn frame_asset_grant() -> Option<u64> {
    grants()
        .ok()?
        .into_iter()
        .find(|grant| grant.kind == 1)
        .map(|grant| grant.id)
}

pub fn asset_read(name: &str, offset: u32, out: &mut [u8]) -> Option<u32> {
    if name.is_empty() || name.len() > 1024 || out.len() > 65_536 {
        return None;
    }
    let file = file_open(frame_asset_grant()?, false, name).ok()?;
    let len = file_read(file, u64::from(offset), out).ok();
    file_close(file).ok()?;
    u32::try_from(len?).ok()
}

pub fn draw_asset_image(name: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
    frame_draw_asset(name, [x, y, w, h], false, false)
}

pub fn draw_asset_image_linear(name: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
    frame_draw_asset(name, [x, y, w, h], true, false)
}

pub fn draw_asset_image_linear_straight(name: &str, x: f32, y: f32, w: f32, h: f32) -> bool {
    frame_draw_asset(name, [x, y, w, h], true, true)
}

pub fn draw_clip(x: f32, y: f32, w: f32, h: f32) -> bool {
    let Some(mut frame) = FRAME_2D.try_lock() else {
        return false;
    };
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w < 0.0 || h < 0.0 {
        return false;
    }
    let [left, top, scale] = frame.transform;
    frame.clip = Some([left + x * scale, top + y * scale, w * scale, h * scale]);
    true
}

pub fn draw_clip_reset() -> bool {
    let Some(mut frame) = FRAME_2D.try_lock() else {
        return false;
    };
    frame.clip = None;
    true
}

pub fn draw_circle(x: f32, y: f32, radius: f32, rgba: u32) -> bool {
    let diameter = radius * 2.0;
    frame_draw_solid([x - radius, y - radius, diameter, diameter], rgba, true)
}

fn frame_draw_solid([x, y, w, h]: [f32; 4], rgba: u32, circle: bool) -> bool {
    if ![x, y, w, h].iter().all(|value| value.is_finite()) || w <= 0.0 || h <= 0.0 {
        return false;
    }
    let Some(mut frame) = FRAME_2D.try_lock() else {
        return false;
    };
    if frame.draws.len() >= 4096 {
        return false;
    }
    let [left, top, scale] = frame.transform;
    let clip = frame.clip;
    frame.draws.push(FrameDraw {
        image: u64::from(rgba),
        solid: true,
        rect: [left + x * scale, top + y * scale, w * scale, h * scale],
        linear: false,
        clip,
        circle,
        straight: false,
    });
    true
}

fn frame_draw_asset(name: &str, [x, y, w, h]: [f32; 4], linear: bool, straight: bool) -> bool {
    if name.is_empty()
        || name.len() > 1024
        || ![x, y, w, h].iter().all(|value| value.is_finite())
        || w <= 0.0
        || h <= 0.0
    {
        return false;
    }
    let Some(mut frame) = FRAME_2D.try_lock() else {
        return false;
    };
    if frame.draws.len() >= 4096 {
        return false;
    }
    let Some(grant) = frame_asset_grant() else {
        return false;
    };
    let mut request = grant.to_le_bytes().to_vec();
    request.extend(name.as_bytes());
    let mut reply = [0; 8];
    if call(69, &request, &mut reply) != Ok(8) {
        return false;
    }
    let [left, top, scale] = frame.transform;
    let clip = frame.clip;
    frame.draws.push(FrameDraw {
        image: u64::from_le_bytes(reply),
        solid: false,
        rect: [left + x * scale, top + y * scale, w * scale, h * scale],
        linear,
        clip,
        circle: false,
        straight,
    });
    true
}

fn frame_save_grant() -> Option<u64> {
    grants()
        .ok()?
        .into_iter()
        .find(|grant| grant.kind == 2)
        .map(|grant| grant.id)
}

pub fn save_size() -> Option<u32> {
    let grant = frame_save_grant()?;
    if !file_exists(grant, "tick-save").ok()? {
        return Some(0);
    }
    let file = file_open(grant, false, "tick-save").ok()?;
    let size = file_size(file)
        .ok()
        .and_then(|size| u32::try_from(size).ok());
    file_close(file).ok()?;
    size
}

pub fn save_read(offset: u32, out: &mut [u8]) -> Option<u32> {
    let file = file_open(frame_save_grant()?, false, "tick-save").ok()?;
    let size = file_read(file, u64::from(offset), out)
        .ok()
        .and_then(|size| u32::try_from(size).ok());
    file_close(file).ok()?;
    size
}

pub fn save_write(bytes: &[u8]) -> bool {
    if bytes.len() > 1024 * 1024 {
        return false;
    }
    let Some(grant) = frame_save_grant() else {
        return false;
    };
    const TEMP: &str = "tick-save.pending";
    if file_exists(grant, TEMP) == Ok(true) && file_remove(grant, TEMP).is_err() {
        return false;
    }
    let Ok(file) = file_create_new(grant, TEMP) else {
        return false;
    };
    let written = file_write(file, 0, bytes);
    let closed = file_close(file);
    written
        .and(closed)
        .and_then(|()| file_replace(grant, TEMP, "tick-save", true))
        .is_ok()
}

// Match the tick API's ordered chunk contract. Publish only the complete
// stream through the same capability-relative atomic replacement as save_write.
static SAVE_STREAM: GameState<Option<(u32, Vec<u8>)>> = GameState::new(None);

pub fn save_chunk(offset: u32, total: u32, bytes: &[u8]) -> bool {
    let Some(mut pending) = SAVE_STREAM.try_lock() else {
        return false;
    };
    if total > 1024 * 1024
        || bytes.len() > 65_536
        || u64::from(offset) + bytes.len() as u64 > u64::from(total)
    {
        *pending = None;
        return false;
    }
    if offset == 0 {
        *pending = Some((total, Vec::new()));
    }
    let Some((expected, staged)) = pending.as_mut() else {
        return false;
    };
    if *expected != total || staged.len() != offset as usize {
        *pending = None;
        return false;
    }
    staged.extend_from_slice(bytes);
    if staged.len() != total as usize {
        return true;
    }
    let Some((_, completed)) = pending.take() else {
        return false;
    };
    save_write(&completed)
}

pub fn random_u64() -> u64 {
    let mut reply = [0; 8];
    if call(68, &[], &mut reply) != Ok(8) {
        panic!("GamePKG randomness is unavailable");
    }
    u64::from_le_bytes(reply)
}

fn frame_words(operation: u32, values: &[u32], payload: &[u8]) -> Option<u32> {
    let mut request = Vec::with_capacity(values.len() * 4 + payload.len());
    for value in values {
        request.extend(value.to_le_bytes());
    }
    request.extend_from_slice(payload);
    let mut out = [0; 4];
    (call(operation, &request, &mut out).ok()? == 4).then_some(u32::from_le_bytes(out))
}

pub fn window_control(operation: u32, value: u32) -> bool {
    frame_words(71, &[operation, value], &[]) == Some(1)
}

pub fn window_preview_size(w: u32, h: u32) -> bool {
    w <= 65535 && h <= 65535 && window_control(5, w | (h << 16))
}

pub fn window_revert_size() -> bool {
    window_control(6, 0)
}
pub fn window_keep_size() -> bool {
    window_control(7, 0)
}
pub fn window_preview_active() -> bool {
    window_control(8, 0)
}
pub fn achievement_unlock(index: u32) -> bool {
    frame_words(73, &[index], &[]) == Some(1)
}

fn effect_call(operation: u32, name: &str, value: u32) -> bool {
    frame_words(72, &[operation, value], name.as_bytes()) == Some(1)
}

pub fn effect_play(name: &str) -> bool {
    name.len() <= 1024 && effect_call(0, name, 0)
}
pub fn effect_volume(volume: u32) -> bool {
    volume <= 128 && effect_call(1, "", volume)
}
pub fn audio_submit(samples: &[i16]) -> bool {
    samples.len() <= 1600 && audio(samples, 1).is_ok()
}
fn rom_grant(index: usize) -> Option<u64> {
    grants()
        .ok()?
        .into_iter()
        .filter(|g| g.kind == 3)
        .nth(index)
        .map(|g| g.id)
}
pub fn rom_count() -> usize {
    grants().map_or(0, |g| g.iter().filter(|g| g.kind == 3).count())
}
pub fn rom_size_at(index: usize) -> Option<u64> {
    file_size(rom_grant(index)?).ok()
}
pub fn rom_read_at(index: usize, offset: u64, out: &mut [u8]) -> Option<usize> {
    file_read(rom_grant(index)?, offset, out).ok()
}
pub fn rom_size() -> Option<u64> {
    rom_size_at(0)
}
pub fn rom_read(offset: u64, out: &mut [u8]) -> Option<usize> {
    rom_read_at(0, offset, out)
}
pub const LEFT: u32 = 1;
pub const RIGHT: u32 = 1 << 1;
pub const UP: u32 = 1 << 2;
pub const DOWN: u32 = 1 << 3;
pub const B: u32 = 1 << 4;
pub const Y: u32 = 1 << 5;
pub const START: u32 = 1 << 6;
pub const SELECT: u32 = 1 << 7;
pub const A: u32 = 1 << 16;
pub const X: u32 = 1 << 17;
pub const L: u32 = 1 << 18;
pub const R: u32 = 1 << 19;
pub const PRESSED_MASK: u32 = 0x000f00ff;
pub const HELD_MASK: u32 = 0x00f0ff00;

/// True on the tick when any selected button is first pressed.
pub fn pressed(input: u32, buttons: u32) -> bool {
    input & buttons & PRESSED_MASK != 0
}

/// Convert press bits to corresponding held bits; ignore undefined bits.
pub fn held_bits(buttons: u32) -> u32 {
    ((buttons & 0xff) << 8) | ((buttons & 0x000f0000) << 4)
}

/// True while any selected button is held, regardless of input device.
pub fn held(input: u32, buttons: u32) -> bool {
    input & held_bits(buttons) != 0
}

pub const HELD_LEFT: u32 = LEFT << 8;
pub const HELD_RIGHT: u32 = RIGHT << 8;
pub const HELD_UP: u32 = UP << 8;
pub const HELD_DOWN: u32 = DOWN << 8;
pub const HELD_START: u32 = START << 8;
fn __gamepkg_network_call(
    operation: u32,
    request: &[u8],
    reply: &mut [u8],
) -> Result<u32, NetworkError> {
    network(operation, request, reply)
        .map(|n| n as u32)
        .map_err(|code| match code {
            -2 => NetworkError::Pending,
            -1 | -4 => NetworkError::PermissionDenied,
            _ => NetworkError::Failed,
        })
}
/// Networking is asynchronous and controlled by the signed on/off permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkError {
    PermissionDenied,
    Pending,
    Failed,
}
fn __gamepkg_network_number(operation: u32, input: &[u8]) -> Result<u32, NetworkError> {
    let mut bytes = [0u8; 4];
    let n = __gamepkg_network_call(operation, input, &mut bytes)?;
    if n != 4 {
        return Err(NetworkError::Failed);
    }
    Ok(u32::from_le_bytes(bytes))
}
/// Starts or polls a cached HTTPS GET; a failed request can be retried later.
pub fn network_request(url: &str, output: &mut [u8]) -> Result<u32, NetworkError> {
    __gamepkg_network_call(9, url.as_bytes(), output)
}
pub fn https_get(url: &str) -> Result<u32, NetworkError> {
    __gamepkg_network_number(0, url.as_bytes())
}
pub fn network_poll(handle: u32, output: &mut [u8]) -> Result<u32, NetworkError> {
    __gamepkg_network_call(1, &handle.to_le_bytes(), output)
}
pub fn tcp_connect(endpoint: &str) -> Result<u32, NetworkError> {
    __gamepkg_network_number(2, endpoint.as_bytes())
}
pub fn udp_connect(endpoint: &str) -> Result<u32, NetworkError> {
    __gamepkg_network_number(3, endpoint.as_bytes())
}
pub fn network_send(handle: u32, bytes: &[u8]) -> Result<u32, NetworkError> {
    if bytes.len() > 65536 {
        return Err(NetworkError::PermissionDenied);
    }
    let mut request = handle.to_le_bytes().to_vec();
    request.extend_from_slice(bytes);
    __gamepkg_network_number(4, &request)
}
pub fn network_receive(handle: u32, output: &mut [u8]) -> Result<u32, NetworkError> {
    __gamepkg_network_call(5, &handle.to_le_bytes(), output)
}
pub fn network_close(handle: u32) -> bool {
    __gamepkg_network_call(6, &handle.to_le_bytes(), &mut []) == Ok(0)
}
pub fn tcp_listen(endpoint: &str) -> Result<u32, NetworkError> {
    __gamepkg_network_number(7, endpoint.as_bytes())
}
pub fn tcp_accept(listener: u32) -> Result<u32, NetworkError> {
    __gamepkg_network_number(8, &listener.to_le_bytes())
}
