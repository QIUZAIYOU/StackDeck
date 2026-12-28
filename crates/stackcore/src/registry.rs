//! 注册表读写封装：把 winreg 的错误统一成字符串，并提供枚举/回写
#[cfg(windows)]
use winreg::enums::*;
#[cfg(windows)]
use winreg::RegKey;

/// 一个注册表项（用于清单、快照、迁移引用）
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RegEntry {
    /// 根键的短名：HKLM / HKCU / HKCR
    pub root: String,
    pub path: String,
    pub name: String,
    pub value: String,
}

#[cfg(windows)]
fn root_handle(root: &str) -> Option<RegKey> {
    Some(match root {
        "HKLM" => RegKey::predef(HKEY_LOCAL_MACHINE),
        "HKCU" => RegKey::predef(HKEY_CURRENT_USER),
        "HKCR" => RegKey::predef(HKEY_CLASSES_ROOT),
        "HKU" => RegKey::predef(HKEY_USERS),
        _ => return None,
    })
}

#[cfg(windows)]
pub fn open(root: &str, path: &str) -> Option<RegKey> {
    let h = root_handle(root)?;
    h.open_subkey(path).ok()
}

#[cfg(windows)]
pub fn subkeys(root: &str, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(k) = open(root, path) {
        for n in k.enum_keys().flatten() { out.push(n); }
    }
    out
}

/// 读字符串值（REG_SZ / REG_EXPAND_SZ），读不到返回 None
#[cfg(windows)]
pub fn get_str(root: &str, path: &str, name: &str) -> Option<String> {
    let k = open(root, path)?;
    k.get_value::<String, _>(name).ok()
}

#[cfg(windows)]
pub fn get_u64(root: &str, path: &str, name: &str) -> Option<u64> {
    let k = open(root, path)?;
    k.get_value::<u32, _>(name).ok().map(|v| v as u64)
}

#[cfg(windows)]
pub fn get_bytes(root: &str, path: &str, name: &str) -> Option<Vec<u8>> {
    let k = open(root, path)?;
    k.get_raw_value(name).ok().map(|v| v.bytes.to_vec())
}

/// 列出一个键下的所有值，[值名, 字符串形式]
#[cfg(windows)]
pub fn values(root: &str, path: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(k) = open(root, path) else { return out };
    for item in k.enum_values().flatten() {
        let (name, v) = item;
        let s = match v.vtype {
            REG_SZ | REG_EXPAND_SZ => {
                // 有些值不是 UTF-16 可解码的字符串
                k.get_value::<String, _>(&name).unwrap_or_default()
            }
            REG_DWORD => k.get_value::<u32, _>(&name).map(|x| format!("DWORD:{}", x)).unwrap_or_default(),
            _ => String::new(),
        };
        out.push((name, s));
    }
    out
}

#[cfg(windows)]
pub fn set_str(root: &str, path: &str, name: &str, val: &str) -> std::result::Result<(), String> {
    let h = root_handle(root).ok_or("未知根键")?;
    let k = h.create_subkey(path).map_err(|e| e.to_string())?.0;
    k.set_value(name, &val.to_string()).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn set_dword(root: &str, path: &str, name: &str, val: u32) -> std::result::Result<(), String> {
    let h = root_handle(root).ok_or("未知根键")?;
    let k = h.create_subkey(path).map_err(|e| e.to_string())?.0;
    k.set_value(name, &val).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn delete_value(root: &str, path: &str, name: &str) -> std::result::Result<(), String> {
    let h = root_handle(root).ok_or("未知根键")?;
    let k = h.open_subkey_with_flags(path, KEY_SET_VALUE | KEY_READ).map_err(|e| e.to_string())?;
    k.delete_value(name).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn create_key(root: &str, path: &str) -> std::result::Result<(), String> {
    let h = root_handle(root).ok_or("未知根键")?;
    h.create_subkey(path).map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn delete_key(root: &str, path: &str) -> std::result::Result<(), String> {
    let h = root_handle(root).ok_or("未知根键")?;
    h.delete_subkey_all(path).map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn key_exists(root: &str, path: &str) -> bool {
    open(root, path).is_some()
}

// ── 非 Windows 平台：给测试与交叉编译留空实现 ─────────────────────
#[cfg(not(windows))]
pub struct RegKey;
#[cfg(not(windows))]
pub fn open(_root: &str, _path: &str) -> Option<RegKey> { None }
#[cfg(not(windows))]
pub fn subkeys(_root: &str, _path: &str) -> Vec<String> { vec![] }
#[cfg(not(windows))]
pub fn get_str(_root: &str, _path: &str, _name: &str) -> Option<String> { None }
#[cfg(not(windows))]
pub fn get_u64(_root: &str, _path: &str, _name: &str) -> Option<u64> { None }
#[cfg(not(windows))]
pub fn get_bytes(_root: &str, _path: &str, _name: &str) -> Option<Vec<u8>> { None }
#[cfg(not(windows))]
pub fn values(_root: &str, _path: &str) -> Vec<(String, String)> { vec![] }
#[cfg(not(windows))]
pub fn set_str(_r: &str, _p: &str, _n: &str, _v: &str) -> std::result::Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn set_dword(_r: &str, _p: &str, _n: &str, _v: u32) -> std::result::Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn delete_value(_r: &str, _p: &str, _n: &str) -> std::result::Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn create_key(_r: &str, _p: &str) -> std::result::Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn delete_key(_r: &str, _p: &str) -> std::result::Result<(), String> { Ok(()) }
#[cfg(not(windows))]
pub fn key_exists(_r: &str, _p: &str) -> bool { false }
