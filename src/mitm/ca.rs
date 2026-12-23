//! The local certificate authority the MITM proxy signs decrypted hosts with.
//! The key never leaves the data directory in clear: it is DPAPI-protected like
//! the controller secret, while the certificate itself is public.
use super::{base64, MitmCertificate};
use anyhow::{bail, Context, Result};
use chrono::Datelike;
use rcgen::{
    date_time_ymd, BasicConstraints, Certificate, CertificateParams, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

const CERT_FILE: &str = "ca.pem";
const KEY_FILE: &str = "ca-key.dpapi";
const INFO_FILE: &str = "ca.json";
const CA_DAYS: i64 = 3650;
const LEAF_DAYS: i64 = 365;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issued {
    pub cert_pem: String,
    pub key_pem: String,
}

impl Issued {
    pub fn pair(&self) -> (String, String) {
        (self.cert_pem.clone(), self.key_pem.clone())
    }
}

struct Cache {
    order: VecDeque<String>,
    entries: HashMap<String, Issued>,
}

/// One CA per data directory. `Arc<Authority>` is shared by the proxy threads.
pub struct Authority {
    directory: PathBuf,
    pem: String,
    certificate: Certificate,
    key: KeyPair,
    info: MitmCertificate,
    cache: Mutex<Cache>,
}

impl Authority {
    /// Creates the CA on first use and reloads the same one afterwards. A data
    /// directory with only some of the files is an error: silently replacing it
    /// would invalidate an already trusted certificate.
    pub fn load_or_create(data: &Path) -> Result<Self> {
        let directory = data.join("mitm");
        fs::create_dir_all(&directory).context("无法创建 MITM 数据目录")?;
        let cert_path = directory.join(CERT_FILE);
        let key_path = directory.join(KEY_FILE);
        let info_path = directory.join(INFO_FILE);
        let present = [cert_path.exists(), key_path.exists(), info_path.exists()];
        if present.iter().any(|exists| *exists) && !present.iter().all(|exists| *exists) {
            bail!("MITM 证书文件不完整，请先删除 {} 后重新生成", directory.display());
        }
        if present.iter().all(|exists| *exists) {
            return Self::load(directory, cert_path, key_path, info_path);
        }
        let authority = Self::generate(directory.clone())?;
        write_atomic(&cert_path, authority.pem.as_bytes())?;
        write_atomic(
            &key_path,
            &crate::credentials::protect(&authority.key.serialize_pem())?,
        )?;
        write_atomic(&info_path, &serde_json::to_vec_pretty(&authority.info)?)?;
        Ok(authority)
    }

    fn load(
        directory: PathBuf,
        cert_path: PathBuf,
        key_path: PathBuf,
        info_path: PathBuf,
    ) -> Result<Self> {
        let pem = fs::read_to_string(&cert_path).context("无法读取 MITM CA 证书")?;
        let info: MitmCertificate =
            serde_json::from_slice(&fs::read(&info_path)?).context("MITM CA 信息损坏")?;
        let key_pem = crate::credentials::unprotect(&fs::read(&key_path)?)?;
        let key = KeyPair::from_pem(&key_pem).context("MITM CA 私钥损坏")?;
        let params =
            CertificateParams::from_ca_cert_pem(&pem).context("MITM CA 证书无法解析")?;
        let certificate = params.self_signed(&key)?;
        if fingerprint(&pem) != info.fingerprint {
            bail!("MITM CA 证书与保存的指纹不一致");
        }
        Ok(Self {
            directory,
            pem,
            certificate,
            key,
            info,
            cache: Mutex::new(Cache {
                order: VecDeque::new(),
                entries: HashMap::new(),
            }),
        })
    }

    fn generate(directory: PathBuf) -> Result<Self> {
        let suffix: String = crate::credentials::random_secret()?
            .chars()
            .take(8)
            .collect::<String>()
            .to_uppercase();
        let subject = format!("FlClash CA {suffix}");
        let now = chrono::Utc::now();
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, &subject);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        params.not_before = date_time_ymd(
            now.date_naive().year(),
            now.date_naive().month() as u8,
            now.date_naive().day() as u8,
        );
        let after = now + chrono::Duration::days(CA_DAYS);
        params.not_after = date_time_ymd(
            after.date_naive().year(),
            after.date_naive().month() as u8,
            after.date_naive().day() as u8,
        );
        let key = KeyPair::generate()?;
        let certificate = params.self_signed(&key)?;
        let pem = certificate.pem();
        let info = MitmCertificate {
            pem: pem.clone(),
            fingerprint: fingerprint(&pem),
            subject,
            not_before: rfc3339(now),
            not_after: rfc3339(after),
        };
        Ok(Self {
            directory,
            pem,
            certificate,
            key,
            info,
            cache: Mutex::new(Cache {
                order: VecDeque::new(),
                entries: HashMap::new(),
            }),
        })
    }

    pub fn info(&self) -> MitmCertificate {
        self.info.clone()
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Signs a certificate for one host, reusing the last one while it is in the
    /// bounded cache. Hostnames are case-insensitive.
    pub fn issue(&self, host: &str) -> Result<Issued> {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() {
            bail!("MITM 主机名为空");
        }
        if let Ok(mut cache) = self.cache.lock() {
            if let Some(issued) = cache.entries.get(&host).cloned() {
                if let Some(index) = cache.order.iter().position(|entry| entry == &host) {
                    cache.order.remove(index);
                }
                cache.order.push_back(host.clone());
                return Ok(issued);
            }
        }
        let issued = self.sign(&host)?;
        if let Ok(mut cache) = self.cache.lock() {
            let limit = super::limit(super::Platform::Desktop, "certificate-cache") as usize;
            if cache.entries.len() >= limit {
                if let Some(oldest) = cache.order.pop_front() {
                    cache.entries.remove(&oldest);
                }
            }
            cache.entries.insert(host.clone(), issued.clone());
            cache.order.push_back(host);
        }
        Ok(issued)
    }

    fn sign(&self, host: &str) -> Result<Issued> {
        let now = chrono::Utc::now();
        let mut params = CertificateParams::new(vec![host.to_string()])
            .with_context(|| format!("无效的 MITM 主机名：{host}"))?;
        params.distinguished_name.push(DnType::CommonName, host);
        params.is_ca = IsCa::NoCa;
        params.use_authority_key_identifier_extension = true;
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.not_before = date_time_ymd(
            now.date_naive().year(),
            now.date_naive().month() as u8,
            now.date_naive().day() as u8,
        );
        let after = now + chrono::Duration::days(LEAF_DAYS);
        params.not_after = date_time_ymd(
            after.date_naive().year(),
            after.date_naive().month() as u8,
            after.date_naive().day() as u8,
        );
        let key = KeyPair::generate()?;
        let certificate = params.signed_by(&key, &self.certificate, &self.key)?;
        Ok(Issued {
            cert_pem: certificate.pem(),
            key_pem: key.serialize_pem(),
        })
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes).with_context(|| format!("无法写入 {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("无法保存 {}", path.display()))?;
    Ok(())
}

fn fingerprint(pem: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, &pem_der(pem));
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn pem_der(pem: &str) -> Vec<u8> {
    let encoded: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    base64::decode(&encoded)
}

/// The saved CA's details, read without unlocking its key.
pub fn read_info(data: &Path) -> Option<MitmCertificate> {
    let bytes = fs::read(data.join("mitm").join(INFO_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The names Concord reads its CA by (crates/mitm/src/ca.rs).
const CORE_CERT_FILE: &str = "ca.crt";
const CORE_KEY_FILE: &str = "ca.key";

/// Hands the CA to the Concord core, which reads only a clear key. The copy
/// is there while decryption is on and its file is closed to other users;
/// the protected one stays the app's own.
pub fn share_with_core(data: &Path, enabled: bool) -> Result<()> {
    let directory = data.join("mitm");
    let (cert, key) = (directory.join(CORE_CERT_FILE), directory.join(CORE_KEY_FILE));
    if !enabled || read_info(data).is_none() {
        for path in [key, cert] {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error).with_context(|| format!("无法删除 {}", path.display()));
                }
                _ => {}
            }
        }
        return Ok(());
    }
    let pem = fs::read(directory.join(CERT_FILE)).context("无法读取 MITM CA 证书")?;
    let secret = crate::credentials::unprotect(&fs::read(directory.join(KEY_FILE))?)?;
    if fs::read(&key).ok().as_deref() != Some(secret.as_bytes()) {
        let temporary = key.with_extension("key.tmp");
        write_private(&temporary, secret.as_bytes()).context("无法写入内核使用的 CA 私钥")?;
        fs::rename(&temporary, &key).with_context(|| format!("无法保存 {}", key.display()))?;
    }
    if fs::read(&cert).ok().as_ref() != Some(&pem) {
        write_atomic(&cert, &pem)?;
    }
    Ok(())
}

/// A new file only its owner, administrators and SYSTEM may open.
#[cfg(windows)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use windows_sys::Win32::{
        Foundation::{LocalFree, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Security::{Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES},
        Storage::FileSystem::{CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL},
    };
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let sddl: Vec<u16> = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)".encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let handle = unsafe {
        CreateFileW(name.as_ptr(), GENERIC_WRITE, 0, &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut())
    };
    let failure = (handle == INVALID_HANDLE_VALUE).then(std::io::Error::last_os_error);
    unsafe {
        LocalFree(descriptor);
    }
    if let Some(error) = failure {
        return Err(error.into());
    }
    let mut file = unsafe { fs::File::from_raw_handle(handle) };
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(not(windows))]
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    Ok(fs::write(path, bytes)?)
}

