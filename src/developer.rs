//! `lib/views/developer.dart` (v0.9.5): the developer page's 日志测试,
//! 修剪缓存 (`StoreAction.shakingStore` / `common/task.dart:shakeOrphanFiles`)
//! and 清除数据 (`StoreAction.handleClear` / `common/app_data.dart`).
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// `generateRandomString(minLength: 20, maxLength: 200)`: each character is
/// a CJK ideograph or a Latin letter / digit with equal odds.
fn random_text(seed: &mut u64) -> String {
    const LATIN: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut next = |bound: u64| {
        // xorshift64*: enough for filler text.
        *seed ^= *seed >> 12;
        *seed ^= *seed << 25;
        *seed ^= *seed >> 27;
        seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % bound
    };
    let length = 20 + next(181);
    (0..length)
        .map(|_| {
            if next(2) == 0 {
                char::from_u32(0x4E00 + next(0x9FA5 - 0x4E00 + 1) as u32).unwrap_or('一')
            } else {
                LATIN[next(LATIN.len() as u64) as usize] as char
            }
        })
        .collect()
}

/// 日志测试: `Log.app('[$i]…')` a thousand times, at the info level.
pub fn test_logs(count: usize) -> Vec<String> {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
        | 1;
    (0..count)
        .map(|i| format!("[info] [{i}]{}", random_text(&mut seed)))
        .collect()
}

/// `shakeOrphanFiles`: the files under `profiles/` whose stem is no live
/// profile, and the shared rule-set files (source and compiled `.mrs`)
/// whose stem is no live set. Folders are left alone.
pub fn orphan_files(
    home: &Path,
    profile_ids: &HashSet<String>,
    rule_files: &HashSet<String>,
) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    let mut scan = |dir: PathBuf, live: &HashSet<String>| {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !live.contains(stem) {
                targets.push(path);
            }
        }
    };
    scan(home.join("profiles"), profile_ids);
    scan(home.join("providers").join("rules"), rule_files);
    targets
}

/// Deletes [`orphan_files`]; a file that cannot go is skipped, as
/// `safeDeletePath` does. Returns how many went.
pub fn prune(home: &Path, profile_ids: &HashSet<String>, rule_files: &HashSet<String>) -> usize {
    orphan_files(home, profile_ids, rule_files)
        .into_iter()
        .filter(|path| std::fs::remove_file(path).is_ok())
        .count()
}

/// What 清除数据 removes: upstream clears the preferences, the database and
/// the profiles folder, and `profile.clearEffect` drops each profile's
/// provider folder. Here those are the settings and secret, the profile
/// index and files with the runtime file made from them, the app-level
/// overrides, icon sets and MITM module index, the profiles' provider
/// caches, and the external editor's drafts. Geo data, the core's cache,
/// MITM module files and certificate, logs and the rule-set files stay, as
/// upstream's home folder does; 修剪缓存 removes the orphaned rule sets.
pub const CLEARED: [&str; 10] = [
    "settings.json",
    "secret.dpapi",
    "profiles.json",
    "profiles",
    "runtime.yaml",
    "overrides.yaml",
    crate::icon_sets::FILE,
    "mitm/modules.json",
    "provider-cache",
    "editing",
];

/// Runs once the worker has stopped (and with it an owned core), so
/// nothing writes these files again. Tries every entry and reports the
/// first failure.
pub fn clear(home: &Path) -> Result<()> {
    let mut failure = None;
    for name in CLEARED {
        let path = home.join(name);
        let result = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            failure.get_or_insert(anyhow::anyhow!("{name}: {error}"));
        }
    }
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flclash-developer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("profiles")).unwrap();
        std::fs::create_dir_all(dir.join("providers/rules")).unwrap();
        dir
    }

    #[test]
    fn test_logs_are_numbered_info_lines_of_upstream_length() {
        let lines = test_logs(1000);
        assert_eq!(lines.len(), 1000);
        for (i, line) in lines.iter().enumerate() {
            let entry = crate::logs::Entry::new(0, line);
            assert_eq!(entry.level, "info");
            let text = entry.payload.strip_prefix(&format!("[{i}]")).unwrap();
            assert!((20..=200).contains(&text.chars().count()), "{line}");
        }
    }

    #[test]
    fn prune_removes_only_orphans_and_keeps_folders() {
        let dir = home("prune");
        for name in ["profiles/1.yaml", "profiles/2.yaml", "profiles/1.yaml.tmp", "providers/rules/aa", "providers/rules/aa.mrs", "providers/rules/bb", "providers/rules/bb.new.mrs"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        std::fs::create_dir_all(dir.join("profiles/3")).unwrap();
        let ids: HashSet<String> = ["1".to_string()].into();
        let sets: HashSet<String> = ["aa".to_string()].into();
        let mut found: Vec<_> = orphan_files(&dir, &ids, &sets)
            .into_iter()
            .map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        found.sort();
        assert_eq!(found, ["profiles/1.yaml.tmp", "profiles/2.yaml", "providers/rules/bb", "providers/rules/bb.new.mrs"]);
        assert_eq!(prune(&dir, &ids, &sets), 4);
        assert!(dir.join("profiles/1.yaml").is_file() && dir.join("providers/rules/aa.mrs").is_file());
        assert!(dir.join("profiles/3").is_dir());
        assert!(orphan_files(&dir, &ids, &sets).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_removes_the_listed_data_and_keeps_the_rest() {
        let dir = home("clear");
        std::fs::create_dir_all(dir.join("mitm/modules")).unwrap();
        std::fs::create_dir_all(dir.join("provider-cache/proxy-providers")).unwrap();
        for name in ["settings.json", "profiles.json", "profiles/1.yaml", "runtime.yaml", "mitm/modules.json", "mitm/modules/1.txt", "provider-cache/proxy-providers/a.yaml", "GEOIP.dat", "cache.db", "providers/rules/aa"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        clear(&dir).unwrap();
        for gone in ["settings.json", "profiles.json", "profiles", "runtime.yaml", "mitm/modules.json", "provider-cache"] {
            assert!(!dir.join(gone).exists(), "{gone}");
        }
        for kept in ["mitm/modules/1.txt", "GEOIP.dat", "cache.db", "providers/rules/aa"] {
            assert!(dir.join(kept).exists(), "{kept}");
        }
        // Nothing left to remove is not a failure.
        clear(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
