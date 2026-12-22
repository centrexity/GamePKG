use gamepkg::drawing::{Command, Frame, MAX_COMMANDS};
#[path = "support/drawing_main.rs"]
mod drawing_main;
use drawing_main::{image_draw, run, session, solid_frame};
#[test]
fn validates_coordinates_and_bounds_the_render_queue() {
    let mut frame = Frame::default();
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 100000.0] {
        assert!(!frame.rect(value, 0.0, 10.0, 10.0, 0));
        assert!(!frame.circle(0.0, 0.0, value, 0));
    }
    assert!(!frame.rect(0.0, 0.0, -1.0, 10.0, 0));
    for _ in 0..MAX_COMMANDS {
        assert!(frame.circle(10.0, 20.0, 5.0, 0x112233ff));
    }
    assert!(!frame.rect(0.0, 0.0, 10.0, 10.0, 0));
    assert_eq!(frame.commands.len(), MAX_COMMANDS);
    frame.reset();
    assert!(frame.commands.is_empty());
}
#[test]
fn game_main_controls_frames_and_traps_before_presentation_publish_nothing() {
    let (mut host, frames) = session();
    host.call(70, &solid_frame(1), 0).unwrap();
    {
        let frames = frames.lock().unwrap();
        assert_eq!(frames[0].clear, 0x102030ff);
        assert_eq!(frames[0].draws[0].solid, Some(0xabcdef12));
        assert_eq!(frames[0].draws[0].rect, [10., 20., 30., 40.]);
    }
    let (host, frames) = session();
    assert!(run("unreachable", host).is_err());
    assert!(frames.lock().unwrap().is_empty());
}

#[test]
fn deadlines_interrupt_infinite_invalid_draw_calls() {
    let (host, frames) = session();
    assert!(run(
        "(loop i32.const 70 i32.const 0 i32.const 4 i32.const 0 i32.const 0 call $call drop br 0)",
        host
    )
    .is_err());
    assert!(frames.lock().unwrap().is_empty());
}

#[test]
fn malicious_guest_cannot_exceed_host_draw_queue() {
    let (mut host, frames) = session();
    assert!(host.call(70, &solid_frame(4097), 0).is_err());
    let mut invalid = solid_frame(1);
    invalid[16..20].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(host.call(70, &invalid, 0).is_err());
    assert!(frames.lock().unwrap().is_empty());
    host.call(70, &solid_frame(4096), 0).unwrap();
    assert_eq!(frames.lock().unwrap()[0].draws.len(), 4096);
}

#[test]
fn shader_indices_and_command_budget_are_checked() {
    let mut frame = Frame::default();
    assert!(!frame.shader(-1, 2));
    assert!(!frame.shader(2, 2));
    assert!(!frame.shader(0, 0));
    for _ in 0..MAX_COMMANDS {
        assert!(frame.shader(1, 2));
    }
    assert!(!frame.shader(0, 2));
    frame.reset();
    assert!(frame.shader(0, 2));
    assert_eq!(frame.commands, vec![Command::Shader { index: 0 }]);
}
#[test]
fn raw_guest_cannot_draw_unprepared_shader() {
    let (mut host, frames) = session();
    let image = host
        .call(
            20,
            &[1u32.to_le_bytes(), 1u32.to_le_bytes(), [255; 4]].concat(),
            8,
        )
        .unwrap();
    let id = u64::from_le_bytes(image.try_into().unwrap());
    let mut packet = vec![0; 4];
    packet.extend(1u32.to_le_bytes());
    packet.extend(image_draw(id, 0, false, 0.));
    assert!(host.call(22, &packet, 0).is_err());
    assert!(frames.lock().unwrap().is_empty());
}

