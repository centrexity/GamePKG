mod score;
mod movement;
mod rules { pub mod constants; }
fn update(input: u32, state: u64) -> u64 {
    let mut points = if state == 0 { score::initial() } else { (state >> 32) as u32 };
    let mut x = movement::next(input, (state & 15) as u32);
    if x == rules::constants::TARGET { points += 1; x = 0; }
    ((points as u64) << 32) | x as u64 | (5 << 8) | (10 << 16) | (5 << 24)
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
