use crate::ui::wide;
use std::{env, ptr::null_mut};
use windows_sys::Win32::System::Registry::*;
const RUN: *const u16 = windows_sys::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = windows_sys::w!("OneResume");
fn command() -> Result<Vec<u16>, ()> {
    let path = env::current_exe().map_err(|_| ())?;
    let text = path.to_str().ok_or(())?;
    let cmd = wide(&format!("\"{text}\" --tray"));
    if cmd.len() > 260 {
        return Err(());
    }
    Ok(cmd)
}
pub fn enabled() -> Result<bool, ()> {
    let mut data = [0u16; 512];
    let mut size = size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        2 => Ok(false),
        0 if data.get(..size as usize / 2) == Some(command()?.as_slice()) => Ok(true),
        _ => Err(()),
    }
}
// Only a confirmed menu click reaches this function. Never replace an unrelated entry.
pub fn toggle(old: bool) -> Result<(), ()> {
    if enabled()? != old {
        return Err(());
    }
    let cmd = command()?;
    let status = unsafe {
        if old {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        } else {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            )
        }
    };
    if status == 0 && enabled()? != old {
        Ok(())
    } else {
        Err(())
    }
}
#[test]
fn tray_argument() {
    let cmd = command().unwrap();
    assert_eq!(cmd.last(), Some(&0));
    assert!(String::from_utf16_lossy(&cmd).ends_with("\" --tray\0"))
}
