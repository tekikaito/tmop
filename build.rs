//! Gives TMOP.exe its icon (Explorer, shortcuts) and its version resource (*Properties →
//! Details*; the code signing service checks product name and version, #436) on MSVC targets:
//! `assets/icon/tmop.ico` is repacked into a compiled resource file (`.res`, RT_ICON images plus
//! an RT_GROUP_ICON), an RT_VERSION built from the Cargo.toml version is added, and the file is
//! handed to the linker, which accepts `.res` inputs directly. No resource compiler needed.

use std::path::PathBuf;

const ICO: &str = "assets/icon/tmop.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICO}");
    println!("cargo:rerun-if-changed=build.rs");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|o| o == "windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
    if !(windows && msvc) {
        return;
    }
    let ico = std::fs::read(ICO).expect("read the icon");
    let res = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("tmop.res");
    std::fs::write(&res, resources(&ico)).expect("write the resource file");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// One resource entry with an ordinal type and name, neutral language, data padded to 4 bytes.
fn entry(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(kind.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(id.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // data version
    out.extend(flags.to_le_bytes());
    out.extend(0u16.to_le_bytes()); // language neutral
    out.extend(0u32.to_le_bytes()); // version
    out.extend(0u32.to_le_bytes()); // characteristics
    out.extend(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// A `.res` holding every image of `ico` as RT_ICON 1..n, the group as RT_GROUP_ICON 1 and the
/// version resource.
fn resources(ico: &[u8]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    assert!(ico.len() >= 6 && u16_at(ico, 0) == 0 && u16_at(ico, 2) == 1, "not an .ico");
    let count = u16_at(ico, 4) as usize;
    let mut out = Vec::new();
    entry(&mut out, 0, 0, 0, &[]);
    let mut group = Vec::new();
    group.extend([0, 0, 1, 0]);
    group.extend((count as u16).to_le_bytes());
    for i in 0..count {
        let e = 6 + 16 * i;
        let (len, offset) = (u32_at(ico, e + 8) as usize, u32_at(ico, e + 12) as usize);
        let id = i as u16 + 1;
        entry(&mut out, RT_ICON, id, 0x1010, &ico[offset..offset + len]);
        group.extend(&ico[e..e + 12]); // size, colours, reserved, planes, bit count, bytes
        group.extend(id.to_le_bytes());
    }
    entry(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    const RT_VERSION: u16 = 16;
    entry(&mut out, RT_VERSION, 1, 0x0030, &version_info());
    out
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect()
}

fn pad(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// One node of a version resource: length, value length, type (1 text, 0 binary), key, value and
/// child nodes, each part starting on a 4 byte boundary. A text value counts in characters, a
/// binary one in bytes.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let value_len = if text { value.len() / 2 } else { value.len() };
    let mut out = vec![0, 0];
    out.extend((value_len as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16z(key));
    pad(&mut out);
    out.extend(value);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let len = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&len);
    out
}

/// The VS_VERSIONINFO of TMOP.exe. The version is the one in Cargo.toml.
fn version_info() -> Vec<u8> {
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let number = |name: &str| u32::from(env(name).parse::<u16>().expect("a version number up to 65535"));
    let version = env("CARGO_PKG_VERSION");
    let ms = number("CARGO_PKG_VERSION_MAJOR") << 16 | number("CARGO_PKG_VERSION_MINOR");
    let ls = number("CARGO_PKG_VERSION_PATCH") << 16;
    let prerelease = if env("CARGO_PKG_VERSION_PRE").is_empty() { 0 } else { 0x2 };

    // VS_FIXEDFILEINFO: signature, structure version, file and product version, flags mask,
    // flags, OS (VOS_NT_WINDOWS32), type (VFT_APP), subtype, date.
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x0001_0000, ms, ls, ms, ls, 0x3F, prerelease, 0x0004_0004, 1, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "tekikaito"),
        ("FileDescription", "TMOP \u{2013} Task Manager OverPowered"),
        ("FileVersion", &version),
        ("InternalName", "TMOP"),
        ("LegalCopyright", "Copyright (c) tekikaito"),
        ("OriginalFilename", "TMOP.exe"),
        ("ProductName", "TMOP"),
        ("ProductVersion", &version),
    ]
    .into_iter()
    .map(|(key, value)| node(key, true, &utf16z(value), &[]))
    .collect();
    // US English, Unicode: the table's name and the Translation value say the same.
    let table = node("040904b0", true, &[], &strings);
    let translation = node("Translation", false, &[0x09, 0x04, 0xB0, 0x04], &[]);
    node(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[node("StringFileInfo", true, &[], &[table]), node("VarFileInfo", true, &[], &[translation])],
    )
}
