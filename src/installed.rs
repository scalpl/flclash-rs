//! Where a build the installer put in place keeps its data. Upstream's lives
//! in `%APPDATA%\com.follow\clash` whichever way it was unpacked; this
//! program's has a folder of its own there, and the portable build keeps
//! `data` beside itself. The first installed start takes over the portable
//! build's data, so nobody sets everything up twice.
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

const FOLDER: &str = "FlClash-RS";
/// Names the portable build must not hand over: what a run leaves behind,
/// and links waiting for the instance that was running.
const LEFT: [&str; 3] = ["update", "links", "editing"];

/// The portable build's data: the project's when run from its `dist`.
pub fn portable_home(executable: &Path) -> Option<PathBuf> {
    let parent = executable.parent()?;
    let project = parent
        .parent()
        .filter(|p| parent.file_name().is_some_and(|name| name == "dist") && p.join("Cargo.toml").is_file());
    Some(project.unwrap_or(parent).join("data"))
}

/// The folder for `executable`, made ready on an installed build's first start.
pub fn home(executable: &Path) -> Result<PathBuf> {
    if !crate::app_update::is_installed(executable) {
        return portable_home(executable).context("无法确定程序目录");
    }
    let home = PathBuf::from(std::env::var_os("APPDATA").context("未找到 Windows 应用数据目录")?).join(FOLDER);
    // A folder that is there, even one 清除数据 emptied, is never replaced.
    if !home.exists() {
        if let Some(old) = previous(executable) {
            adopt(&old, &home)?;
        }
    }
    Ok(home)
}

/// The portable build that last ran, by what it registered for this user.
#[cfg(windows)]
fn previous(current: &Path) -> Option<PathBuf> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let value = |key: &str, name: &str| user.open_subkey(key).ok()?.get_value::<String, _>(name).ok();
    let mut commands: Vec<String> = crate::app_links::SCHEMES
        .iter()
        .filter_map(|scheme| value(&format!(r"Software\Classes\{scheme}\shell\open\command"), ""))
        .collect();
    commands.extend(value(r"Software\Microsoft\Windows\CurrentVersion\Run", crate::launch::ID));
    commands.iter().filter_map(|command| program_of(command)).find(|program| is_portable(program, current))
}
#[cfg(not(windows))]
fn previous(_: &Path) -> Option<PathBuf> {
    None
}

/// The program a registered command starts.
fn program_of(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command,
    };
    (!program.is_empty()).then(|| program.into())
}

/// The original FlClash registers the same schemes: its name tells it apart.
fn is_portable(program: &Path, current: &Path) -> bool {
    let named = program
        .file_stem()
        .is_some_and(|name| name.to_string_lossy().to_ascii_lowercase().starts_with("flclash-rs"));
    named
        && program.parent() != current.parent()
        && !crate::app_update::is_installed(program)
        && portable_home(program).is_some_and(|home| home.join("settings.json").is_file())
}

/// Copies the data of the portable build `program` to `home`. The original
/// stays, and `home` appears only once everything is there.
fn adopt(program: &Path, home: &Path) -> Result<()> {
    let source = portable_home(program).context("无法确定程序目录")?;
    // Both would want the same ports and the system proxy.
    if crate::platform::Instance::acquire_for_check(&source)?.is_none() {
        bail!("便携版 FlClash RS 仍在运行。请先从托盘退出它，再启动安装版，以便沿用它的配置。");
    }
    let staging = home.with_extension("importing");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).context("无法清理上次未完成的数据迁移")?;
    }
    let copied = copy_tree(&source, &staging, &|name| !LEFT.contains(&name) && !name.ends_with(".log"))
        .and_then(|()| reset_core(&staging, program));
    if let Err(error) = copied {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error.context("沿用便携版数据失败"));
    }
    std::fs::rename(&staging, home).context("沿用便携版数据失败")
}

/// `wanted` judges the top level; links out of the folder are not followed.
fn copy_tree(from: &Path, to: &Path, wanted: &dyn Fn(&str) -> bool) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if !wanted(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy_tree(&entry.path(), &target, &|_| true)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target).with_context(|| format!("无法复制 {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// The core beside the portable build is not the installed one's.
fn reset_core(home: &Path, program: &Path) -> Result<()> {
    let file = home.join("settings.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&file)?).context("设置文件损坏，请检查 settings.json")?;
    let own = settings["core_path"].as_str().is_some_and(|core| {
        let core = Path::new(core);
        core.file_name().is_some_and(|name| name.eq_ignore_ascii_case("mihomo.exe"))
            && core.parent().and_then(Path::file_name).is_some_and(|name| name == "core")
            && portable_home(program).and_then(|data| data.parent().map(|root| core.starts_with(root))).unwrap_or(false)
    });
    if own {
        settings["core_path"] = "".into();
        std::fs::write(&file, serde_json::to_vec_pretty(&settings)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flclash-rs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_registered_command_names_its_program() {
        assert_eq!(program_of(r#""C:\a b\FlClash-RS.exe" "%1""#).unwrap(), Path::new(r"C:\a b\FlClash-RS.exe"));
        assert_eq!(program_of(r"C:\a b\FlClash-RS.exe").unwrap(), Path::new(r"C:\a b\FlClash-RS.exe"));
        assert_eq!(program_of(" "), None);
    }

    #[test]
    fn the_portable_data_moves_in_once_and_stays_behind() {
        let root = temp("adopt");
        let (old, new) = (root.join("portable"), root.join("Program Files"));
        for dir in ["core", "data/profiles", "data/update/1", "data/links"] {
            std::fs::create_dir_all(old.join(dir)).unwrap();
        }
        std::fs::create_dir_all(&new).unwrap();
        let program = old.join("FlClash-RS.exe");
        let core = old.join("core").join("mihomo.exe");
        std::fs::write(
            old.join("data/settings.json"),
            serde_json::json!({ "core_path": core.to_string_lossy(), "dark": true }).to_string(),
        )
        .unwrap();
        for file in ["data/profiles/1.yaml", "data/core.log", "data/update/1/setup.exe", "data/links/1.link"] {
            std::fs::write(old.join(file), "fixture").unwrap();
        }
        let current = new.join("FlClash-RS.exe");
        assert!(is_portable(&program, &current));
        assert!(!is_portable(&program, &program), "not its own");
        assert!(!is_portable(&old.join("FlClash.exe"), &current), "the original is left alone");

        let home = root.join("FlClash-RS");
        let running = crate::platform::Instance::acquire_for_check(&old.join("data")).unwrap().unwrap();
        assert!(adopt(&program, &home).unwrap_err().to_string().contains("仍在运行"));
        assert!(!home.exists(), "the next start tries again");
        drop(running);

        adopt(&program, &home).unwrap();
        assert!(home.join("profiles/1.yaml").is_file());
        assert!(["core.log", "update", "links"].iter().all(|name| !home.join(name).exists()));
        let settings: serde_json::Value = serde_json::from_slice(&std::fs::read(home.join("settings.json")).unwrap()).unwrap();
        assert_eq!((settings["core_path"].as_str(), settings["dark"].as_bool()), (Some(""), Some(true)));
        assert!(old.join("data/profiles/1.yaml").is_file() && !home.with_extension("importing").exists());

        std::fs::write(old.join("unins000.exe"), "").unwrap();
        assert!(!is_portable(&program, &current), "an installed one has no data to hand over");
        std::fs::remove_dir_all(root).unwrap();
    }
}
