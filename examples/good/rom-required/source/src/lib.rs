// A player-supplied data file determines the first target. No ROM is bundled.
fn update(input: u32, state: u64) -> u64 {
    if state == 0 {
        let mut first = [0; 2];
        let size = gamepkg::rom_size().unwrap_or(0);
        let read = gamepkg::rom_read(0, &mut first).unwrap_or(0);
        let target_x = if read > 0 { first[0] % 16 } else { 2 };
        let target_y = if read > 1 { first[1] % 16 } else { 2 };
        return 8 | (8 << 8) | ((target_x as u64) << 16) | ((target_y as u64) << 24) | ((size as u64) << 32);
    }
    let mut x = (state as u8).min(15);
    let mut y = ((state >> 8) as u8).min(15);
    if input & 1 != 0 { x = x.saturating_sub(1); }
    if input & 2 != 0 { x = (x + 1).min(15); }
    if input & 4 != 0 { y = y.saturating_sub(1); }
    if input & 8 != 0 { y = (y + 1).min(15); }
    (state & !65535) | x as u64 | ((y as u64) << 8)
}

pub fn game_main() {
    let mut state = 0u64;
    let mut previous_pad = 0u32;
    while let Ok(Some(_)) = gamepkg::frame_begin() {
        let input = gamepkg::frame_input(&mut previous_pad);
        state = update(input, state);

        gamepkg::draw_clear(0x102336ff);
        for row in 0..16 {
            for col in 0..16 {
                gamepkg::draw_rect(80.0 + col as f32 * 30.0, row as f32 * 30.0, 29.0, 29.0, 0x17324aff);
            }
        }
        gamepkg::draw_rect(80.0 + ((state >> 16) & 15) as f32 * 30.0, ((state >> 24) & 15) as f32 * 30.0, 29.0, 29.0, 0xffcf5aff);
        gamepkg::draw_rect(80.0 + (state & 15) as f32 * 30.0, ((state >> 8) & 15) as f32 * 30.0, 29.0, 29.0, 0x64dcb4ff);
        if gamepkg::frame_present().is_err() || gamepkg::frame_wait().is_err() { break; }
    }
}
