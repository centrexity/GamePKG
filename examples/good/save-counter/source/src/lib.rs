// The score counts completed ticks across play sessions.
fn update(_: u32, _: u64) -> u64 {
    let mut bytes = [0; 4];
    let _ = gamepkg::save_read(0, &mut bytes);
    let count = u32::from_le_bytes(bytes).saturating_add(1);
    let _ = (gamepkg::save_write(&u32::to_le_bytes(count)));
    (count as u64) << 32 | 8 | (8 << 8) | (2 << 16) | (2 << 24)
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
