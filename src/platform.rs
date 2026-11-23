use anyhow::{bail, Context, Result};
use std::{
    path::Path,
    process::{Child, Command, Stdio},
};

#[cfg(windows)]
pub fn choose_mitm_file(attachment:bool)->Result<Option<String>>{
    choose_file(false,"所有文件 (*.*)\0*.*\0\0","",if attachment{"选择模块附件"}else{"导入 MITM 模块"},"")
}
#[cfg(not(windows))]
pub fn choose_mitm_file(_:bool)->Result<Option<String>>{bail!("此平台尚未接入模块文件选择器")}

#[cfg(windows)]
pub fn choose_backup(save: bool) -> Result<Option<String>> {
    choose_file(
        save,
        "ZIP 备份 (*.zip)\0*.zip\0所有文件 (*.*)\0*.*\0\0",
        "zip",
        if save {
            "选择新备份文件"
        } else {
            "选择要恢复的备份"
        },
        "",
    )
}
#[cfg(windows)]
pub fn choose_profile_file() -> Result<Option<String>> {
    choose_file(
        false,
        "YAML 配置 (*.yaml;*.yml)\0*.yaml;*.yml\0所有文件 (*.*)\0*.*\0\0",
        "yaml",
        "选择替换配置文件",
        "",
    )
}
/// custom.dart _handleImportFromFile.
#[cfg(windows)]
pub fn choose_custom_import() -> Result<Option<String>> {
    choose_file(
        false,
        "YAML 配置 (*.yaml;*.yml)\0*.yaml;*.yml\0所有文件 (*.*)\0*.*\0\0",
        "yaml",
        "通过文件导入",
        "",
    )
}
#[cfg(not(windows))]
pub fn choose_custom_import() -> Result<Option<String>> {
    bail!("此平台尚未接入文件选择器")
}
/// icon_sets.dart _handleImportFromFile: an icon set document (JSON).
#[cfg(windows)]
pub fn choose_icon_set_import() -> Result<Option<String>> {
    choose_file(
        false,
        "图标集 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0\0",
        "",
        "通过文件导入",
        "",
    )
}
#[cfg(not(windows))]
pub fn choose_icon_set_import() -> Result<Option<String>> {
    bail!("此平台尚未接入文件选择器")
}
/// providers.dart _handleImportFromFile: any rule-set file (YAML, text or mrs).
#[cfg(windows)]
pub fn choose_rule_set_import() -> Result<Option<String>> {
    choose_file(
        false,
        "规则集合 (*.yaml;*.yml;*.txt;*.list;*.mrs)\0*.yaml;*.yml;*.txt;*.list;*.mrs\0所有文件 (*.*)\0*.*\0\0",
        "",
        "通过文件导入",
        "",
    )
}
#[cfg(not(windows))]
pub fn choose_rule_set_import() -> Result<Option<String>> {
    bail!("此平台尚未接入文件选择器")
}
#[cfg(not(windows))]
pub fn choose_profile_file() -> Result<Option<String>> {
    bail!("此平台尚未接入配置文件选择器")
}
#[cfg(windows)]
pub fn choose_profile_export(name: &str) -> Result<Option<String>> {
    choose_file(
        true,
        "YAML 配置 (*.yaml;*.yml)\0*.yaml;*.yml\0所有文件 (*.*)\0*.*\0\0",
        "yaml",
        "导出配置",
        &crate::profile_ops::file_name(name),
    )
}
#[cfg(windows)]
pub fn choose_log_export() -> Result<Option<String>> {
    choose_file(
        true,
        "日志文件 (*.log)\0*.log\0所有文件 (*.*)\0*.*\0\0",
        "log",
        "导出日志",
        &format!("FlClash_{}.log", chrono::Local::now().format("%Y-%m-%d")),
    )
}
#[cfg(not(windows))]
pub fn choose_log_export() -> Result<Option<String>> {
    bail!("此平台尚未接入日志导出文件选择器")
}
#[cfg(windows)]
pub fn choose_mitm_export() -> Result<Option<String>> {
    choose_file(
        true,
        "HTTP Archive (*.har)\0*.har\0所有文件 (*.*)\0*.*\0\0",
        "har",
        "导出交换记录",
        "FlClash-exchange.har",
    )
}
#[cfg(not(windows))]
pub fn choose_mitm_export() -> Result<Option<String>> {
    bail!("此平台尚未接入 HAR 保存选择器")
}
#[cfg(windows)]
fn choose_file(
    save: bool,
    filter: &str,
    extension: &str,
    title: &str,
    initial: &str,
) -> Result<Option<String>> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST,
        OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut path = vec![0u16; 32768];
    let initial: Vec<u16> = initial.encode_utf16().take(path.len() - 1).collect();
    path[..initial.len()].copy_from_slice(&initial);
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let extension: Vec<u16> = extension.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = path.as_mut_ptr();
    dialog.nMaxFile = path.len() as u32;
    dialog.lpstrDefExt = extension.as_ptr();
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_EXPLORER
        | OFN_NOCHANGEDIR
        | OFN_PATHMUSTEXIST
        | if save {
            windows_sys::Win32::UI::Controls::Dialogs::OFN_OVERWRITEPROMPT
        } else {
            OFN_FILEMUSTEXIST
        };
    let selected = unsafe {
        if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    if selected == 0 {
        let error = unsafe { CommDlgExtendedError() };
        if error != 0 {
            bail!("打开文件选择器失败：{error}");
        }
        return Ok(None);
    }
    let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    Ok(Some(String::from_utf16(&path[..end])?))
}
#[cfg(not(windows))]
pub fn choose_backup(_: bool) -> Result<Option<String>> {
    bail!("此平台请直接输入 ZIP 路径")
}

