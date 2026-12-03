//! windows/runner/Runner.rc: IDI_APP_ICON (101) is the executable's icon.
//! The offline cache has no resource compiler crate, so the .res file is
//! written here: the MSVC linker takes it directly, GNU ld after windres
//! turns it into a COFF object.
use std::{env, fs, path::PathBuf, process::Command};

const ICON: &str = "ui/icons/app_icon.ico";
const IDI_APP_ICON: u16 = 101;
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = fs::read(ICON).expect("read the application icon");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res = out.join("app_icon.res");
    fs::write(&res, resource_file(&ico)).expect("write the icon resource");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=flclash-rs={}", res.display());
        return;
    }
    let object = out.join("app_icon.o");
    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".into());
    let converted = Command::new(&windres)
        .args(["--input-format", "res", "--output-format", "coff", "--input"])
        .arg(&res)
        .arg("--output")
        .arg(&object)
        .status();
    match converted {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=flclash-rs={}", object.display());
        }
        // An icon is not worth failing the build over.
        result => println!("cargo:warning=未能用 {windres} 嵌入程序图标（{result:?}），可执行文件将使用默认图标"),
    }
}

/// A .res file holding every image of `ico` and the group that lists them.
fn resource_file(ico: &[u8]) -> Vec<u8> {
    let u16_at = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap());
    assert!(u16_at(0) == 0 && u16_at(2) == 1, "not an .ico file");
    let count = u16_at(4);
    // The leading empty entry marks a 32-bit resource file.
    let mut out = Vec::new();
    entry(&mut out, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&count.to_le_bytes());
    for index in 0..count {
        let at = 6 + 16 * index as usize;
        let (size, offset) = (u32_at(at + 8) as usize, u32_at(at + 12) as usize);
        entry(&mut out, RT_ICON, index + 1, &ico[offset..offset + size]);
        // GRPICONDIRENTRY: the ICONDIRENTRY with the image offset replaced by its id.
        group.extend_from_slice(&ico[at..at + 12]);
        group.extend_from_slice(&(index + 1).to_le_bytes());
    }
    entry(&mut out, RT_GROUP_ICON, IDI_APP_ICON, &group);
    out
}

/// RESOURCEHEADER with numeric type and name, then the data padded to 4 bytes.
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for value in [0xFFFF, kind, 0xFFFF, name] {
        out.extend_from_slice(&u16::to_le_bytes(value));
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    let flags: u16 = if kind == 0 { 0 } else { 0x1030 }; // MOVEABLE | PURE | DISCARDABLE
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // language neutral
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