/// mitm_trust.dart regenerate: the CA's files go, so the next use makes a
/// new one.
pub fn remove(data: &Path) -> Result<()> {
    for file in [CERT_FILE, KEY_FILE, INFO_FILE] {
        let path = data.join("mitm").join(file);
        if path.exists() {
            fs::remove_file(&path).with_context(|| format!("无法删除 {}", path.display()))?;
        }
    }
    Ok(())
}

/// certutil addresses a certificate by the SHA-1 thumbprint, without colons.
pub fn sha1_hex(pem: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &pem_der(pem));
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

/// Whether the current user's Root store already trusts this CA.
#[cfg(windows)]
pub fn trusted(pem: &str) -> Result<bool> {
    #[repr(C)]
    struct HashBlob {
        cb_data: u32,
        pb_data: *const u8,
    }
    use std::ffi::c_void;
    use windows_sys::Win32::Security::Cryptography::{
        CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext,
        CertOpenSystemStoreW, CERT_FIND_SHA1_HASH,
    };

    let hash = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &pem_der(pem));
    let mut name: Vec<u16> = "ROOT\0".encode_utf16().collect();
    let store = unsafe { CertOpenSystemStoreW(0, name.as_mut_ptr()) };
    if store.is_null() {
        bail!("无法打开当前用户的根证书库");
    }
    let blob = HashBlob {
        cb_data: hash.as_ref().len() as u32,
        pb_data: hash.as_ref().as_ptr(),
    };
    let context = unsafe {
        CertFindCertificateInStore(
            store,
            0x0001_0001, // X509_ASN_ENCODING | PKCS_7_ASN_ENCODING
            0,
            CERT_FIND_SHA1_HASH,
            &blob as *const HashBlob as *const c_void,
            std::ptr::null(),
        )
    };
    let found = !context.is_null();
    if found {
        unsafe {
            CertFreeCertificateContext(context);
        }
    }
    unsafe {
        CertCloseStore(store, 0);
    }
    Ok(found)
}