#[test]
fn sprite_queue_bounds_memory_and_resets_with_the_frame() {
    use gamepkg::drawing::image::Image;
    let mut frame = Frame::default();
    let pixels = vec![255; 512 * 512 * 4];
    for _ in 0..8 {
        assert!(frame.image(
            0.0,
            0.0,
            512.0,
            512.0,
            Image::new(512, 512, &pixels).unwrap()
        ));
    }
    assert!(!frame.image(0.0, 0.0, 1.0, 1.0, Image::new(1, 1, &[0; 4]).unwrap()));
    frame.reset();
    assert!(!frame.can_image(f32::NAN, 0.0, 1.0, 1.0, 4));
    assert!(!frame.can_image(0.0, 0.0, -1.0, 1.0, 4));
    assert!(frame.image(0.0, 0.0, 1.0, 1.0, Image::new(1, 1, &[0; 4]).unwrap()));
}
#[test]
fn linear_sprites_share_all_image_and_command_budgets_without_changing_nearest() {
    use gamepkg::drawing::image::Image;
    let mut frame = Frame::default();
    let image = Image::new(512, 512, &vec![255; 512 * 512 * 4]).unwrap();
    for _ in 0..4 {
        assert!(frame.linear_image(0.0, 0.0, 10.0, 10.0, image.clone()));
        assert!(frame.image(0.0, 0.0, 10.0, 10.0, image.clone()));
    }
    assert!(matches!(frame.commands[0], Command::LinearImage { .. }));
    assert!(matches!(frame.commands[1], Command::Image { .. }));
    assert!(!frame.linear_image(0.0, 0.0, 1.0, 1.0, image.clone()));
    frame.reset();
    assert!(!frame.linear_image(f32::NAN, 0.0, 1.0, 1.0, image.clone()));
    assert!(!frame.linear_image(0.0, 0.0, -1.0, 1.0, image.clone()));
    for _ in 0..MAX_COMMANDS {
        assert!(frame.linear_image(0.0, 0.0, 1.0, 1.0, Image::new(1, 1, &[0; 4]).unwrap()));
    }
    assert!(!frame.linear_image(0.0, 0.0, 1.0, 1.0, image));
}

#[test]
fn service_sprites_snapshot_pixels_and_reject_invalid_guest_ranges() {
    for (pointer, length, expected) in [(0, 12, 8), (65535, 12, -1), (-1, 12, -1), (0, 13, -1)] {
        let (host, frames) = session();
        let source = format!(
            r#"i32.const 20 i32.const {pointer} i32.const {length} i32.const 32 i32.const 8 call $call i32.const {expected} i32.ne if unreachable end"#
        );
        let body = if expected == 8 {
            source
                + r#"
          i32.const 8 i32.const 0 i32.store
          i32.const 64 i32.const 0 i32.store
          i32.const 68 i32.const 1 i32.store
          i32.const 72 i32.const 32 i64.load i64.store
          i32.const 80 i32.const 0 i32.store
          i32.const 84 i32.const 0 i32.store
          i32.const 88 f32.const 100 f32.store
          i32.const 92 f32.const 100 f32.store
          i32.const 96 i32.const 0 i32.store
          i32.const 100 i32.const -1 i32.store
          i32.const 22 i32.const 64 i32.const 40 i32.const 0 i32.const 0 call $call if unreachable end
        "#
        } else {
            source
        };
        run(&body, host).unwrap();
        let frames = frames.lock().unwrap();
        if expected == 8 {
            assert_eq!(
                frames[0].draws[0].image.as_ref().unwrap().rgba,
                [255, 0, 0, 255]
            );
        } else {
            assert!(frames.is_empty());
        }
    }
}

#[test]
fn shader_images_share_the_sprite_budget_and_validate_indices() {
    use gamepkg::drawing::image::Image;
    let image = Image::new(512, 512, &vec![255; 512 * 512 * 4]).unwrap();
    let mut frame = Frame::default();
    assert!(!frame.shader_image(-1, 1, image.clone()));
    assert!(!frame.shader_image(1, 1, image.clone()));
    for _ in 0..4 {
        assert!(frame.shader_image(0, 1, image.clone()));
        assert!(frame.image(0.0, 0.0, 1.0, 1.0, image.clone()));
    }
    assert!(!frame.shader_image(0, 1, image.clone()));
    assert!(!frame.image(0.0, 0.0, 1.0, 1.0, image.clone()));
    frame.reset();
    assert!(frame.shader_image(0, 1, image));
}
