//! 最小化 Win32 当前用户（HKCU）注册表写入封装。
//!
//! 启动时注册 `nxm://` 协议若调用外部 `reg.exe`，即使附加 `CREATE_NO_WINDOW`，在部分
//! Windows 桌面上仍可能闪出控制台窗口；直接调用 Advapi32 可在进程内静默完成写入。

use std::ffi::c_void;
use std::ptr;

use crate::ffi::{format_last_error, wide_nul};

type Hkey = *mut c_void;

// HKEY_CURRENT_USER = (HKEY)(ULONG_PTR)((LONG)0x80000001)，在 64 位上需符号扩展。
const HKEY_CURRENT_USER: Hkey = 0x8000_0001u32 as i32 as isize as Hkey;
const REG_OPTION_NON_VOLATILE: u32 = 0;
const KEY_WRITE: u32 = 0x0002_0006;
const REG_SZ: u32 = 1;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        hKey: Hkey,
        lpSubKey: *const u16,
        Reserved: u32,
        lpClass: *mut u16,
        dwOptions: u32,
        samDesired: u32,
        lpSecurityAttributes: *const c_void,
        phkResult: *mut Hkey,
        lpdwDisposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hKey: Hkey,
        lpValueName: *const u16,
        Reserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    fn RegCloseKey(hKey: Hkey) -> i32;
}

/// 在当前用户注册表 `HKCU\<key_path>` 下写入若干 `REG_SZ` 字符串值。
///
/// `values` 中每个元素为 `(值名称, 值内容)`；值名称为 `None` 表示写入该键的默认值。
/// 键不存在时自动创建（仅写 HKCU，无需管理员权限）。
pub fn set_hkcu_string_values(key_path: &str, values: &[(Option<&str>, &str)]) -> Result<(), String> {
    let key_w = wide_nul(key_path);
    let mut hkey: Hkey = ptr::null_mut();
    let mut disposition: u32 = 0;
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_w.as_ptr(),
            0,
            ptr::null_mut(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            ptr::null(),
            &mut hkey,
            &mut disposition,
        )
    };
    if rc != 0 {
        return Err(format!(
            "无法打开或创建注册表项 HKCU\\{key_path}：{}",
            format_last_error(rc as u32)
        ));
    }

    let mut result = Ok(());
    for (name, value) in values {
        let name_w = name.map(wide_nul);
        let data_w = wide_nul(value);
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                name_w.as_ref().map_or(ptr::null(), |w| w.as_ptr()),
                0,
                REG_SZ,
                data_w.as_ptr().cast::<u8>(),
                (data_w.len() * std::mem::size_of::<u16>()) as u32,
            )
        };
        if rc != 0 {
            let label = name.unwrap_or("(默认)");
            result = Err(format!(
                "写入注册表值 HKCU\\{key_path}\\{label} 失败：{}",
                format_last_error(rc as u32)
            ));
            break;
        }
    }
    unsafe {
        RegCloseKey(hkey);
    }
    result
}