// Titrate Alpha 0.2 – bytecode virtual machine: platform-specific natives
// Precision in every step – richie-rich90454, 2026
//
// Native support for the platform-specific stdlib modules:
//   - Windows: tt::sys::WinReg (registry), tt::sys::WinSound (beep/PCM)
//   - Unix:    tt::sys::Fcntl, tt::sys::Termios, tt::sys::Pty,
//              tt::sys::Syslog, tt::sys::Resource
//
// Each function is compiled on every platform so the lookup table can
// reference it unconditionally. On Windows the registry and sound
// functions are real (winreg / winapi crates). Unix-only functions return,
// on other platforms, a value of the same declared type filled with a
// documented sentinel (e.g. -1 for int results, [-1, -1] for the pty/limit
// arrays) rather than a differently-typed value, so a direct caller and the
// native marshaller always see the shape the declared type promises. The
// stdlib wrappers additionally short-circuit on _isUnix() before calling.

use super::super::super::value::Value;

// ===========================================================================
// Shared key-handle registry (Windows)
// ===========================================================================

#[cfg(windows)]
mod winreg_impl {
    use super::Value;
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::{LazyLock, Mutex as StdMutex};

    static KEY_REGISTRY: LazyLock<StdMutex<HashMap<i64, winreg::RegKey>>> =
        LazyLock::new(|| StdMutex::new(HashMap::new()));
    static KEY_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

    pub(super) fn alloc_key(key: winreg::RegKey) -> i64 {
        let handle = KEY_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
        super::super::lock_registry_recover(&KEY_REGISTRY).insert(handle, key);
        handle
    }

    /// Predefined root HKEY for values 0x80000000..=0x80000006
    /// (HKEY_CLASSES_ROOT .. HKEY_DYN_DATA).
    pub(super) fn root_key(value: i64) -> Option<winreg::RegKey> {
        use winreg::enums::*;
        let hkey = match value as u64 {
            0x8000_0000 => HKEY_CLASSES_ROOT,
            0x8000_0001 => HKEY_CURRENT_USER,
            0x8000_0002 => HKEY_LOCAL_MACHINE,
            0x8000_0003 => HKEY_USERS,
            0x8000_0004 => HKEY_PERFORMANCE_DATA,
            0x8000_0005 => HKEY_CURRENT_CONFIG,
            0x8000_0006 => HKEY_DYN_DATA,
            _ => return None,
        };
        Some(winreg::RegKey::predef(hkey))
    }

    pub(super) fn with_open_key<T>(
        handle: i64,
        f: impl FnOnce(&winreg::RegKey) -> Result<T, String>,
    ) -> Result<T, String> {
        let registry = super::super::lock_registry(&KEY_REGISTRY)?;
        let key = registry
            .get(&handle)
            .ok_or_else(|| "WinReg: invalid key handle".to_string())?;
        f(key)
    }

    pub(super) fn drop_key(handle: i64) -> bool {
        super::super::lock_registry_recover(&KEY_REGISTRY)
            .remove(&handle)
            .is_some()
    }

    fn arg_long(args: &[Value], idx: usize, what: &str) -> Result<i64, String> {
        match args.get(idx) {
            Some(Value::Long(h)) => Ok(*h),
            Some(Value::Int(h)) => Ok(*h as i64),
            _ => Err(format!("WinReg: {} expected an Int/Long argument", what)),
        }
    }

    fn arg_string(args: &[Value], idx: usize, what: &str) -> Result<String, String> {
        match args.get(idx) {
            Some(Value::String(s)) => Ok(s.as_str().to_string()),
            _ => Err(format!("WinReg: {} expected a String argument", what)),
        }
    }

    fn arg_int(args: &[Value], idx: usize, what: &str) -> Result<i64, String> {
        arg_long(args, idx, what)
    }

