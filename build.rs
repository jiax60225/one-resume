use std::{env, fs, path::PathBuf, process::Command};

// Win32 .res records with numeric type and name, aligned to DWORD boundaries.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for word in [0xffff, kind, 0xffff, id, 0, 0, 0, 0, 0, 0, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend(bytes);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo:rerun-if-changed=assets/one-resume.ico");
    let ico = include_bytes!("assets/one-resume.ico");
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut group = ico[..6].to_vec();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    for id in 1..=count {
        let entry = &ico[6 + (id as usize - 1) * 16..];
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        resource(&mut res, 3, id, &ico[start..start + size]); // RT_ICON
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, 14, 1, &group); // RT_GROUP_ICON
    let file = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icon.res");
    fs::write(&file, res).unwrap();
    // GNU ld requires a COFF object. Use Windows' .NET Framework converter.
    let input = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "gnu" {
        let obj = file.with_extension("obj");
        let tool = PathBuf::from(env::var_os("SystemRoot").unwrap())
            .join(r"Microsoft.NET\Framework64\v4.0.30319\cvtres.exe");
        let status = Command::new(tool)
            .args(["/NOLOGO", "/MACHINE:X64"])
            .arg(format!("/OUT:{}", obj.display()))
            .arg(file)
            .status()
            .expect("Windows x64 .NET Framework cvtres.exe required");
        assert!(status.success(), "icon resource conversion failed");
        obj
    } else {
        file
    };
    println!("cargo:rustc-link-arg={}", input.display());
}
