#[cfg(all(feature = "gui", any(target_os = "linux", windows)))]
use gamepkg::{archive::Package, pack::pack, registry, verify::verify_embedded};
use std::fs;
#[cfg(all(feature = "gui", any(target_os = "linux", windows)))]
use std::path::Path;
#[cfg(all(feature = "gui", any(target_os = "linux", windows)))]
#[path = "support/main_services.rs"]
mod main_services;
#[cfg(all(feature = "gui", any(target_os = "linux", windows)))]
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for item in fs::read_dir(from).unwrap() {
        let item = item.unwrap();
        if item.file_type().unwrap().is_dir() {
            copy(&item.path(), &to.join(item.file_name()));
        } else {
            fs::copy(item.path(), to.join(item.file_name())).unwrap();
        }
    }
}
#[cfg(all(feature = "gui", any(target_os = "linux", windows)))]
#[test]
fn play_history_achievements_and_storage_survive_sessions() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/minimal"),
        &source,
    );
    let file = source.join("manifest.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file,format!("{text}\n[[achievements]]\nid='first_step'\ntitle='First step'\ndescription='Start playing'\n")).unwrap();
    let package = temp.path().join("game.gamepkg");
    pack(&source, &package, &[4; 32]).unwrap();
    let manifest = verify_embedded(&mut Package::open(&package).unwrap()).unwrap();
    let root = temp.path().join("library");
    registry::install(&root, &package, true).unwrap();
    fs::write(root.join("unrelated-broken.gamepkg"), b"damaged").unwrap();
    let mut host =
        gamepkg::port_host::owner::session(&manifest, main_services::Output, Default::default())
            .unwrap();
    host.call(40, &[], 40).unwrap();
    assert_eq!(
        host.call(73, &u32::MAX.to_le_bytes(), 4).unwrap(),
        0u32.to_le_bytes()
    );
    assert_eq!(
        host.call(73, &0u32.to_le_bytes(), 4).unwrap(),
        1u32.to_le_bytes()
    );
    assert!(host.take_achievements().is_empty());
    host.call(70, &[0; 8], 0).unwrap();
    let committed = host.take_achievements();
    assert_eq!(committed, [0]);
    let mut history =
        gamepkg::progress::Session::open(&root, &manifest.id, &manifest.creator_key).unwrap();
    history.start();
    std::thread::sleep(std::time::Duration::from_millis(30));
    history
        .tick(
            &committed
                .iter()
                .map(|i| manifest.achievements[*i as usize].id.clone())
                .collect::<Vec<_>>(),
        )
        .unwrap();
    history.finish().unwrap();
    let record = gamepkg::progress::load(&root, &manifest.id, &manifest.creator_key).unwrap();
    assert!(record.played_ms >= 20);
    assert_eq!(record.unlocked.len(), 1);
    let timestamp = record.unlocked["first_step"];
    let mut history =
        gamepkg::progress::Session::open(&root, &manifest.id, &manifest.creator_key).unwrap();
    history.start();
    history.tick(&["first_step".into()]).unwrap();
    history.finish().unwrap();
    assert_eq!(
        gamepkg::progress::load(&root, &manifest.id, &manifest.creator_key)
            .unwrap()
            .unlocked["first_step"],
        timestamp
    );
    assert_eq!(
        gamepkg::progress::load(&root, &manifest.id, "other-creator")
            .unwrap()
            .played_ms,
        0
    );
    let usage = gamepkg::storage::usage(&root, &manifest).unwrap();
    assert_eq!(
        usage.package_bytes,
        fs::metadata(root.join(format!("{}.gamepkg", manifest.id)))
            .unwrap()
            .len()
    );
    assert_eq!(usage.built_bytes, 0);
    assert!(usage.estimated_bytes.is_none());
    let mut estimated = manifest.clone();
    estimated.limits.recommended_storage_bytes = Some(1);
    assert_eq!(
        gamepkg::storage::usage(&root, &estimated)
            .unwrap()
            .estimated_bytes,
        Some(usage.package_bytes)
    );
    assert!(gamepkg::storage::total(&root).unwrap() >= usage.package_bytes + usage.built_bytes);
    let history_path = fs::read_dir(root.join("progress"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "json"))
        .unwrap();
    let history_bytes = fs::read(&history_path).unwrap();
    fs::write(&history_path, b"corrupt history").unwrap();
    let listed = std::process::Command::new(env!("CARGO_BIN_EXE_gamepkg"))
        .env("GAMEPKG_HOME", &root)
        .arg("list")
        .output()
        .unwrap();
    assert!(listed.status.success());
    let text = String::from_utf8(listed.stdout).unwrap();
    assert!(text.contains("unavailable") && text.contains(&manifest.id));
    fs::write(&history_path, history_bytes).unwrap();
    // A trap must not unlock anything, even if the guest called the API first.
    let other_root = temp.path().join("trapped");
    registry::install(&other_root, &package, true).unwrap();
    let mut trapped =
        gamepkg::port_host::owner::session(&manifest, main_services::Output, Default::default())
            .unwrap();
    trapped.call(40, &[], 40).unwrap();
    trapped.call(73, &0u32.to_le_bytes(), 4).unwrap();
    assert!(trapped.take_achievements().is_empty());
    // A real guest traps without submitting its staged frame; the session is discarded.
    assert!(main_services::guest("unreachable")
        .run(move |op, r, c| trapped.call(op, r, c))
        .is_err());
    assert!(
        gamepkg::progress::load(&other_root, &manifest.id, &manifest.creator_key)
            .unwrap()
            .unlocked
            .is_empty()
    );
}
#[test]
fn achievement_manifest_rejects_duplicates_and_invalid_identifiers() {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/legacy-minimal/manifest.toml"
    ))
    .unwrap();
    for suffix in ["[[achievements]]\nid='../escape'\ntitle='x'\ndescription='x'", "[[achievements]]\nid='same'\ntitle='x'\ndescription='x'\n[[achievements]]\nid='same'\ntitle='y'\ndescription='y'"] { assert!(gamepkg::manifest::Manifest::parse(format!("{text}\n{suffix}").as_bytes()).is_err()); }
}
