// A single service-based entry for both targets. No platform calls.
pub fn game_main() {
    let image = match gamepkg::image_create(1, 1, &[0, 205, 190, 255]) {
        Ok(image) => image,
        Err(_) => return,
    };
    let mut phase = 0u32;
    loop {
        let window = match gamepkg::window_state() {
            Ok(window) if !window.closed => window,
            _ => break,
        };
        let side = (phase / 60) % 4;
        let t = (phase % 60) as f32 / 60.0;
        let (dx, dy) = match side {
            0 => (-1.0 + 2.0 * t, -1.0),
            1 => (1.0, -1.0 + 2.0 * t),
            2 => (1.0 - 2.0 * t, 1.0),
            _ => (-1.0, 1.0 - 2.0 * t),
        };
        let size = (window.width.min(window.height) as f32 * 0.12).max(1.0);
        let x = window.width as f32 * 0.5 + dx * size * 2.0;
        let y = window.height as f32 * 0.5 + dy * size * 2.0;
        let draw = gamepkg::ImageDraw {
            image,
            rect: [x - size * 0.5, y - size * 0.5, size, size],
            linear: false,
            shader: None,
        };
        if gamepkg::present(0x17242dff, &[draw]).is_err() {
            break;
        }
        let (now, generation) = match gamepkg::monotonic() {
            Ok(value) => value,
            Err(_) => break,
        };
        if gamepkg::wait_until(now.saturating_add(16_666_667), generation).is_err() {
            break;
        }
        phase = phase.wrapping_add(1);
    }
    let _ = gamepkg::image_release(image);
}
