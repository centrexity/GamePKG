// The game owns the loop; shaders and resource layouts are signed in the manifest.
pub fn game_main() {
    let _ = show();
}
fn show() -> Result<(), i32> {
    let mut vertices = Vec::new();
    for [x, y, u, v] in [[-1.0f32, -1.0, 0.0, 1.0], [1.0, -1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0], [-1.0, 1.0, 0.0, 0.0]] {
        for word in [x, y, 0.5, 1.0, u, v] { vertices.extend(f32::to_le_bytes(word)); }
    }
    let mut indices = Vec::new();
    for word in [0u32, 1, 2, 0, 2, 3] { indices.extend(u32::to_le_bytes(word)); }
    let mut matrix = Vec::new();
    for i in 0..16 { matrix.extend(f32::to_le_bytes(if i % 5 == 0 { 1.0 } else { 0.0 })); }
    let vertex = gamepkg::buffer_create(0, &vertices)?;
    let index = gamepkg::buffer_create(1, &indices)?;
    let uniform = gamepkg::buffer_create(2, &matrix)?;
    let texture = gamepkg::texture_create(1, 1, 1, 1, false)?;
    let region = gamepkg::TextureRegion { mip: 0, layer: 0, x: 0, y: 0, width: 1, height: 1 };
    let textures = [gamepkg::TextureBinding { texture, sampler: 0 }];
    // Check permission and invalid payload/path behavior using the service API.
    let mut bytes = [0u8; 4];
    if gamepkg::asset_read("../manifest.toml", 0, &mut bytes).is_some()
        || gamepkg::image_create(1, 1, &[0; 3]).is_ok()
        || gamepkg::audio_submit(&[0;1601])
        || gamepkg::audio_submit(&[100,-100]) == false
    { return Err(-1); }
    gamepkg::frame_begin()?;
    for name in ["../manifest.toml", "missing.png", "hello.txt"] {
        if gamepkg::draw_asset_image(name, 0.0, 0.0, 64.0, 64.0) { return Err(-1); }
    }
    if !gamepkg::draw_asset_image("texture.png", 0.0, 0.0, 64.0, 64.0) { return Err(-1); }
    gamepkg::draw_clear(0x000000ff);
    let mut previous_pad = 0;
    loop {
        let state = gamepkg::window_state()?;
        if state.closed { break; }
        let input = gamepkg::frame_input(&mut previous_pad);
        if state.width > 0 && state.height > 0 {
            let pixels = if input & gamepkg::HELD_RIGHT != 0 { [0,255,0,255] } else { [0,0,255,255] };
            gamepkg::texture_write(texture, region, &pixels)?;
            let draw = gamepkg::IndexedDraw {
                pipeline: if input & gamepkg::HELD_RIGHT != 0 { 1 } else { 0 },
                vertex, index, uniform, first_index: 0, index_count: 6, base_vertex: 0,
                scissor: [0, 0, state.width, state.height],
                textures: if input & gamepkg::HELD_RIGHT != 0 { &[] } else { &textures },
            };
            match gamepkg::draw_indexed(state.width, state.height, 0x000000ff, 1.0, &[draw]) {
                Ok(()) | Err(-2) => (),
                Err(error) => return Err(error),
            }
        }
        let (now, generation) = gamepkg::monotonic()?;
        gamepkg::wait_until(now.saturating_add(16_666_667), generation)?;
    }
    gamepkg::gpu_release(texture)?;
    for handle in [vertex,index,uniform] { gamepkg::gpu_release(handle)?; }
    Ok(())
}
