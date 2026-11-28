fn run() -> Result<(), i32> {
    let a = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let b = [10u32, 20, 30, 40, 50, 60, 70, 80];
    let wide = gamepkg::simd_u32x8_wrapping_sum(gamepkg::simd_u32x8_add(a, b));
    if wide != 396 {
        return Err(-3);
    }
    let weighted = gamepkg::simd_f32x4_sum(gamepkg::simd_f32x4_mul(
        [1.0, 2.0, 3.0, 4.0],
        [10.0, 20.0, 30.0, 40.0],
    ));
    if weighted != 300.0 {
        return Err(-3);
    }
    let float_wide = gamepkg::simd_f32x8_sum(gamepkg::simd_f32x8_add(
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
        [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0],
    ));
    if float_wide != 396.0 {
        return Err(-3);
    }
    gamepkg::diagnostic(1, 0x53494d44, &[u64::from(wide), 300, 396])?;
    // Compile the generated fidelity surface into the same dependency-free
    // guest. This branch is unreachable for reviewed data, so no extra service
    // call is made at runtime.
    if wide == u32::MAX {
        let identity = [3u8; 32];
        let _ = gamepkg::j3d_profile(&identity);
        let vertex = gamepkg::J3DVertex {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            u: 0.0,
            v: 0.0,
            lod: 0.0,
            ndl: 1.0,
            fog: 0.0,
            color: 0xffffffff,
            nbt: 0,
        };
        let _ = gamepkg::j3d_raster(&identity, 1, 1, 0, &[[vertex; 3]], &[]);
        let _ = gamepkg::present_configure(0, 3, 560, 3);
        let _ = gamepkg::present_query();
        let _ = gamepkg::present_advance(1);
        let _ = gamepkg::present_events();
        let _ = gamepkg::present_clear();
        let _ = gamepkg::rumble_stop(0, 1);
        let _ = gamepkg::jaudio_allocate(5, 0, 0, 0, 128, 128, 0);
        let _ = gamepkg::jaudio_stop(0);
        let _ = gamepkg::jaudio_voice_params(0, 0, 0, 128, 128, 0);
        let _ = gamepkg::jaudio_voice_automation(
            0,
            &[gamepkg::JAudioPoint {
                tick: 1,
                pitch: 0,
                pan: 0,
                volume: 128,
                expression: 128,
                filter: 0,
            }],
        );
        let _ = gamepkg::jaudio_bus_params(0, 0, 0, 128, 128, 0, 1, 0, 0, 0, None);
        let _ = gamepkg::jaudio_advance(1);
        let _ = gamepkg::jaudio_notify(1, 0, 32028);
        let _ = gamepkg::jaudio_disc_stream(false, 1);
        let _ = gamepkg::jaudio_events();
    }
    Ok(())
}
pub fn game_main() {
    let code = match run() {
        Ok(()) => 0u64,
        Err(code) => code as i64 as u64,
    };
    let _ = gamepkg::diagnostic(1, 0x53494dff, &[code]);
}