#[cfg(not(windows))]
pub fn trusted(_: &str) -> Result<bool> {
    Ok(false)
}

/// Installs into the current user's Root store; Windows shows its own
/// confirmation dialog and certutil blocks until it is answered.
#[cfg(windows)]
pub fn install(pem_path: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("certutil")
        .args(["-addstore", "-user", "Root"])
        .arg(pem_path)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .context("无法运行 certutil，请确认系统已安装证书工具")?;
    if !output.status.success() {
        bail!("安装 CA 失败：{}", command_text(&output));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn install(_: &Path) -> Result<()> {
    bail!("仅支持在 Windows 当前用户证书库安装 CA")
}

/// Removes the CA from the current user's Root store by SHA-1 thumbprint.
#[cfg(windows)]
pub fn uninstall(pem: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let hash = sha1_hex(pem);
    let output = std::process::Command::new("certutil")
        .args(["-user", "-delstore", "Root", hash.as_str()])
        .creation_flags(0x0800_0000)
        .output()
        .context("无法运行 certutil，请确认系统已安装证书工具")?;
    if !output.status.success() {
        bail!("移除 CA 失败：{}", command_text(&output));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn uninstall(_: &str) -> Result<()> {
    bail!("仅支持在 Windows 当前用户证书库移除 CA")
}

#[cfg(windows)]
fn command_text(output: &std::process::Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        if !text.is_empty() {
            text.push_str(" / ");
        }
        text.push_str(&stderr);
    }
    if text.len() > 400 {
        text.truncate(400);
    }
    if text.is_empty() {
        format!("certutil 退出码 {}", output.status)
    } else {
        text
    }
}

fn rfc3339(time: chrono::DateTime<chrono::Utc>) -> String {
    time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flclash-mitm-ca-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_generated_ca_reloads_with_the_same_fingerprint_and_signs() {
        let dir = temporary();
        let authority = Authority::load_or_create(&dir).unwrap();
        let info = authority.info();
        assert!(info.subject.starts_with("FlClash CA "));
        assert_eq!(info.subject.len(), "FlClash CA ".len() + 8);
        assert_eq!(info.fingerprint.split(':').count(), 32);
        assert_eq!(info.fingerprint, fingerprint(&info.pem));
        assert!(!info.not_before.is_empty() && !info.not_after.is_empty());
        assert!(dir.join("mitm/ca.pem").is_file());

        let key = fs::read(dir.join("mitm/ca-key.dpapi")).unwrap();
        assert!(!String::from_utf8_lossy(&key).contains("PRIVATE KEY"));

        let first = authority.issue("Example.COM").unwrap();
        assert_eq!(first, authority.issue("example.com").unwrap(), "cached");
        assert!(first.cert_pem.starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(first.key_pem.starts_with("-----BEGIN PRIVATE KEY-----"));
        assert_ne!(
            first.cert_pem,
            authority.issue("other.example").unwrap().cert_pem
        );

        drop(authority);
        let reloaded = Authority::load_or_create(&dir).unwrap();
        assert_eq!(reloaded.info().fingerprint, info.fingerprint);
        assert!(reloaded.issue("example.com").is_ok());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_incomplete_ca_directory_is_not_silently_replaced() {
        let dir = temporary();
        fs::create_dir_all(dir.join("mitm")).unwrap();
        fs::write(dir.join("mitm/ca.pem"), "-----BEGIN CERTIFICATE-----").unwrap();
        let error = Authority::load_or_create(&dir)
            .err()
            .expect("an incomplete CA must fail to load");
        assert!(error.to_string().contains("不完整"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn issued_certificates_are_bounded_by_the_cache() {
        let dir = temporary();
        let authority = Authority::load_or_create(&dir).unwrap();
        let limit = super::super::limit(super::super::Platform::Desktop, "certificate-cache");
        for index in 0..(limit + 4) {
            authority.issue(&format!("h{index}.example")).unwrap();
        }
        let cache = authority.cache.lock().unwrap();
        assert_eq!(cache.entries.len() as u64, limit);
        assert_eq!(cache.order.len() as u64, limit);
        drop(cache);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fresh_ca_is_not_trusted_and_has_a_thumbprint() {
        let dir = temporary();
        let authority = Authority::load_or_create(&dir).unwrap();
        let pem = authority.info().pem;
        assert!(!trusted(&pem).unwrap(), "a new CA must not be trusted");
        let hash = sha1_hex(&pem);
        assert_eq!(hash.len(), 40);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(hash, hash.to_uppercase());
        let _ = fs::remove_dir_all(dir);
    }
}