pub fn local_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            // UDP connect selects a route; no packet is sent.
            socket.connect("192.0.2.1:9")?;
            socket.local_addr()
        })
        .map(|address| address.ip().to_string())
        .unwrap_or_else(|_| "—".into())
}

pub fn start_core(executable: &str, data: &Path, config: &Path) -> Result<Child> {
    if executable.trim().is_empty() {
        bail!("请先在设置中填写 mihomo.exe 的完整路径");
    }
    let path = Path::new(executable.trim().trim_matches('"'));
    if !path.is_absolute() || !path.is_file() {
        bail!("内核路径必须是已存在的可执行文件绝对路径");
    }
    let log = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(data.join("core.log"))?;
    let mut command = Command::new(path);
    command
        .arg("-d")
        .arg(data)
        .arg("-f")
        .arg(config)
        .current_dir(data)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .spawn()
        .context("无法启动内核，请检查程序路径和权限")
}

#[cfg(windows)]
pub struct Instance {
    mutex: windows_sys::Win32::Foundation::HANDLE,
    event: windows_sys::Win32::Foundation::HANDLE,
}
#[cfg(windows)]
impl Instance {
    pub fn acquire(dir: &Path) -> Result<Option<Self>> {
        Self::acquire_impl(dir, true)
    }
    pub fn acquire_for_check(dir: &Path) -> Result<Option<Self>> {
        Self::acquire_impl(dir, false)
    }
    fn acquire_impl(dir: &Path, notify: bool) -> Result<Option<Self>> {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
            System::Threading::{CreateEventW, CreateMutexW, SetEvent},
        };
        let path = std::fs::canonicalize(dir)?.to_string_lossy().to_lowercase();
        let hash = path
            .as_bytes()
            .iter()
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
            });
        let mutex_name: Vec<u16> = format!("Local\\FlClashRS-{hash:016x}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let event_name: Vec<u16> = format!("Local\\FlClashRS-{hash:016x}-show")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
            if mutex.is_null() {
                return Err(std::io::Error::last_os_error()).context("无法创建单实例锁");
            }
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
            if event.is_null() {
                CloseHandle(mutex);
                return Err(std::io::Error::last_os_error()).context("无法创建窗口唤醒事件");
            }
            if exists {
                if notify {
                    SetEvent(event);
                }
                CloseHandle(event);
                CloseHandle(mutex);
                return Ok(None);
            }
            Ok(Some(Self { mutex, event }))
        }
    }
    pub fn show_requested(&self) -> bool {
        unsafe {
            windows_sys::Win32::System::Threading::WaitForSingleObject(self.event, 0)
                == windows_sys::Win32::Foundation::WAIT_OBJECT_0
        }
    }
}
#[cfg(windows)]
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.event);
            windows_sys::Win32::Foundation::CloseHandle(self.mutex);
        }
    }
}
#[cfg(not(windows))]
pub struct Instance;
#[cfg(not(windows))]
impl Instance {
    pub fn acquire(_: &Path) -> Result<Option<Self>> {
        Ok(Some(Self))
    }
    pub fn show_requested(&self) -> bool {
        false
    }
    pub fn acquire_for_check(_: &Path) -> Result<Option<Self>> {
        Ok(Some(Self))
    }
}

