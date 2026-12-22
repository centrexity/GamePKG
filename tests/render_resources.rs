use gamepkg::{
    drawing::Frame,
    manifest::{Manifest, RenderProfile},
};
use std::sync::Arc;
#[path = "support/drawing_main.rs"]
mod drawing_main;
use drawing_main::{image_draw, session};

fn text(large: bool) -> String {
    let text = include_str!("fixtures/legacy-minimal/manifest.toml").to_owned();
    if large {
        text.replace("[limits]", "[limits]\nrender_profile=\"large-images-v1\"")
            .replace(
                "recommended_memory_bytes = 8388608",
                "recommended_memory_bytes = 268435456",
            )
            .replace(
                "hard_memory_bytes = 16777216",
                "hard_memory_bytes = 268435456",
            )
    } else {
        text
    }
}

#[test]
fn only_the_explicit_signed_profile_can_select_larger_resources() {
    let standard = Manifest::parse(text(false).as_bytes()).unwrap();
    assert_eq!(standard.limits.render_profile, None);
    assert_eq!(standard.limits.web_asset_bytes(), 32 * 1048576);
    assert!(!toml::to_string(&standard)
        .unwrap()
        .contains("render_profile"));
    let large = Manifest::parse(text(true).as_bytes()).unwrap();
    assert_eq!(
        large.limits.render_profile,
        Some(RenderProfile::LargeImagesV1)
    );
    assert_eq!(large.limits.web_asset_bytes(), 128 * 1048576);
    assert!(toml::to_string(&large).unwrap().contains("large-images-v1"));
    for invalid in [
        text(true).replace("large-images-v1", "unlimited"),
        text(true).replace("large-images-v1", "large-images-v2"),
        text(true).replace(
            "hard_memory_bytes = 268435456",
            "hard_memory_bytes = 67108864",
        ),
        text(true).replace(
            "recommended_memory_bytes = 268435456",
            "recommended_memory_bytes = 67108864",
        ),
    ] {
        assert!(Manifest::parse(invalid.as_bytes()).is_err());
    }
    let original = format!(
        "native_services=true\n{}",
        include_str!("fixtures/legacy-minimal/manifest.toml")
    );
    Manifest::parse(original.as_bytes()).unwrap();
    let mut builtin: toml::Value = toml::from_str(&original).unwrap();
    builtin.as_table_mut().unwrap().insert(
        "builtin_engine".into(),
        toml::Value::String("port-owned-engine".into()),
    );
    builtin["limits"].as_table_mut().unwrap().insert(
        "render_profile".into(),
        toml::Value::String("large-images-v1".into()),
    );
    builtin["limits"]["hard_memory_bytes"] = toml::Value::Integer(268435456);
    builtin["limits"]["recommended_memory_bytes"] = toml::Value::Integer(268435456);
    let error = Manifest::parse(toml::to_string(&builtin).unwrap().as_bytes())
        .unwrap_err()
        .to_string();
    assert!(error.contains("source game"), "{error}");
    assert!(large.limits.ensure_render_memory(128 * 1048576).is_err());
    large.limits.ensure_render_memory(256 * 1048576).unwrap();
}

#[test]
fn extended_frames_charge_every_draw_and_clear_does_not_refund() {
    let image =
        Arc::new(gamepkg::drawing::image::Image::new(512, 512, &vec![17; 1048576]).unwrap());
    for (profile, limit) in [(None, 8), (Some(RenderProfile::LargeImagesV1), 32)] {
        let mut frame = Frame::for_profile(profile);
        for _ in 0..2 {
            for index in 0..limit {
                let accepted = match index % 4 {
                    0 => frame.image_arc(0., 0., 1., 1., image.clone(), false),
                    1 => frame.image_arc(0., 0., 1., 1., image.clone(), true),
                    2 => frame.straight_linear_image(0., 0., 1., 1., image.clone()),
                    _ => frame.shader_image(0, 1, image.as_ref().clone()),
                };
                assert!(accepted);
            }
            assert!(!frame.image_arc(0., 0., 1., 1., image.clone(), false));
            assert!(!frame.straight_linear_image(0., 0., 1., 1., image.clone()));
            assert!(!frame.shader_image(0, 1, image.as_ref().clone()));
            frame.clear(0);
            assert!(frame.commands.is_empty());
            assert!(!frame.image_arc(0., 0., 1., 1., image.clone(), false));
            frame.reset();
        }
        assert!(!frame.can_image(f32::NAN, 0., 1., 1., 4));
    }
    assert!(gamepkg::drawing::image::Image::new(513, 1, &vec![0; 513 * 4]).is_none());
}

