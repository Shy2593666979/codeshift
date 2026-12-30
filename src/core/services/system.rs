//! Windows system integration: startup registry entry, sleep prevention, and folder opening.
use anyhow::{Context, Result, bail};
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::Path,
    process::Command,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::{
        Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
        Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
            RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
    },
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "CodeShift";

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain([0]).collect()
}

/// Prevent Windows from automatically entering idle sleep while still allowing
/// the display to turn off and the lock screen to engage.
pub fn set_prevent_sleep(enabled: bool) -> bool {
    let flags = if enabled {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    unsafe { SetThreadExecutionState(flags) != 0 }
}

/// Check whether `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\CodeShift` exists.
pub fn is_autostart_enabled() -> bool {
    let subkey = to_wide(RUN_KEY);
    let name = to_wide(VALUE_NAME);
    let mut hkey: HKEY = null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey)
            != ERROR_SUCCESS
        {
            return false;
        }
        let mut reg_type: u32 = 0;
        let mut size: u32 = 0;
        let status = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut size,
        );
        RegCloseKey(hkey);
        status == ERROR_SUCCESS && size > 0
    }
}

/// Toggle `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\CodeShift` for the current user.
pub fn set_autostart(enabled: bool) -> Result<()> {
    let subkey = to_wide(RUN_KEY);
    let name = to_wide(VALUE_NAME);
    let mut hkey: HKEY = null_mut();
    unsafe {
        let open_err =
            RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey);
        if open_err != ERROR_SUCCESS {
            bail!("无法打开 Windows 启动项注册表（错误码 {open_err}）");
        }
        let res = if enabled {
            let exe = std::env::current_exe().context("无法获取当前程序路径")?;
            let quoted = format!("\"{}\" --tray", exe.display());
            let data = to_wide(&quoted);
            let bytes_len = (data.len() * std::mem::size_of::<u16>()) as u32;
            let err = RegSetValueExW(
                hkey,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                bytes_len,
            );
            if err != ERROR_SUCCESS {
                Err(anyhow::anyhow!("写入开机启动项失败（错误码 {err}）"))
            } else {
                Ok(())
            }
        } else {
            let err = RegDeleteValueW(hkey, name.as_ptr());
            if err != ERROR_SUCCESS && err != ERROR_FILE_NOT_FOUND {
                Err(anyhow::anyhow!("移除开机启动项失败（错误码 {err}）"))
            } else {
                Ok(())
            }
        };
        RegCloseKey(hkey);
        res
    }
}

pub fn open_in_explorer(path: &Path) -> Result<()> {
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .context("无法打开资源管理器")?;
    Ok(())
}

pub fn open_url(url: &str) -> Result<()> {
    Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .context("无法打开链接")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prevent_sleep_round_trip_succeeds() {
        assert!(set_prevent_sleep(true));
        assert!(set_prevent_sleep(false));
    }
}
