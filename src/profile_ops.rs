//! Adaptation of upstream profiles.dart menu, preview.dart and ui/qr_matrix.dart.
use crate::store::{Settings, Store};
use anyhow::{bail, Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub fn file_name(label: &str) -> String {
    let mut name: String = label
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    name = name.trim().trim_end_matches(['.', ' ']).to_owned();
    if name.is_empty() {
        name = "配置".into();
    }
    let base = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && matches!(base.as_bytes()[3], b'1'..=b'9'))
    {
        name.insert(0, '_');
    }
    let lower = name.to_lowercase();
    if !lower.ends_with(".yaml") && !lower.ends_with(".yml") {
        name.push_str(".yaml");
    }
    name
}
pub fn raw(store: &Store, id: &str) -> Result<Vec<u8>> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        bail!("无效配置 ID");
    }
    if !store.profiles()?.iter().any(|p| p.id == id) {
        bail!("配置不存在");
    }
    let path = store.dir.join(format!("profiles/{id}.yaml"));
    if fs::metadata(&path)?.len() > 4 * 1024 * 1024 {
        bail!("配置文件超过 4 MiB");
    }
    fs::read(path).context("读取配置文件失败")
}
pub fn preview(store: &Store, settings: &Settings, id: &str) -> Result<String> {
    let raw = raw(store, id)?;
    let mut settings = settings.clone();
    settings.active_profile = id.into();
    String::from_utf8(store.runtime_content(&settings, &raw)?).context("配置编码无效")
}
/// Original edit.dart keeps the loaded document until validation succeeds.
/// The native adapter additionally rejects saves over a newer subscription download.
pub struct FileEdit {
    pub id: String,
    original: Vec<u8>,
}
/// File selection only replaces the editor draft; validation/commit happen on Save.
pub fn load_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let file = fs::File::open(path).context("无法读取选择的配置文件")?;
    if !file.metadata()?.is_file() {
        bail!("请选择普通配置文件");
    }
    let mut bytes = Vec::new();
    file.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 4 * 1024 * 1024 {
        bail!("配置文件超过 4 MiB");
    }
    String::from_utf8(bytes).context("配置不是 UTF-8 文本")
}
pub fn validate_runtime(store: &Store, runtime: &[u8]) -> Result<()> {
    let path = store
        .dir
        .join(format!("edit-candidate-{}.yaml", std::process::id()));
    let result = (|| {
        fs::write(&path, runtime)?;
        crate::bootstrap::validate(
            &crate::bootstrap::bundled_core().context("缺少配置校验内核")?,
            &store.dir,
            &path,
        )
    })();
    let _ = fs::remove_file(path);
    result
}
impl FileEdit {
    pub fn open(store: &Store, id: &str) -> Result<(Self, String)> {
        let original = raw(store, id)?;
        let text = String::from_utf8(original.clone()).context("配置不是 UTF-8 文本")?;
        Ok((
            Self {
                id: id.into(),
                original,
            },
            text,
        ))
    }
    pub fn candidate(&self, store: &Store, settings: &Settings, text: &str) -> Result<Vec<u8>> {
        if text.len() > 4 * 1024 * 1024 {
            bail!("配置文件超过 4 MiB");
        }
        if raw(store, &self.id)? != self.original {
            bail!("配置文件已被订阅更新或其它操作修改，请重新打开后编辑");
        }
        let mut candidate = settings.clone();
        candidate.active_profile = self.id.clone();
        store.runtime_content(&candidate, text.as_bytes())
    }
}
pub fn export(store: &Store, id: &str, target: &Path) -> Result<()> {
    let bytes = raw(store, id)?;
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let absolute = if target.exists() {
        target.canonicalize()?
    } else {
        parent
            .canonicalize()?
            .join(target.file_name().context("请选择导出文件")?)
    };
    let home = store.dir.canonicalize()?;
    if absolute.starts_with(home.join("profiles"))
        || [
            "profiles.json",
            "settings.json",
            "runtime.yaml",
            "overrides.yaml",
            "secret.dpapi",
        ]
        .iter()
        .any(|p| absolute == home.join(p))
    {
        bail!("导出不能覆盖本程序的配置存储文件，请另选位置");
    }
    let temporary = parent.join(format!(
        ".flclash-export-{}.tmp",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _temp = Temp(temporary.clone());
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, target).context("导出配置失败，原目标文件已保留")
}
pub fn qr(data: &str) -> Result<qrcode::QrCode> {
    use qrcode::{bits::Bits, EcLevel, QrCode, Version};
    if data.len() > 4096 {
        bail!("链接太长，无法生成二维码，请使用复制链接");
    }
    // Match upstream byte mode, UTF-8 ECI when code units exceed 255, M level, versions 1..40.
    for version in 1..=40 {
        let mut bits = Bits::new(Version::Normal(version));
        let encoded = (|| {
            if data.chars().any(|c| u32::from(c) > 255) {
                bits.push_eci_designator(26)?;
            }
            bits.push_byte_data(data.as_bytes())?;
            bits.push_terminator(EcLevel::M)
        })();
        if encoded.is_ok() {
            if let Ok(code) = QrCode::with_bits(bits, EcLevel::M) {
                return Ok(code);
            }
        }
    }
    bail!("链接太长，无法生成二维码，请使用复制链接")
}
pub fn qr_image(data: &str) -> Result<slint::Image> {
    let code = qr(data)?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .quiet_zone(true)
        .min_dimensions(256, 256)
        .build();
    slint::Image::load_from_svg_data(svg.as_bytes()).context("二维码显示失败")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::Profile;
    pub struct Fixture(pub Store);
    impl Fixture {
        pub fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "flclash-profile-menu-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(dir.join("profiles")).unwrap();
            Self(Store { dir })
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            assert_eq!(
                self.0.dir.canonicalize().unwrap().parent().unwrap(),
                std::env::temp_dir().canonicalize().unwrap()
            );
            fs::remove_dir_all(&self.0.dir).unwrap();
        }
    }
    #[test]
    fn selected_file_loading_preserves_text_and_rejects_invalid_or_oversize_input() {
        let f = Fixture::new();
        let path = f.0.dir.join("selected.yaml");
        let text = "# comment\r\nproxies: []\r\nrules: ['MATCH,DIRECT']\r\n";
        fs::write(&path, text).unwrap();
        assert_eq!(load_file(&path).unwrap(), text);
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(load_file(&path).is_err());
        fs::write(&path, vec![b'x'; 4 * 1024 * 1024 + 1]).unwrap();
        assert!(load_file(&path).unwrap_err().to_string().contains("4 MiB"));
        assert!(load_file(&f.0.dir.join("missing.yaml")).is_err());
    }
    #[test]
    fn file_edit_rejects_stale_or_deleted_documents_without_touching_files() {
        let f = Fixture::new();
        let original = b"# comment\nproxies: []\nrules: ['MATCH,DIRECT']\n";
        f.0.commit_profile(
            &Profile {
                id: "1".into(),
                ..Default::default()
            },
            original,
            None,
        )
        .unwrap();
        let (edit, text) = FileEdit::open(&f.0, "1").unwrap();
        assert_eq!(text.as_bytes(), original);
        let settings = Settings {
            secret: String::new(),
            ..Default::default()
        };
        assert!(edit.candidate(&f.0, &settings, "proxies: [").is_err());
        assert!(edit
            .candidate(&f.0, &settings, &"a".repeat(4 * 1024 * 1024 + 1))
            .is_err());
        let runtime = edit
            .candidate(&f.0, &settings, &text.replace("DIRECT", "REJECT"))
            .unwrap();
        assert!(String::from_utf8(runtime).unwrap().contains("MATCH,REJECT"));
        assert_eq!(raw(&f.0, "1").unwrap(), original);
        assert!(!f.0.dir.join("runtime.yaml").exists());
        f.0.write("profiles/1.yaml", b"proxies: []\n# newer")
            .unwrap();
        assert!(edit
            .candidate(&f.0, &settings, &text)
            .unwrap_err()
            .to_string()
            .contains("重新打开"));
        f.0.write("profiles.json", b"[]").unwrap();
        assert!(edit.candidate(&f.0, &settings, &text).is_err());
        assert!(FileEdit::open(&f.0, "../1").is_err());
    }
    #[test]
    fn export_preserves_raw_bytes_and_preview_applies_overrides_only_in_memory() {
        let f = Fixture::new();
        let raw = b"# preserve comment\nproxies: []\nrules: [\"MATCH,DIRECT\"]\nlog-level: info\n";
        f.0.commit_profile(
            &Profile {
                id: "1".into(),
                name: "demo".into(),
                ..Default::default()
            },
            raw,
            None,
        )
        .unwrap();
        f.0.write("overrides.yaml", b"log-level: warning\n")
            .unwrap();
        let settings = Settings {
            endpoint: "http://127.0.0.1:29483".into(),
            secret: "isolated-fixture".into(),
            managed_port: Some(29484),
            ..Default::default()
        };
        let preview: serde_yaml::Value =
            serde_yaml::from_str(&preview(&f.0, &settings, "1").unwrap()).unwrap();
        assert_eq!(preview["log-level"], "warning");
        assert_eq!(preview["external-controller"], "127.0.0.1:29483");
        let exported = f.0.dir.join("exported.yaml");
        export(&f.0, "1", &exported).unwrap();
        assert_eq!(fs::read(exported).unwrap(), raw);
        assert!(export(&f.0, "1", &f.0.dir.join("profiles/1.yaml")).is_err());
        assert_eq!(fs::read(f.0.dir.join("profiles/1.yaml")).unwrap(), raw);
    }
    #[test]
    fn export_names_and_qr_capacity_follow_source_rules() {
        assert_eq!(file_name("TAGMeta"), "TAGMeta.yaml");
        assert_eq!(file_name("demo.YML"), "demo.YML");
        assert_eq!(file_name("a/b:c"), "a_b_c.yaml");
        assert_eq!(file_name("CON"), "_CON.yaml");
        assert_eq!(qr(&"a".repeat(14)).unwrap().width(), 21);
        assert_eq!(qr(&"a".repeat(15)).unwrap().width(), 25);
        assert!(qr("https://example.invalid/订阅?token=示例").is_ok());
        assert!(qr(&"a".repeat(4000)).is_err());
    }
    #[test]
    #[cfg(windows)]
    fn failed_delete_restores_metadata_settings_runtime_and_raw_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fixture::new();
        let p = Profile {
            id: "1".into(),
            ..Default::default()
        };
        f.0.commit_profile(&p, b"proxies: []\n", Some(b"old-runtime"))
            .unwrap();
        let old = Settings {
            active_profile: "1".into(),
            secret: String::new(),
            ..Default::default()
        };
        f.0.save_settings(&old).unwrap();
        let before = fs::read(f.0.dir.join("settings.json")).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(f.0.dir.join("profiles/1.yaml"))
            .unwrap();
        let next = Settings {
            active_profile: String::new(),
            ..old.clone()
        };
        assert!(f.0.remove_profile("1", Some(&next), None).is_err());
        assert_eq!(fs::read(f.0.dir.join("settings.json")).unwrap(), before);
        assert_eq!(f.0.profiles().unwrap().len(), 1);
        assert_eq!(
            fs::read(f.0.dir.join("runtime.yaml")).unwrap(),
            b"old-runtime"
        );
        drop(lock);
        f.0.remove_profile("1", Some(&next), None).unwrap();
        assert!(f.0.profiles().unwrap().is_empty());
        assert!(f.0.settings().unwrap().active_profile.is_empty());
        assert!(!f.0.dir.join("runtime.yaml").exists());
        assert!(!f.0.dir.join("profiles/1.yaml").exists());
    }
}
