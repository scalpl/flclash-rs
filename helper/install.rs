//! services/helper/src/service/{install_copy,acl}.rs (v0.9.6 e64db21b): the
//! copy into Program Files and the check that only trusted accounts can write
//! where the service runs from. Adaptation: the helper, the core and its
//! library come from their own folders, and the core's digest is taken from
//! the bytes written and recorded on the service's command line instead of
//! being built into the helper.
#![cfg_attr(not(windows), allow(dead_code))]
use std::collections::BTreeSet;
use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};

const SYSTEM_SID: &str = "S-1-5-18";
const ADMINISTRATORS_SID: &str = "S-1-5-32-544";
const TRUSTED_INSTALLER_SID: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

pub const INHERIT_ONLY_ACE: u8 = 0x08;
/// GENERIC_ALL, GENERIC_WRITE, WRITE_OWNER, WRITE_DAC, DELETE, FILE_DELETE_CHILD,
/// FILE_APPEND_DATA (FILE_ADD_SUBDIRECTORY) and FILE_WRITE_DATA (FILE_ADD_FILE).
const WRITE_MASK: u32 = 0x5000_0000 | 0x000D_0000 | 0x0046;

pub struct AllowAce {
    pub sid: String,
    pub mask: u32,
    pub flags: u8,
}

/// `None` fields are what a volume without ACLs (FAT32, exFAT) reports.
pub struct SecurityDescriptor {
    pub owner: Option<String>,
    pub aces: Option<Vec<AllowAce>>,
}

pub fn check_install_security(descriptor: &SecurityDescriptor, owner_sid: &str) -> Result<(), String> {
    let trusted = |sid: &str| {
        [SYSTEM_SID, ADMINISTRATORS_SID, TRUSTED_INSTALLER_SID, owner_sid]
            .iter()
            .any(|trusted| sid.eq_ignore_ascii_case(trusted))
    };
    let (Some(owner), Some(aces)) = (&descriptor.owner, &descriptor.aces) else {
        return Err("no owner or DACL".to_string());
    };
    if !trusted(owner) {
        return Err(format!("owned by {owner}"));
    }
    match aces
        .iter()
        .find(|ace| ace.flags & INHERIT_ONLY_ACE == 0 && ace.mask & WRITE_MASK != 0 && !trusted(&ace.sid))
    {
        Some(ace) => Err(format!("writable by {} (mask 0x{:08x})", ace.sid, ace.mask)),
        None => Ok(()),
    }
}