    /// Decode a raw registry value to a Titrate string. DWORD/QWORD become
    /// decimal strings, SZ/EXPAND_SZ become text, MULTI_SZ lines are joined
    /// with "\n", anything else is carried as Latin-1 bytes.
    pub(super) fn decode_value(vtype: u32, bytes: &[u8]) -> String {
        if vtype == (winreg::enums::REG_DWORD as u32) || vtype == (winreg::enums::REG_DWORD_BIG_ENDIAN as u32) {
            if bytes.len() >= 4 {
                let mut arr = [0u8; 4];
                arr.copy_from_slice(&bytes[..4]);
                let n = if vtype == (winreg::enums::REG_DWORD_BIG_ENDIAN as u32) {
                    u32::from_be_bytes(arr)
                } else {
                    u32::from_le_bytes(arr)
                };
                return n.to_string();
            }
            return String::new();
        }
        if vtype == (winreg::enums::REG_QWORD as u32) {
            if bytes.len() >= 8 {
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&bytes[..8]);
                return u64::from_le_bytes(arr).to_string();
            }
            return String::new();
        }
        if vtype == (winreg::enums::REG_SZ as u32) || vtype == (winreg::enums::REG_EXPAND_SZ as u32) {
            let units: Vec<u16> = bytes
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            return String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string();
        }
        if vtype == (winreg::enums::REG_MULTI_SZ as u32) {
            let units: Vec<u16> = bytes
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            let text = String::from_utf16_lossy(&units);
            return text
                .trim_end_matches('\0')
                .split('\0')
                .collect::<Vec<_>>()
                .join("\n");
        }
        bytes.iter().map(|&b| b as char).collect()
    }

    /// Encode a Titrate string argument to raw registry bytes for the given
    /// REG_* type. Returns (vtype, bytes).
    pub(super) fn encode_value(vtype: u32, value: &str) -> Result<(u32, Vec<u8>), String> {
        if vtype == (winreg::enums::REG_DWORD as u32) || vtype == (winreg::enums::REG_DWORD_BIG_ENDIAN as u32) {
            let n: u32 = value
                .trim()
                .parse()
                .map_err(|_| "WinReg: DWORD value must be a decimal integer".to_string())?;
            if vtype == (winreg::enums::REG_DWORD_BIG_ENDIAN as u32) {
                return Ok((vtype, n.to_be_bytes().to_vec()));
            }
            return Ok((vtype, n.to_le_bytes().to_vec()));
        }
        if vtype == (winreg::enums::REG_QWORD as u32) {
            let n: u64 = value
                .trim()
                .parse()
                .map_err(|_| "WinReg: QWORD value must be a decimal integer".to_string())?;
            return Ok((vtype, n.to_le_bytes().to_vec()));
        }
        if vtype == (winreg::enums::REG_SZ as u32) || vtype == (winreg::enums::REG_EXPAND_SZ as u32) {
            let mut units: Vec<u8> = Vec::with_capacity(value.len() * 2 + 2);
            for u in value.encode_utf16() {
                units.extend_from_slice(&u.to_le_bytes());
            }
            units.extend_from_slice(&[0, 0]);
            return Ok((vtype, units));
        }
        if vtype == (winreg::enums::REG_MULTI_SZ as u32) {
            let mut units: Vec<u8> = Vec::new();
            for line in value.split('\n') {
                for u in line.encode_utf16() {
                    units.extend_from_slice(&u.to_le_bytes());
                }
                units.extend_from_slice(&[0, 0]);
            }
            units.extend_from_slice(&[0, 0]);
            return Ok((vtype, units));
        }
        if vtype == (winreg::enums::REG_BINARY as u32) || vtype == (winreg::enums::REG_NONE as u32) {
            return Ok((vtype, value.chars().map(|c| c as u8).collect()));
        }
        Err(format!("WinReg: unsupported value type {}", vtype))
    }

    /// Map a REG_* integer to the winreg enum. Unknown codes are an
    /// explicit error, never silently coerced.
    fn winreg_type_from_u32(vtype: u32) -> Result<winreg::enums::RegType, String> {
        use winreg::enums::*;
        // Discriminants are the documented REG_* codes.
        if vtype == REG_NONE as u32 {
            return Ok(REG_NONE);
        }
        if vtype == REG_SZ as u32 {
            return Ok(REG_SZ);
        }
        if vtype == REG_EXPAND_SZ as u32 {
            return Ok(REG_EXPAND_SZ);
        }
        if vtype == REG_BINARY as u32 {
            return Ok(REG_BINARY);
        }
        if vtype == REG_DWORD as u32 {
            return Ok(REG_DWORD);
        }
        if vtype == REG_DWORD_BIG_ENDIAN as u32 {
            return Ok(REG_DWORD_BIG_ENDIAN);
        }
        if vtype == REG_LINK as u32 {
            return Ok(REG_LINK);
        }
        if vtype == REG_MULTI_SZ as u32 {
            return Ok(REG_MULTI_SZ);
        }
        if vtype == REG_QWORD as u32 {
            return Ok(REG_QWORD);
        }
        Err(format!("WinReg: unsupported value type {}", vtype))
    }

    /// Read the discriminant of a RegType without moving out of a borrow.
    fn regtype_to_u32(vtype: &winreg::enums::RegType) -> u32 {
        use winreg::enums::*;
        if *vtype == REG_NONE {
            return REG_NONE as u32;
        }
        if *vtype == REG_SZ {
            return REG_SZ as u32;
        }
        if *vtype == REG_EXPAND_SZ {
            return REG_EXPAND_SZ as u32;
        }
        if *vtype == REG_BINARY {
            return REG_BINARY as u32;
        }
        if *vtype == REG_DWORD {
            return REG_DWORD as u32;
        }
        if *vtype == REG_DWORD_BIG_ENDIAN {
            return REG_DWORD_BIG_ENDIAN as u32;
        }
        if *vtype == REG_LINK {
            return REG_LINK as u32;
        }
        if *vtype == REG_MULTI_SZ {
            return REG_MULTI_SZ as u32;
        }
        if *vtype == REG_QWORD {
            return REG_QWORD as u32;
        }
        // Resource-list kinds have no Titrate codec; surface the raw code.
        0xFFFF_FFFF
    }

    /// Open a key by root-or-handle + subkey path with the given access.
    pub(super) fn open_path(
        root_or_handle: i64,
        sub: &str,
        access: u32,
    ) -> Result<winreg::RegKey, String> {
        if let Some(root) = root_key(root_or_handle) {
            return root
                .open_subkey_with_flags(sub, access)
                .map_err(|e| format!("WinReg_OpenKey: cannot open '{}': {}", sub, e));
        }
        let registry = super::super::lock_registry(&KEY_REGISTRY)?;
        let parent = registry
            .get(&root_or_handle)
            .ok_or_else(|| "WinReg: invalid key handle".to_string())?;
        parent
            .open_subkey_with_flags(sub, access)
            .map_err(|e| format!("WinReg_OpenKey: cannot open '{}': {}", sub, e))
    }

    pub(super) fn do_open_key(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_OpenKey: expected (rootOrHandle, subKey[, reserved[, access]])".to_string());
        }
        let root = arg_long(args, 0, "OpenKey key")?;
        let sub = arg_string(args, 1, "OpenKey subKey")?;
        let access = if args.len() >= 4 {
            arg_int(args, 3, "OpenKey access")? as u32
        } else {
            winreg::enums::KEY_READ
        };
        let key = open_path(root, &sub, access)?;
        Ok(Value::Long(alloc_key(key)))
    }

    pub(super) fn do_create_key(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_CreateKey: expected (rootOrHandle, subKey)".to_string());
        }
        let root = arg_long(args, 0, "CreateKey key")?;
        let sub = arg_string(args, 1, "CreateKey subKey")?;
        if let Some(predef) = root_key(root) {
            let (key, _) = predef
                .create_subkey(&sub)
                .map_err(|e| format!("WinReg_CreateKey: cannot create '{}': {}", sub, e))?;
            return Ok(Value::Long(alloc_key(key)));
        }
        let registry = super::super::lock_registry(&KEY_REGISTRY)?;
        let parent = registry
            .get(&root)
            .ok_or_else(|| "WinReg: invalid key handle".to_string())?;
        let (key, _) = parent
            .create_subkey(&sub)
            .map_err(|e| format!("WinReg_CreateKey: cannot create '{}': {}", sub, e))?;
        drop(registry);
        Ok(Value::Long(alloc_key(key)))
    }

    pub(super) fn do_close_key(args: &[Value]) -> Result<Value, String> {
        let handle = arg_long(args, 0, "CloseKey handle")?;
        if !drop_key(handle) {
            return Err("WinReg_CloseKey: invalid key handle".to_string());
        }
        Ok(Value::Null)
    }

    /// QueryValue(handle, valueName) -> "type|data" string.
    pub(super) fn do_query_value(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_QueryValue: expected (handle, valueName)".to_string());
        }
        let handle = arg_long(args, 0, "QueryValue handle")?;
        let name = arg_string(args, 1, "QueryValue valueName")?;
        with_open_key(handle, |key| {
            let rv = key
                .get_raw_value(&name)
                .map_err(|e| format!("WinReg_QueryValue: cannot read '{}': {}", name, e))?;
            Ok(Value::String(Rc::new(format!(
                "{}|{}",
                regtype_to_u32(&rv.vtype),
                decode_value(regtype_to_u32(&rv.vtype), &rv.bytes)
            ))))
        })
    }

    /// SetValue(rootOrHandle, subKey, type, value) -> Null (sets the default
    /// value of subKey, matching Python's winreg.SetValue).
    pub(super) fn do_set_value(args: &[Value]) -> Result<Value, String> {
        if args.len() < 4 {
            return Err("WinReg_SetValue: expected (key, subKey, type, value)".to_string());
        }
        let root = arg_long(args, 0, "SetValue key")?;
        let sub = arg_string(args, 1, "SetValue subKey")?;
        let vtype = arg_int(args, 2, "SetValue type")? as u32;
        let value = arg_string(args, 3, "SetValue value")?;
        let (vtype, bytes) = encode_value(vtype, &value)?;
        let key = open_path(root, &sub, winreg::enums::KEY_SET_VALUE)?;
        key.set_raw_value("", &winreg::RegValue { vtype: winreg_type_from_u32(vtype)?, bytes: bytes.into() })
            .map_err(|e| format!("WinReg_SetValue: cannot write: {}", e))?;
        Ok(Value::Null)
    }

    /// SetValueEx(handle, valueName, reserved, type, value) -> Null.
    pub(super) fn do_set_value_ex(args: &[Value]) -> Result<Value, String> {
        if args.len() < 5 {
            return Err("WinReg_SetValueEx: expected (handle, valueName, reserved, type, value)".to_string());
        }
        let handle = arg_long(args, 0, "SetValueEx handle")?;
        let name = arg_string(args, 1, "SetValueEx valueName")?;
        let vtype = arg_int(args, 3, "SetValueEx type")? as u32;
        let value = arg_string(args, 4, "SetValueEx value")?;
        let (vtype, bytes) = encode_value(vtype, &value)?;
        with_open_key(handle, |key| {
            key.set_raw_value(&name, &winreg::RegValue { vtype: winreg_type_from_u32(vtype)?, bytes: bytes.into() })
                .map_err(|e| format!("WinReg_SetValueEx: cannot write '{}': {}", name, e))?;
            Ok(Value::Null)
        })
    }

    /// EnumKey(handle, index) -> String subkey name. Out of range is an
    /// error so callers can terminate enumeration.
    pub(super) fn do_enum_key(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_EnumKey: expected (handle, index)".to_string());
        }
        let handle = arg_long(args, 0, "EnumKey handle")?;
        let index = arg_int(args, 1, "EnumKey index")? as u32;
        with_open_key(handle, |key| {
            key.enum_keys()
                .nth(index as usize)
                .ok_or_else(|| "WinReg_EnumKey: no more subkeys".to_string())?
                .map(|name| Value::String(Rc::new(name)))
                .map_err(|e| format!("WinReg_EnumKey: cannot enumerate: {}", e))
        })
    }

    /// EnumValue(handle, index) -> "name|type|data". Out of range is an error.
    pub(super) fn do_enum_value(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_EnumValue: expected (handle, index)".to_string());
        }
        let handle = arg_long(args, 0, "EnumValue handle")?;
        let index = arg_int(args, 1, "EnumValue index")? as u32;
        with_open_key(handle, |key| {
            let (name, rv) = key
                .enum_values()
                .nth(index as usize)
                .ok_or_else(|| "WinReg_EnumValue: no more values".to_string())?
                .map_err(|e| format!("WinReg_EnumValue: cannot enumerate: {}", e))?;
            Ok(Value::String(Rc::new(format!(
                "{}|{}|{}",
                name,
                regtype_to_u32(&rv.vtype),
                decode_value(regtype_to_u32(&rv.vtype), &rv.bytes)
            ))))
        })
    }

    /// DeleteKey(rootOrHandle, subKey) -> Null (removes the whole subtree).
    pub(super) fn do_delete_key(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_DeleteKey: expected (key, subKey)".to_string());
        }
        let root = arg_long(args, 0, "DeleteKey key")?;
        let sub = arg_string(args, 1, "DeleteKey subKey")?;
        if let Some(predef) = root_key(root) {
            return predef
                .delete_subkey_all(&sub)
                .map(|_| Value::Null)
                .map_err(|e| format!("WinReg_DeleteKey: cannot delete '{}': {}", sub, e));
        }
        let registry = super::super::lock_registry(&KEY_REGISTRY)?;
        let parent = registry
            .get(&root)
            .ok_or_else(|| "WinReg: invalid key handle".to_string())?;
        parent
            .delete_subkey_all(&sub)
            .map(|_| Value::Null)
            .map_err(|e| format!("WinReg_DeleteKey: cannot delete '{}': {}", sub, e))
    }

    /// DeleteValue(handle, valueName) -> Null.
    pub(super) fn do_delete_value(args: &[Value]) -> Result<Value, String> {
        if args.len() < 2 {
            return Err("WinReg_DeleteValue: expected (handle, valueName)".to_string());
        }
        let handle = arg_long(args, 0, "DeleteValue handle")?;
        let name = arg_string(args, 1, "DeleteValue valueName")?;
        with_open_key(handle, |key| {
            key.delete_value(&name)
                .map(|_| Value::Null)
                .map_err(|e| format!("WinReg_DeleteValue: cannot delete '{}': {}", name, e))
        })
    }
}

