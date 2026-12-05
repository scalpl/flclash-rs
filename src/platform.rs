use anyhow::{bail, Context, Result};
use std::{
    path::Path,
    process::{Child, Command, Stdio},
};

/// Whether this process runs elevated: a core it starts may then create the
/// TUN adapter; otherwise Windows refuses with "Access is denied".
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}
#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    true
}
/// `%ProgramFiles%` from the known folder, not the environment.
#[cfg(windows)]
pub fn program_files() -> Result<std::path::PathBuf> {
    use windows_sys::{core::GUID, Win32::{System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath}};
    const PROGRAM_FILES: GUID = GUID {
        data1: 0x905e63b6,
        data2: 0xc1bf,
        data3: 0x494e,
        data4: [0xb2, 0x9c, 0x65, 0xb7, 0x32, 0xd3, 0xd2, 0x1a],
    };
    let mut path = std::ptr::null_mut();
    // SAFETY: the returned buffer is freed with CoTaskMemFree.
    let status = unsafe { SHGetKnownFolderPath(&PROGRAM_FILES, 0, std::ptr::null_mut(), &mut path) };
    if status < 0 || path.is_null() {
        bail!("无法定位 Program Files（{status:#x}）");
    }
    let value = unsafe {
        let length = (0..).take_while(|i| *path.add(*i) != 0).count();
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(path, length));
        CoTaskMemFree(path as *const std::ffi::c_void);
        value
    };
    Ok(value.into())
}
#[cfg(not(windows))]
pub fn program_files() -> Result<std::path::PathBuf> {
    bail!("此平台没有 Program Files")
}
/// system.dart Windows.runas: ShellExecute's "runas" verb shows one UAC
/// prompt; this waits for the elevated process and returns its exit code.
#[cfg(windows)]
pub fn run_elevated(program: &std::path::Path, arguments: &str, timeout: std::time::Duration) -> Result<u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
    };
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let file: Vec<u16> = program.as_os_str().encode_wide().chain(Some(0)).collect();
    let parameters: Vec<u16> = arguments.encode_utf16().chain(Some(0)).collect();
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.nShow = 0;
    // SAFETY: every string outlives the call; the process handle is closed.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(1223) {
                bail!("已取消管理员授权");
            }
            return Err(error).context("无法请求管理员授权");
        }
        if info.hProcess.is_null() {
            bail!("无法跟踪管理员进程");
        }
        let waited = WaitForSingleObject(info.hProcess, timeout.as_millis().min(u32::MAX as u128) as u32);
        let mut code = 1u32;
        let finished = waited == WAIT_OBJECT_0 && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        if !finished {
            bail!("管理员进程未在 {} 秒内结束", timeout.as_secs());
        }
        Ok(code)
    }
}
#[cfg(not(windows))]
pub fn run_elevated(_: &std::path::Path, _: &str, _: std::time::Duration) -> Result<u32> {
    bail!("此平台不支持管理员授权")
}
/// Windows.runas for a windowed tool: shown normally and not waited on.
#[cfg(windows)]
pub fn open_elevated(program: &std::path::Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let file: Vec<u16> = program.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.nShow = 1;
    // SAFETY: both strings outlive the call; no process handle is requested.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(1223) {
            bail!("已取消管理员授权");
        }
        return Err(error).context("无法以管理员身份启动");
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn open_elevated(_: &std::path::Path) -> Result<()> {
    bail!("此平台不支持管理员授权")
}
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
        if save { "备份" } else { "恢复" },
        // path.dart getBackupFileName.
        &if save { format!("FlClash_backup_{}.zip", chrono::Local::now().format("%Y-%m-%d")) } else { String::new() },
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
/// mitm.dart _export: the CA as `FlClash CA.crt`.
#[cfg(windows)]
pub fn choose_ca_export() -> Result<Option<String>> {
    choose_file(true, "证书 (*.crt)\0*.crt\0所有文件 (*.*)\0*.*\0\0", "crt", "导出证书", "FlClash CA.crt")
}
#[cfg(not(windows))]
pub fn choose_ca_export() -> Result<Option<String>> {
    bail!("此平台尚未接入证书保存选择器")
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
    // Descriptions and the title in the interface language; the patterns
    // between them stay as they are.
    let filter: String = filter
        .split(' ')
        .enumerate()
        .map(|(i, part)| if i % 2 == 0 { crate::i18n::t(part) } else { part.into() })
        .collect::<Vec<_>>()
        .join(" ");
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let extension: Vec<u16> = extension.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = crate::i18n::t(title).encode_utf16().chain(Some(0)).collect();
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
    /// Builds before v0.9.4's system proxy kept the settings they replaced
    /// in proxy-backup.json; one left by a crash is put back once, while
    /// it is still the setting that build installed.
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
pub use windows::{memory, restore as restore_legacy_proxy};
#[cfg(not(windows))]
pub fn restore_legacy_proxy(_: &Path) -> Result<()> {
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

/// dynamic_color's Windows getAccentColor, read once at start as
/// bootstrap.dart does: the Explorer accent (ABGR), else DWM's
/// colorization colour. (The undocumented DwmGetColorizationParameters
/// step between them is left out; its registry fallback stays.)
pub fn system_accent_color() -> Option<u32> {
    static ACCENT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *ACCENT.get_or_init(|| {
        #[cfg(windows)]
        {
            use winreg::{enums::HKEY_CURRENT_USER, RegKey};
            let user = RegKey::predef(HKEY_CURRENT_USER);
            let read = |path: &str, name: &str| user.open_subkey(path).and_then(|k| k.get_value::<u32, _>(name)).ok();
            if let Some(abgr) = read(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentColorMenu") {
                return Some((abgr & 0xFF00FF00) + ((abgr & 0xFF) << 16) + ((abgr & 0xFF0000) >> 16));
            }
            read(r"Software\Microsoft\Windows\DWM", "ColorizationColor")
        }
        #[cfg(not(windows))]
        {
            None
        }
    })
}

/// system_fonts.dart _directWriteFamilies: the system font collection's
/// family names, en-us where a family has one, else its first name.
pub fn system_font_families() -> Vec<String> {
    // v0.9.4 45df624: rust_api fonts (DirectWrite, en-us names, sorted).
    crate::fonts::system_families().unwrap_or_default()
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
        // launch/entries.rs run_value: the unquoted path, as upstream writes it.
        let command = "D:\\应用 程序\\FlClash RS.exe".to_string();
        assert!(read_launch(&key).unwrap().is_none());
        write_launch(&key, Some(&command)).unwrap();
        assert_eq!(read_launch(&key).unwrap(), Some(command));
        write_launch(&key, None).unwrap();
        assert!(read_launch(&key).unwrap().is_none());
    }
}
