// A verified packaged PNG supplies the sprite pixels.
fn update(input: u32, state: u64) -> u64 {
    let mut x = if state == 0 { 64 } else { state as u32 };
    if input & gamepkg::HELD_LEFT != 0 { x = x.saturating_sub(4); }
    if input & gamepkg::HELD_RIGHT != 0 { x = (x + 4).min(256); }
    gamepkg::draw_clear(0x10171dff);
    let _ = (gamepkg::draw_asset_image("sprite.png", x as f32, 64.0, 384.0, 352.0));
    x.max(1) as u64
}

pub fn game_main() {
    let mut state = 0u64;
    let mut previous_pad = 0u32;
    while let Ok(Some(_)) = gamepkg::frame_begin() {
        let input = gamepkg::frame_input(&mut previous_pad);
        state = update(input, state);
        if gamepkg::frame_present().is_err() || gamepkg::frame_wait().is_err() { break; }
    }
}