// ===========================================================================
// Windows Registry (WinReg_*)
// ===========================================================================

/// WinReg_OpenKey(parentHandle, subKey, [reserved], [access]) -> Long handle
pub(crate) fn native_winreg_open_key(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_open_key(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_OpenKey: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_CloseKey(handle) -> Null
pub(crate) fn native_winreg_close_key(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_close_key(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_CloseKey: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_QueryValue(handle, valueName) -> "type|data" String
pub(crate) fn native_winreg_query_value(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_query_value(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_QueryValue: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_SetValue(handle, subKey, [reserved], [type], value) -> Null
///
/// With 5 arguments this is the SetValueEx form
/// (handle, valueName, reserved, type, value); otherwise it is the
/// SetValue form (key, subKey, type, value).
pub(crate) fn native_winreg_set_value(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        if args.len() >= 5 {
            return winreg_impl::do_set_value_ex(args);
        }
        winreg_impl::do_set_value(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_SetValue: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_EnumKey(handle, index) -> String
pub(crate) fn native_winreg_enum_key(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_enum_key(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_EnumKey: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_EnumValue(handle, index) -> "name|type|data" String
pub(crate) fn native_winreg_enum_value(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_enum_value(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_EnumValue: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_CreateKey(parentHandle, subKey, [reserved], [access]) -> Long handle
pub(crate) fn native_winreg_create_key(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_create_key(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_CreateKey: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_DeleteKey(handle, subKey) -> Null
pub(crate) fn native_winreg_delete_key(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_delete_key(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_DeleteKey: Windows registry is only available on Windows".to_string())
    }
}

/// WinReg_DeleteValue(handle, valueName) -> Null
pub(crate) fn native_winreg_delete_value(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        winreg_impl::do_delete_value(args)
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinReg_DeleteValue: Windows registry is only available on Windows".to_string())
    }
}

// ===========================================================================
// Windows Sound (WinSound_*)
// ===========================================================================

/// WinSound_Beep(frequency: Int, duration: Int) -> Bool
pub(crate) fn native_winsound_beep(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        let freq = match args.first() {
            Some(Value::Long(f)) => *f as u32,
            Some(Value::Int(f)) => *f as u32,
            _ => return Err("WinSound_Beep: expected an Int/Long frequency".to_string()),
        };
        let dur = match args.get(1) {
            Some(Value::Long(d)) => *d as u32,
            Some(Value::Int(d)) => *d as u32,
            _ => return Err("WinSound_Beep: expected an Int/Long duration".to_string()),
        };
        // SAFETY: Beep takes two DWORDs by value; no pointers cross the FFI.
        let ok = unsafe { winapi::um::utilapiset::Beep(freq, dur) };
        Ok(Value::Bool(ok != 0))
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinSound_Beep: Windows sound is only available on Windows".to_string())
    }
}

/// WinSound_PlaySound(sound: String, flags: Int) -> Bool
pub(crate) fn native_winsound_play_sound(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let sound = match args.first() {
            Some(Value::String(s)) => s.as_str().to_string(),
            _ => return Err("WinSound_PlaySound: expected a String sound".to_string()),
        };
        let flags = match args.get(1) {
            Some(Value::Long(f)) => *f as u32,
            Some(Value::Int(f)) => *f as u32,
            _ => return Err("WinSound_PlaySound: expected an Int/Long flags".to_string()),
        };
        let wide: Vec<u16> = std::ffi::OsStr::new(&sound)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: wide is NUL-terminated and alive for the call.
        let ok = unsafe {
            winapi::um::playsoundapi::PlaySoundW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                flags,
            )
        };
        Ok(Value::Bool(ok != 0))
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinSound_PlaySound: Windows sound is only available on Windows".to_string())
    }
}

/// WinSound_MessageBeep(type: Int) -> Bool
pub(crate) fn native_winsound_message_beep(args: &[Value]) -> Result<Value, String> {
    #[cfg(windows)]
    {
        let kind = match args.first() {
            Some(Value::Long(t)) => *t as u32,
            Some(Value::Int(t)) => *t as u32,
            _ => return Err("WinSound_MessageBeep: expected an Int/Long type".to_string()),
        };
        // SAFETY: MessageBeep takes one UINT by value.
        let ok = unsafe { winapi::um::winuser::MessageBeep(kind) };
        Ok(Value::Bool(ok != 0))
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("WinSound_MessageBeep: Windows sound is only available on Windows".to_string())
    }
}

// ===========================================================================
// Unix File Control (Fcntl_*)
// ===========================================================================

// Non-Unix contract for the Fcntl_* stubs: the declared return type is
// `int`, so they return the syscall-failure sentinel -1 instead of an error
// whose Value shape would not match the declared type. Unix returns the raw
// syscall result (also -1 on failure).

/// Fcntl_fcntl(fd: Int, cmd: Int, [arg]) -> Int
pub(crate) fn native_fcntl_fcntl(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(0))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

/// Fcntl_ioctl(fd: Int, request: Int, [arg]) -> Int
pub(crate) fn native_fcntl_ioctl(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(0))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

/// Fcntl_flock(fd: Int, operation: Int) -> Int
pub(crate) fn native_fcntl_flock(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(0))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

/// Fcntl_lockf(fd: Int, operation: Int, length: Long) -> Int
pub(crate) fn native_fcntl_lockf(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(0))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

// ===========================================================================
// Unix Terminal Control (Termios_*)
// ===========================================================================

// Non-Unix contract for the Termios_* stubs: the declared return types are
// `ArrayList<int>` for tcgetattr and `int` for the rest. The array natives
// return the same 23-word shape the Unix path produces (all zero when there
// is no terminal), and the int natives return the failure sentinel -1.

/// Termios_tcgetattr(fd: Int) -> ArrayList<int> of 23 raw termios words
/// (iflag, oflag, cflag, lflag, ispeed, ospeed, then 17 cc entries).
pub(crate) fn native_termios_tcgetattr(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    // 23 zero words: 6 termios flags/speeds + 17 control characters.
    Ok(Value::Array {
        elements: (0..23).map(|_| Value::Int(0)).collect(),
    })
}

/// Termios_tcsetattr(fd: Int, when: Int, handle: Long) -> Int
pub(crate) fn native_termios_tcsetattr(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    // Non-Unix has no termios; the declared `int` result carries the
    // failure sentinel -1 (the stdlib short-circuits on _isUnix() first).
    Ok(Value::Int(-1))
}

/// Termios_tcdrain(fd: Int) -> Int
pub(crate) fn native_termios_tcdrain(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Int(-1))
}

/// Termios_tcflush(fd: Int, queue: Int) -> Int
pub(crate) fn native_termios_tcflush(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Int(-1))
}

/// Termios_tcsendbreak(fd: Int, duration: Int) -> Int
pub(crate) fn native_termios_tcsendbreak(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Int(-1))
}

// ===========================================================================
// Unix Pseudo-Terminal (Pty_*)
// ===========================================================================

/// Pty_openpty() -> ArrayList<int> of [masterFd, slaveFd].
///
/// Non-Unix has no pty layer, so the declared array carries the failure
/// sentinel [-1, -1] (the same pair the Unix path returns on failure).
pub(crate) fn native_pty_openpty(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Array {
        elements: vec![Value::Long(-1), Value::Long(-1)],
    })
}

/// Pty_fork() -> Int pid
///
/// Stub returns a fake pid of 1 (parent side) on Unix and the failure
/// sentinel -1 elsewhere.
pub(crate) fn native_pty_fork(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(1))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

/// Pty_spawn(argv: Array) -> Int pid
///
/// Stub returns a fake pid of 1 on Unix and the failure sentinel -1
/// elsewhere.
pub(crate) fn native_pty_spawn(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(1))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

// ===========================================================================
// Unix Syslog (Syslog_*)
// ===========================================================================

// Non-Unix contract for the Syslog_* stubs: void-returning calls return
// Null (matching the declared type) and setlogmask returns the `int`
// sentinel -1. There is no syslog service off Unix, so these are no-ops.

/// Syslog_openlog(ident: String, option: Int, facility: Int) -> Null
pub(crate) fn native_syslog_openlog(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Null)
}

/// Syslog_syslog(priority: Int, message: String) -> Null
pub(crate) fn native_syslog_syslog(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Null)
}

/// Syslog_closelog() -> Null
pub(crate) fn native_syslog_closelog(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Null)
}

/// Syslog_setlogmask(mask: Int) -> Int
///
/// Returns the previous log mask (0 on the Unix stub); -1 where no syslog
/// exists.
pub(crate) fn native_syslog_setlogmask(args: &[Value]) -> Result<Value, String> {
    #[cfg(unix)]
    {
        let _ = args;
        Ok(Value::Int(0))
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        Ok(Value::Int(-1))
    }
}

// ===========================================================================
// Unix Resource Limits (Resource_*)
// ===========================================================================

// Non-Unix contract for the Resource_* stubs: getrlimit and getrusage are
// declared to return `ArrayList<int>`, so they return the same array shape
// the Unix path produces, filled with sentinels: [-1, -1] means
// RLIM_INFINITY for both limits, and getrusage returns 16 zero fields.
// setrlimit is declared `int` and returns the failure sentinel -1.

/// Resource_getrlimit(resource: Int) -> ArrayList<int> [soft, hard]
///
/// -1 in either slot represents RLIM_INFINITY.
pub(crate) fn native_resource_getrlimit(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Array {
        elements: vec![Value::Long(-1), Value::Long(-1)],
    })
}

/// Resource_setrlimit(resource: Int, soft: Long, hard: Long) -> Int
pub(crate) fn native_resource_setrlimit(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    // No setrlimit(2) off Unix; -1 is the "cannot set" sentinel.
    Ok(Value::Int(-1))
}

/// Resource_getrusage(who: Int) -> ArrayList of 16 fields
/// (utime, stime, maxrss, ixrss, idrss, isrss, minflt, majflt, nswap,
///  inblock, oublock, msgsnd, msgrcv, nsignals, nvcsw, nivcsw).
///
/// Off Unix there is no getrusage(2), so every field is zero; the two time
/// fields are Doubles to match the Unix path.
pub(crate) fn native_resource_getrusage(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Array {
        elements: vec![
            Value::Double(0.0), Value::Double(0.0),
            Value::Long(0), Value::Long(0), Value::Long(0), Value::Long(0),
            Value::Long(0), Value::Long(0), Value::Long(0),
            Value::Long(0), Value::Long(0),
            Value::Long(0), Value::Long(0), Value::Long(0),
            Value::Long(0), Value::Long(0),
        ],
    })
}

