fn probe_word(bytes: &[u8]) -> Result<u64, i32> {
    if bytes.len() != 8 { return Err(-1); }
    let mut raw = [0u8; 8];
    raw.copy_from_slice(bytes);
    Ok(u64::from_le_bytes(raw))
}
pub fn reviewed_worker(argument: u64) -> u64 {
    argument.wrapping_add(1)
}
fn configuration_probe() -> Result<(), i32> {
    let mut reply = [0u8; 32];
    if gamepkg::local_call(1, &[], &mut reply)? != 32 { return Err(-1); }
    let backing = probe_word(&reply[0..8])?;
    if probe_word(&reply[8..16])? != 65536
        || probe_word(&reply[24..32])? != 131072 { return Err(-1); }
    let mut commit = [0u8; 28];
    commit[..8].copy_from_slice(&u64::to_le_bytes(backing));
    commit[16..24].copy_from_slice(&u64::to_le_bytes(4096));
    commit[24..28].copy_from_slice(&u32::to_le_bytes(2));
    gamepkg::local_call(2, &commit, &mut [])?;
    let mut write = [0u8; 20];
    write[..8].copy_from_slice(&u64::to_le_bytes(backing));
    write[16..20].copy_from_slice(&[9, 8, 7, 6]);
    gamepkg::local_call(6, &write, &mut [])?;
    let mut read = [0u8; 20];
    read[..8].copy_from_slice(&u64::to_le_bytes(backing));
    read[16..20].copy_from_slice(&u32::to_le_bytes(4));
    let mut data = [0u8; 4];
    if gamepkg::local_call(5, &read, &mut data)? != 4 || data != [9, 8, 7, 6] { return Err(-1); }
    let mut spawn = [0u8; 16];
    spawn[4..12].copy_from_slice(&u64::to_le_bytes(41));
    let mut child = [0u8; 8];
    if gamepkg::local_call(10, &spawn, &mut child)? != 8 { return Err(-1); }
    let mut returned = [0u8; 8];
    for _ in 0..1000 {
        match gamepkg::local_call(11, &child, &mut returned) {
            Ok(8) => return if u64::from_le_bytes(returned) == 42 { Ok(()) } else { Err(-1) },
            Err(-2) => {
                let (now, generation) = gamepkg::monotonic()?;
                gamepkg::wait_until(now.saturating_add(1_000_000), generation)?;
            }
            Ok(_) => return Err(-1),
            Err(error) => return Err(error),
        }
    }
    Err(-2)
}