/// Makes `destination` hold `files` (installed name, source path), leaving a
/// file that already has the same bytes alone and removing what is not
/// listed. Everything is read before anything is written, and the core's
/// digest is taken from the bytes that are written, so a swap of a source
/// file during the copy cannot reach the recorded digest.
pub fn sync_install_dir(destination: &Path, files: &[(&str, PathBuf)], core: &str) -> Result<String, Error> {
    let names: BTreeSet<&str> = files.iter().map(|(name, _)| *name).collect();
    let mut contents = Vec::with_capacity(files.len());
    let mut digest = None;
    for (name, source) in files {
        let bytes = fs::read(source)?;
        if *name == core {
            digest = Some(sha256_hex(&bytes));
        }
        contents.push((*name, bytes));
    }
    let digest = digest.ok_or_else(|| Error::other("the core is not among the files to install"))?;
    fs::create_dir_all(destination)?;
    for (name, bytes) in contents {
        let target = destination.join(name);
        if fs::read(&target).is_ok_and(|held| held == bytes) {
            continue;
        }
        let staged = destination.join(format!("{name}.new"));
        fs::write(&staged, &bytes)?;
        if let Err(error) = fs::rename(&staged, &target) {
            let _ = fs::remove_file(&staged);
            return Err(error);
        }
    }
    for entry in fs::read_dir(destination)? {
        let entry = entry?;
        let listed = entry.file_name().to_str().is_some_and(|name| names.contains(name));
        if !listed && entry.file_type()?.is_file() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(digest)
}

fn sha256_hex(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    const HELPER: &str = "Helper.exe";
    const CORE: &str = "Core.exe";
    const LIBRARY: &str = "lib.dll";

    struct Dirs(PathBuf);

    impl Dirs {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("helper-copy-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("package").join("core")).unwrap();
            let dirs = Dirs(root);
            fs::write(dirs.package().join(HELPER), b"helper v1").unwrap();
            fs::write(dirs.package().join("core").join(CORE), b"core v1").unwrap();
            fs::write(dirs.package().join("core").join(LIBRARY), b"library v1").unwrap();
            dirs
        }

        fn package(&self) -> PathBuf {
            self.0.join("package")
        }

        fn installed(&self) -> PathBuf {
            self.0.join("installed")
        }

        fn files(&self) -> Vec<(&'static str, PathBuf)> {
            vec![
                (HELPER, self.package().join(HELPER)),
                (CORE, self.package().join("core").join(CORE)),
                (LIBRARY, self.package().join("core").join(LIBRARY)),
            ]
        }
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sync(dirs: &Dirs) -> Result<String, Error> {
        sync_install_dir(&dirs.installed(), &dirs.files(), CORE)
    }

    fn modified(dirs: &Dirs, name: &str) -> SystemTime {
        fs::metadata(dirs.installed().join(name)).unwrap().modified().unwrap()
    }

    fn backdate(dirs: &Dirs, name: &str) -> SystemTime {
        let past = SystemTime::UNIX_EPOCH + Duration::from_secs(3600);
        fs::File::options().write(true).open(dirs.installed().join(name)).unwrap().set_modified(past).unwrap();
        past
    }

    #[test]
    fn copies_the_helper_the_core_and_the_library_and_reports_the_core_digest() {
        let dirs = Dirs::new("copies");
        assert_eq!(sync(&dirs).unwrap(), sha256_hex(b"core v1"));
        for (name, bytes) in [(HELPER, "helper v1"), (CORE, "core v1"), (LIBRARY, "library v1")] {
            assert_eq!(fs::read_to_string(dirs.installed().join(name)).unwrap(), bytes);
        }
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn leaves_an_up_to_date_copy_alone_and_replaces_a_changed_file() {
        let dirs = Dirs::new("up-to-date");
        sync(&dirs).unwrap();
        let past = backdate(&dirs, LIBRARY);
        fs::write(dirs.package().join(HELPER), b"helper v2").unwrap();
        sync(&dirs).unwrap();
        assert_eq!(modified(&dirs, LIBRARY), past);
        assert_eq!(fs::read_to_string(dirs.installed().join(HELPER)).unwrap(), "helper v2");
    }

    #[test]
    fn writes_nothing_when_a_source_is_missing_or_the_core_is_not_listed() {
        let dirs = Dirs::new("missing");
        fs::remove_file(dirs.package().join("core").join(LIBRARY)).unwrap();
        assert!(sync(&dirs).is_err());
        assert!(!dirs.installed().exists());
        let helper_only = [(HELPER, dirs.package().join(HELPER))];
        assert!(sync_install_dir(&dirs.installed(), &helper_only, CORE).is_err());
        assert!(!dirs.installed().exists());
    }

    #[test]
    fn removes_files_that_are_not_listed() {
        let dirs = Dirs::new("stale");
        sync(&dirs).unwrap();
        fs::write(dirs.installed().join("old.dll"), b"old").unwrap();
        // A Go core has no library: the copy a Concord core left is removed.
        let without_library: Vec<_> = dirs.files().into_iter().filter(|(name, _)| *name != LIBRARY).collect();
        sync_install_dir(&dirs.installed(), &without_library, CORE).unwrap();
        assert!(!dirs.installed().join("old.dll").exists());
        assert!(!dirs.installed().join(LIBRARY).exists());
        assert!(dirs.installed().join(CORE).exists());
    }

    const USER_SID: &str = "S-1-5-21-1004336348-1177238915-682003330-1001";
    const USERS_SID: &str = "S-1-5-32-545";
    const AUTHENTICATED_USERS_SID: &str = "S-1-5-11";
    const CREATOR_OWNER_SID: &str = "S-1-3-0";
    const FULL_CONTROL: u32 = 0x001F_01FF;
    const MODIFY: u32 = 0x0013_01BF;
    const READ_AND_EXECUTE: u32 = 0x0012_00A9;
    const GENERIC_ALL: u32 = 0x1000_0000;

    fn sd(owner: &str, aces: &[(&str, u32, u8)]) -> SecurityDescriptor {
        SecurityDescriptor {
            owner: Some(owner.to_string()),
            aces: Some(
                aces.iter().map(|&(sid, mask, flags)| AllowAce { sid: sid.to_string(), mask, flags }).collect(),
            ),
        }
    }

    #[test]
    fn allows_default_program_files() {
        let program_files = sd(
            TRUSTED_INSTALLER_SID,
            &[
                (TRUSTED_INSTALLER_SID, FULL_CONTROL, 0),
                (SYSTEM_SID, FULL_CONTROL, 0),
                (ADMINISTRATORS_SID, FULL_CONTROL, 0),
                (USERS_SID, READ_AND_EXECUTE, 0),
                (CREATOR_OWNER_SID, GENERIC_ALL, INHERIT_ONLY_ACE),
            ],
        );
        assert_eq!(check_install_security(&program_files, USER_SID), Ok(()));
    }

    #[test]
    fn allows_a_folder_only_its_owner_and_administrators_write() {
        let owned = sd(
            &USER_SID.to_ascii_lowercase(),
            &[(SYSTEM_SID, FULL_CONTROL, 0), (ADMINISTRATORS_SID, FULL_CONTROL, 0), (USER_SID, FULL_CONTROL, 0)],
        );
        assert_eq!(check_install_security(&owned, USER_SID), Ok(()));
    }

    #[test]
    fn rejects_directory_inheriting_authenticated_users_modify() {
        let tools = sd(USER_SID, &[(USER_SID, FULL_CONTROL, 0), (AUTHENTICATED_USERS_SID, MODIFY, 0)]);
        assert_eq!(
            check_install_security(&tools, USER_SID),
            Err(format!("writable by {AUTHENTICATED_USERS_SID} (mask 0x{MODIFY:08x})"))
        );
        assert_eq!(
            check_install_security(&sd(USERS_SID, &[]), USER_SID),
            Err(format!("owned by {USERS_SID}"))
        );
    }

    #[test]
    fn rejects_volume_without_acls() {
        let fat32 = SecurityDescriptor { owner: None, aces: None };
        assert!(check_install_security(&fat32, USER_SID).is_err());
    }
}
