//! Build script for `sas-launcher`: embeds `assets/icon.ico` as the
//! program's icon (a `.res` made here, so no `rc.exe` is needed).

use std::path::{Path, PathBuf};

/// Builds a Win32 `.res` file containing `RT_ICON` (IDs `1..=N`) and
/// `RT_GROUP_ICON` (ID `1`) directly from a multi-size `.ico` file, so MSVC
/// `link.exe` embeds the application icon into `sas-launcher.exe` without requiring
/// `rc.exe` on `PATH`.
fn write_icon_res(ico_path: &Path, res_path: &Path) {
    let ico = std::fs::read(ico_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", ico_path.display()));
    assert!(ico.len() >= 6, "icon file too small: {}", ico_path.display());
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(reserved == 0 && ico_type == 1 && count > 0, "invalid ICO header");
    assert!(ico.len() >= 6 + count * 16, "truncated ICO directory");

    let mut res = Vec::with_capacity(ico.len() + 512);
    // Standard 32-byte empty resource header that starts every 32-bit `.res` file.
    res.extend_from_slice(&0u32.to_le_bytes()); // DataSize = 0
    res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize = 32
    res.extend_from_slice(&[0xff, 0xff, 0x00, 0x00]); // Type = 0
    res.extend_from_slice(&[0xff, 0xff, 0x00, 0x00]); // Name = 0
    res.extend_from_slice(&[0u8; 16]); // DataVersion, MemoryFlags, LanguageId, Version, Characteristics

    let push_entry = |buf: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]| {
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize for numeric Type + Name
        buf.extend_from_slice(&0xffffu16.to_le_bytes());
        buf.extend_from_slice(&res_type.to_le_bytes());
        buf.extend_from_slice(&0xffffu16.to_le_bytes());
        buf.extend_from_slice(&res_id.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
        buf.extend_from_slice(&0x1030u16.to_le_bytes()); // MOVEABLE | PURE | DISCARDABLE
        buf.extend_from_slice(&0x0409u16.to_le_bytes()); // en-US
        buf.extend_from_slice(&0u32.to_le_bytes()); // Version
        buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        buf.extend_from_slice(data);
        while !buf.len().is_multiple_of(4) {
            buf.push(0);
        }
    };

    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;

    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&ico[0..6]); // idReserved, idType, idCount

    for i in 0..count {
        let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        assert!(offset + size <= ico.len(), "ICO frame {i} out of bounds");
        let icon_id = (i + 1) as u16;
        push_entry(&mut res, RT_ICON, icon_id, &ico[offset..offset + size]);

        // GRPICONDIRENTRY: first 12 bytes match ICONDIRENTRY, followed by u16 nId.
        group.extend_from_slice(&entry[0..12]);
        group.extend_from_slice(&icon_id.to_le_bytes());
    }

    push_entry(&mut res, RT_GROUP_ICON, 1, &group);
    std::fs::write(res_path, &res)
        .unwrap_or_else(|e| panic!("writing {}: {e}", res_path.display()));
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows && msvc {
        let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let icon_res = out_dir.join("sas_launcher_icon.res");
        write_icon_res(&manifest_dir.join("assets/icon.ico"), &icon_res);
        println!("cargo:rustc-link-arg-bin=sas-launcher={}", icon_res.display());
    }
}
