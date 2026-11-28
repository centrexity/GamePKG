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
        let v2_state = [0u32; 226];
        let _ = gamepkg::j3d_material_identity_v2(0, &v2_state);
        let _ = gamepkg::j3d_material_create(&identity);
        let _ = gamepkg::j3d_material_recall(1);
        let _ = gamepkg::j3d_material_release(1);
        let _ = gamepkg::j3d_framebuffer_create(1, 1, 0);
        let _ = gamepkg::j3d_framebuffer_clear(1, 7, 0xffffffff, 1.0, 0);
        let v2_vertex = gamepkg::J3DVertexV2 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
            u: 0.0,
            v: 0.0,
            lod: 0.0,
            ndl: 1.0,
            fog: 0.0,
            color: 0xffffffff,
            nbt: 0,
        };
        let v2_texture = gamepkg::J3DTextureV2 {
            base: [0; 64],
            mip1: [0; 16],
            mip2: [0; 4],
            tlut_format: 0,
            tlut: Vec::new(),
        };
        let _ = gamepkg::j3d_raster_v2(1, 2, &[[v2_vertex; 3]], &[v2_texture], 7, 9);
        let _ = gamepkg::j3d_profile_v2(1);
        let _ = gamepkg::callback_register(1, 1);
        let _ = gamepkg::callback_capabilities();
        let _ = gamepkg::host_vi_state();
        let _ = gamepkg::host_ai_state();
        let _ = gamepkg::callback_drain(1, 40);
        let _ = gamepkg::callback_pcm_read(1, 1, 32);
        let _ = gamepkg::thp_read_stream_create(1, 0, 1, 512, 2, "clip.thp");
        let _ = gamepkg::thp_read_chunk(1, 512, 556);
        let _ = gamepkg::thp_read_status(1);
        let _ = gamepkg::thp_read_release(1);
        let font_rgba = [0u8; 4];
        let font_glyphs = [gamepkg::FontGlyphRecord {
            codepoint: 65,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            advance: 1,
            bearing_x: 0,
            bearing_y: 0,
        }];
        let font_kerns = [gamepkg::FontKernRecord {
            first: 65,
            second: 66,
            offset: -1,
        }];
        let atlas = gamepkg::FontAtlas {
            width: 1,
            height: 1,
            flags: 0,
            reserved: 0,
            rgba: &font_rgba,
            glyphs: &font_glyphs,
            kerns: &font_kerns,
        };
        let _ = gamepkg::font_atlas_create(&atlas);
        let _ = gamepkg::font_atlas_glyph(1, 65, 0, 28);
        let _ = gamepkg::font_atlas_measure(1, &[65, 66], 1);
        let _ = gamepkg::font_atlas_release(1);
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
