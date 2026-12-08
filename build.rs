//! Embeds the application icon (`assets/icon.ico`) into the Windows executable.
//!
//! The icon file is turned into a compiled resource (`.res`) here and handed to the MSVC
//! linker, which accepts `.res` files directly — no resource compiler or extra crate needed.
//! Regenerate the icon with `cargo run --example make_icon`.

use std::io::Write;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "msvc" {
        return;
    }
    let ico = match std::fs::read("assets/icon.ico") {
        Ok(b) => b,
        Err(_) => {
            println!("cargo:warning=assets/icon.ico not found; the executable will have no icon");
            return;
        }
    };
    let res = match ico_to_res(&ico) {
        Some(r) => r,
        None => {
            println!("cargo:warning=assets/icon.ico could not be read; the executable will have no icon");
            return;
        }
    };
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app_icon.res");
    std::fs::write(&out, res).expect("write app_icon.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

/// One resource entry of a `.res` file (type and name given as ordinals).
fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let w = |o: &mut Vec<u8>, b: &[u8]| o.write_all(b).unwrap();
    w(out, &(data.len() as u32).to_le_bytes()); // DataSize
    w(out, &32u32.to_le_bytes()); // HeaderSize
    w(out, &[0xFF, 0xFF]);
    w(out, &kind.to_le_bytes()); // TYPE
    w(out, &[0xFF, 0xFF]);
    w(out, &id.to_le_bytes()); // NAME
    w(out, &0u32.to_le_bytes()); // DataVersion
    w(out, &0x1010u16.to_le_bytes()); // MemoryFlags: MOVEABLE | DISCARDABLE
    w(out, &0x0409u16.to_le_bytes()); // LanguageId: en-US
    w(out, &0u32.to_le_bytes()); // Version
    w(out, &0u32.to_le_bytes()); // Characteristics
    w(out, data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// Convert an .ico file into a .res holding one RT_ICON per image and an RT_GROUP_ICON (id 1).
fn ico_to_res(ico: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |o: usize| ico.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| ico.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return None;
    }
    let count = u16_at(4)? as usize;
    if count == 0 {
        return None;
    }
    let mut out = vec![];
    // a .res file starts with an empty entry
    entry(&mut out, 0, 0, &[]);
    let mut group = vec![];
    group.write_all(&0u16.to_le_bytes()).unwrap();
    group.write_all(&1u16.to_le_bytes()).unwrap();
    group.write_all(&(count as u16).to_le_bytes()).unwrap();
    for i in 0..count {
        let e = 6 + i * 16;
        let head = ico.get(e..e + 8)?; // width, height, colours, reserved, planes, bit count
        let size = u32_at(e + 8)? as usize;
        let offset = u32_at(e + 12)? as usize;
        let data = ico.get(offset..offset + size)?;
        let id = (i + 1) as u16;
        entry(&mut out, RT_ICON, id, data);
        group.write_all(head).unwrap();
        group.write_all(&(size as u32).to_le_bytes()).unwrap();
        group.write_all(&id.to_le_bytes()).unwrap();
    }
    entry(&mut out, RT_GROUP_ICON, 1, &group);
    Some(out)
}