pub fn show_error(message: &str) {
    #[cfg(windows)]
    unsafe {
        let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = "FlClash RS".encode_utf16().chain(Some(0)).collect();
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use serde::{Deserialize, Serialize};
    use winreg::{enums::*, RegKey};
    const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    #[derive(Serialize, Deserialize)]
    struct Backup {
        enabled: Option<u32>,
        server: Option<String>,
        installed: String,
        /// The ProxyOverride found before, restored with the server.
        #[serde(default)]
        bypass: Option<String>,
        /// The AutoConfigURL found before; `installed` is the PAC URL when
        /// `pac` is set.
        #[serde(default)]
        auto_config: Option<String>,
        #[serde(default)]
        pac: bool,
    }
    fn put(key: &RegKey, name: &str, value: &Option<String>) -> std::io::Result<()> {
        match value {
            Some(value) => key.set_value(name, value),
            None => {
                let _ = key.delete_value(name);
                Ok(())
            }
        }
    }
    fn put_back(key: &RegKey, backup: &Backup) -> std::io::Result<()> {
        put(key, "ProxyServer", &backup.server)?;
        put(key, "ProxyOverride", &backup.bypass)?;
        put(key, "AutoConfigURL", &backup.auto_config)?;
        match backup.enabled {
            Some(value) => key.set_value("ProxyEnable", &value)?,
            None => {
                let _ = key.delete_value("ProxyEnable");
            }
        }
        Ok(())
    }

    fn notify() {
        use windows_sys::Win32::Networking::WinInet::{
            InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
        };
        unsafe {
            InternetSetOptionW(
                std::ptr::null_mut(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                std::ptr::null_mut(),
                0,
            );
            InternetSetOptionW(
                std::ptr::null_mut(),
                INTERNET_OPTION_REFRESH,
                std::ptr::null_mut(),
                0,
            );
        }
    }
    /// network.dart SystemProxySection: the server and its bypass list
    /// (wininet.rs bypass_list), or in PAC mode the script's URL with the
    /// manual proxy off (windows.rs PROXY_TYPE_AUTO_PROXY_URL).
    pub fn enable(dir: &Path, target: &crate::system_proxy::Target) -> Result<()> {
        use crate::system_proxy::Target;
        let backup_file = dir.join("proxy-backup.json");
        if backup_file.exists() {
            bail!("存在待恢复的系统代理记录，请先点击恢复原设置");
        }
        let key =
            RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(KEY, KEY_READ | KEY_WRITE)?;
        let (installed, pac) = match target {
            Target::Manual { server, .. } => (server.clone(), false),
            Target::Pac { url } => (url.clone(), true),
        };
        let backup = Backup {
            enabled: key.get_value("ProxyEnable").ok(),
            server: key.get_value("ProxyServer").ok(),
            installed,
            bypass: key.get_value("ProxyOverride").ok(),
            auto_config: key.get_value("AutoConfigURL").ok(),
            pac,
        };
        std::fs::write(&backup_file, serde_json::to_vec(&backup)?)?;
        let result = (|| -> Result<()> {
            match target {
                Target::Manual { server, bypass } => {
                    key.set_value("ProxyServer", server)?;
                    key.set_value("ProxyOverride", bypass)?;
                    let _ = key.delete_value("AutoConfigURL");
                    key.set_value("ProxyEnable", &1u32)?;
                }
                Target::Pac { url } => {
                    key.set_value("AutoConfigURL", url)?;
                    key.set_value("ProxyEnable", &0u32)?;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            // Even a partial registry write is rolled back before reporting failure.
            put_back(&key, &backup)?;
            notify();
            let _ = std::fs::remove_file(backup_file);
            return Err(error);
        }
        notify();
        Ok(())
    }
    pub fn restore(dir: &Path) -> Result<()> {
        let backup_file = dir.join("proxy-backup.json");
        if !backup_file.exists() {
            return Ok(());
        }
        let backup: Backup = serde_json::from_slice(&std::fs::read(&backup_file)?)?;
        let key =
            RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(KEY, KEY_READ | KEY_WRITE)?;
        let current: String = key.get_value("ProxyServer").unwrap_or_default();
        let current_enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
        let current_pac: String = key.get_value("AutoConfigURL").unwrap_or_default();
        // A later change made by another app or the user takes precedence.
        let ours = if backup.pac {
            current_pac == backup.installed
        } else {
            current == backup.installed && current_enabled == 1
        };
        if ours {
            put_back(&key, &backup)?;
            notify();
        }
        std::fs::remove_file(backup_file)?;
        Ok(())
    }
    pub fn memory() -> String {
        use windows_sys::Win32::System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::GetCurrentProcess,
        };
        unsafe {
            let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            if GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut counters,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ) != 0
            {
                return crate::api::bytes(counters.WorkingSetSize as u64);
            }
        }
        "不可用".into()
    }
}
#[cfg(windows)]
pub use windows::{enable as enable_proxy, memory, restore as restore_proxy};
#[cfg(not(windows))]
pub fn enable_proxy(_: &Path, _: &crate::system_proxy::Target) -> Result<()> {
    bail!("当前版本的系统代理仅支持 Windows")
}
#[cfg(not(windows))]
pub fn restore_proxy(_: &Path) -> Result<()> {
    Ok(())
}
#[cfg(not(windows))]
pub fn memory() -> String {
    "不可用".into()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn single_instance_event_wakes_owner_and_releases_cleanly() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("flclash-instance-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        let owner = Instance::acquire(&dir).unwrap().unwrap();
        assert!(Instance::acquire_for_check(&dir).unwrap().is_none());
        assert!(!owner.show_requested());
        assert!(Instance::acquire(&dir).unwrap().is_none());
        assert!(owner.show_requested());
        assert!(!owner.show_requested());
        drop(owner);
        assert!(Instance::acquire(&dir).unwrap().is_some());
        std::fs::remove_dir(dir).unwrap();
    }
}

#[cfg(windows)]
pub fn copy_text(text: &str) -> Result<()> {
    clipboard_win::set_clipboard_string(text)
        .map_err(|_| anyhow::anyhow!("复制链接失败，请稍后重试"))
}
#[cfg(not(windows))]
pub fn copy_text(_: &str) -> Result<()> {
    bail!("此平台尚未接入剪贴板")
}
#[cfg(not(windows))]
pub fn choose_profile_export(_: &str) -> Result<Option<String>> {
    bail!("此平台尚未接入配置导出文件选择器")
}

/// Windows' text size (Settings > Accessibility > Text size), as
/// systemTextScaleOf reads the platform's text scale; 1.0 when unset.
pub fn system_text_scale() -> f64 {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        return RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Accessibility")
            .and_then(|key| key.get_value::<u32, _>("TextScaleFactor"))
            .map(|v| f64::from(v) / 100.0)
            .unwrap_or(1.0);
    }
    #[cfg(not(windows))]
    {
        1.0
    }
}

/// system_fonts.dart _directWriteFamilies: the system font collection's
/// family names, en-us where a family has one, else its first name.
pub fn system_font_families() -> Vec<String> {
    #[cfg(windows)]
    {
        return crate::appearance::sort_font_families(unsafe { direct_write_families() }.unwrap_or_default());
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
unsafe fn direct_write_families() -> Option<Vec<String>> {
    use std::ffi::c_void;
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type Create = unsafe extern "system" fn(i32, *const GUID, *mut *mut c_void) -> i32;
    // The COM slot `index` of an interface pointer.
    unsafe fn slot(object: *mut c_void, index: usize) -> *const c_void {
        let table = *(object as *const *const *const c_void);
        *table.add(index)
    }
    unsafe fn release(object: *mut c_void) {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(slot(object, 2));
        f(object);
    }
    let name: Vec<u16> = "dwrite.dll\0".encode_utf16().collect();
    let module = LoadLibraryW(name.as_ptr());
    if module.is_null() {
        return None;
    }
    let create: Create = std::mem::transmute(GetProcAddress(module, b"DWriteCreateFactory\0".as_ptr())?);
    // IID_IDWriteFactory b859ee5a-d838-4b5b-a2e8-1adc7d93db48.
    let iid = GUID::from_u128(0xb859ee5a_d838_4b5b_a2e8_1adc7d93db48);
    let mut factory = std::ptr::null_mut();
    if create(0, &iid, &mut factory) < 0 || factory.is_null() {
        return None;
    }
    let mut collection = std::ptr::null_mut();
    let get_collection: unsafe extern "system" fn(*mut c_void, *mut *mut c_void, i32) -> i32 = std::mem::transmute(slot(factory, 3));
    if get_collection(factory, &mut collection, 0) < 0 || collection.is_null() {
        release(factory);
        return None;
    }
    let count: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(slot(collection, 3));
    let family_at: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 = std::mem::transmute(slot(collection, 4));
    let locale: Vec<u16> = "en-us\0".encode_utf16().collect();
    let mut out = Vec::new();
    for i in 0..count(collection) {
        let mut family = std::ptr::null_mut();
        if family_at(collection, i, &mut family) < 0 || family.is_null() {
            continue;
        }
        let mut names = std::ptr::null_mut();
        let get_names: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 = std::mem::transmute(slot(family, 6));
        if get_names(family, &mut names) >= 0 && !names.is_null() {
            let find: unsafe extern "system" fn(*mut c_void, *const u16, *mut u32, *mut i32) -> i32 = std::mem::transmute(slot(names, 4));
            let length: unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> i32 = std::mem::transmute(slot(names, 7));
            let string: unsafe extern "system" fn(*mut c_void, u32, *mut u16, u32) -> i32 = std::mem::transmute(slot(names, 8));
            let (mut index, mut exists) = (0u32, 0i32);
            let at = if find(names, locale.as_ptr(), &mut index, &mut exists) >= 0 && exists != 0 { index } else { 0 };
            let mut len = 0u32;
            if length(names, at, &mut len) >= 0 {
                let mut buffer = vec![0u16; len as usize + 1];
                if string(names, at, buffer.as_mut_ptr(), len + 1) >= 0 {
                    out.push(String::from_utf16_lossy(&buffer[..len as usize]));
                }
            }
            release(names);
        }
        release(family);
    }
    release(collection);
    release(factory);
    Some(out)
}

/// Read the Windows app theme, without changing system settings.
pub fn system_dark() -> bool {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        return RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
            .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"))
            .map(|v| v == 0)
            .unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Current-user startup entry; distinct from the original FlClash entry.
#[cfg(windows)]
fn read_launch(key: &winreg::RegKey) -> Result<Option<String>> {
    match key.get_value("FlClashRS") {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
#[cfg(windows)]
fn write_launch(key: &winreg::RegKey, value: Option<&str>) -> Result<()> {
    if let Some(v) = value {
        key.set_value("FlClashRS", &v)?;
    } else {
        match key.delete_value("FlClashRS") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
#[cfg(windows)]
pub fn auto_launch_value() -> Result<Option<String>> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
    {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    read_launch(&key)
}
#[cfg(windows)]
pub fn set_auto_launch_value(value: Option<&str>) -> Result<()> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
        RegKey,
    };
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        KEY_SET_VALUE,
    )?;
    write_launch(&key, value)
}
#[cfg(not(windows))]
pub fn auto_launch_value() -> Result<Option<String>> {
    Ok(None)
}
#[cfg(not(windows))]
pub fn set_auto_launch_value(_: Option<&str>) -> Result<()> {
    bail!("当前平台未实现开机启动")
}
pub fn auto_launch_command(path: &Path) -> Result<String> {
    let text = path.to_str().context("启动路径不是有效的 Unicode")?;
    if !path.is_absolute() || text.contains('"') {
        bail!("无效的启动路径");
    }
    Ok(format!("\"{text}\""))
}
#[cfg(all(test, windows))]
mod auto_launch_tests {
    use super::*;
    #[test]
    fn registry_values_and_quoted_unicode_paths_roundtrip_in_isolated_key() {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        let name = format!(
            "Software\\FlClashRS\\Tests\\Startup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                assert!(self.0.starts_with("Software\\FlClashRS\\Tests\\Startup-"));
                let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey(&self.0);
            }
        }
        let _cleanup = Cleanup(name.clone());
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&name)
            .unwrap();
        let command = auto_launch_command(Path::new("D:\\应用 程序\\FlClash RS.exe")).unwrap();
        assert!(command.starts_with('"') && command.ends_with('"'));
        assert!(read_launch(&key).unwrap().is_none());
        write_launch(&key, Some(&command)).unwrap();
        assert_eq!(read_launch(&key).unwrap(), Some(command));
        write_launch(&key, None).unwrap();
        assert!(read_launch(&key).unwrap().is_none());
        assert!(auto_launch_command(Path::new("relative.exe")).is_err());
    }
}