#[test]
fn service_retained_image_budget_and_guest_memory_ceiling_are_enforced() {
    let (mut host, frames) = session();
    let mut pixels = [512u32.to_le_bytes(), 512u32.to_le_bytes()].concat();
    pixels.resize(8 + 1048576, 17);
    let mut retained = Vec::new();
    for _ in 0..128 {
        let reply = host.call(20, &pixels, 8).unwrap();
        retained.push(u64::from_le_bytes(reply.try_into().unwrap()));
    }
    assert_eq!(
        host.call(20, &pixels, 8),
        Err(gamepkg::port_host::Error::Busy)
    );
    let id = retained[0];
    let mut packet = [0u32.to_le_bytes(), 2u32.to_le_bytes()].concat();
    packet.extend(image_draw(id, u32::MAX, false, 0.));
    packet.extend(image_draw(id, u32::MAX, true, 1.));
    host.call(22, &packet, 0).unwrap();
    let frames = frames.lock().unwrap();
    let a = frames[0].draws[0].image.as_ref().unwrap();
    let b = frames[0].draws[1].image.as_ref().unwrap();
    assert!(Arc::ptr_eq(a, b));
    assert_eq!(a.rgba.len(), 1048576);
    assert_eq!(a.rgba[0], 17);
    drop(frames);
    for id in retained {
        host.call(21, &id.to_le_bytes(), 0).unwrap();
    }
    assert!(host.call(20, &pixels, 8).is_ok());
    let memory = wat::parse_str(
        r#"(module (memory (export "memory") 4096 4096) (func (export "game_service_entry")))"#,
    )
    .unwrap();
    assert!(gamepkg::port_host::wasm::Program::new(&memory, 128 * 1048576).is_err());
}
#[test]
fn adjacent_guest_images_share_only_exact_immutable_snapshots() {
    let (mut host, frames) = session();
    let mut bytes = [2u32.to_le_bytes(), 1u32.to_le_bytes()].concat();
    bytes.extend([0; 8]);
    let a = u64::from_le_bytes(host.call(20, &bytes, 8).unwrap().try_into().unwrap());
    bytes[15] = 255;
    let b = u64::from_le_bytes(host.call(20, &bytes, 8).unwrap().try_into().unwrap());
    let mut packet = [0u32.to_le_bytes(), 3u32.to_le_bytes()].concat();
    for (id, linear, x) in [(a, false, 0.), (a, true, 1.), (b, false, 2.)] {
        packet.extend(image_draw(id, u32::MAX, linear, x));
    }
    host.call(22, &packet, 0).unwrap();
    host.call(21, &a.to_le_bytes(), 0).unwrap();
    host.call(21, &b.to_le_bytes(), 0).unwrap();
    let frames = frames.lock().unwrap();
    let draws = &frames[0].draws;
    let first = draws[0].image.as_ref().unwrap();
    let second = draws[1].image.as_ref().unwrap();
    let changed = draws[2].image.as_ref().unwrap();
    assert!(Arc::ptr_eq(first, second));
    assert!(!Arc::ptr_eq(first, changed));
    assert!(!draws[0].linear);
    assert!(draws[1].linear);
    assert_eq!(first.rgba, [0; 8]);
    assert_eq!(changed.rgba, [0, 0, 0, 0, 0, 0, 0, 255]);
}

#[test]
fn unsigned_manifest_edits_cannot_grant_the_larger_profile() {
    use std::io::{Read, Write};
    let temp = tempfile::tempdir().unwrap();
    let recipe = temp.path().join("recipe");
    for (name, bytes) in [
        (
            "thumbnail.png",
            include_bytes!("fixtures/legacy-minimal/thumbnail.png") as &[u8],
        ),
        ("LICENSE", include_bytes!("fixtures/legacy-minimal/LICENSE")),
        (
            "CREDITS.md",
            include_bytes!("fixtures/legacy-minimal/CREDITS.md"),
        ),
        (
            "source/Cargo.toml",
            include_bytes!("fixtures/legacy-minimal/source/Cargo.toml"),
        ),
        (
            "source/Cargo.lock",
            include_bytes!("fixtures/legacy-minimal/source/Cargo.lock"),
        ),
        (
            "source/src/lib.rs",
            include_bytes!("fixtures/legacy-minimal/source/src/lib.rs"),
        ),
    ] {
        let output = recipe.join(name);
        std::fs::create_dir_all(output.parent().unwrap()).unwrap();
        std::fs::write(output, bytes).unwrap();
    }
    let standard = text(false)
        .replace(
            "recommended_memory_bytes = 8388608",
            "recommended_memory_bytes = 268435456",
        )
        .replace(
            "hard_memory_bytes = 16777216",
            "hard_memory_bytes = 268435456",
        );
    std::fs::write(recipe.join("manifest.toml"), standard).unwrap();
    let signed = temp.path().join("signed.gamepkg");
    gamepkg::pack::pack(&recipe, &signed, &[72; 32]).unwrap();
    gamepkg::verify::verify_embedded(&mut gamepkg::archive::Package::open(&signed).unwrap())
        .unwrap();
    let changed = temp.path().join("changed.gamepkg");
    let mut reader = zip::ZipArchive::new(std::fs::File::open(&signed).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&changed).unwrap());
    for index in 0..reader.len() {
        let mut file = reader.by_index(index).unwrap();
        let name = file.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == "manifest.toml" {
            let mut manifest: toml::Value =
                toml::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
            manifest["limits"].as_table_mut().unwrap().insert(
                "render_profile".into(),
                toml::Value::String("large-images-v1".into()),
            );
            bytes = toml::to_string(&manifest).unwrap().into_bytes();
            assert_eq!(
                Manifest::parse(&bytes).unwrap().limits.render_profile,
                Some(RenderProfile::LargeImagesV1)
            );
        }
        writer
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
    let error =
        gamepkg::verify::verify_embedded(&mut gamepkg::archive::Package::open(&changed).unwrap())
            .unwrap_err();
    assert!(format!("{error:#}").contains("signature"), "{error:#}");
}
