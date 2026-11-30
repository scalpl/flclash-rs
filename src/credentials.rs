use anyhow::{bail, Context, Result};

#[cfg(windows)]
pub fn random_secret() -> Result<String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    let mut bytes = [0u8; 32];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        bail!("无法生成控制器密钥");
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// string.dart generateRandomSecret: letters and digits from the system
/// generator, without modulo bias.
#[cfg(windows)]
pub fn random_text(length: usize) -> Result<String> {
    use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut out = String::with_capacity(length);
    while out.len() < length {
        let mut bytes = [0u8; 64];
        let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        if status < 0 {
            bail!("无法生成随机文本");
        }
        // 248 = 4 * 62: larger bytes would favour the first letters.
        for b in bytes.into_iter().filter(|b| *b < 248) {
            if out.len() == length {
                break;
            }
            out.push(CHARS[(b % 62) as usize] as char);
        }
    }
    Ok(out)
}

#[cfg(windows)]
fn transform(input: &[u8], decrypt: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len())?,
        pbData: input.as_ptr() as *mut u8,
    };
    let mut output: CRYPT_INTEGER_BLOB = unsafe { std::mem::zeroed() };
    let entropy = b"FlClash-RS/credentials/v1";
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_ptr() as *mut u8,
    };
    let ok = unsafe {
        if decrypt {
            CryptUnprotectData(
                &blob,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &blob,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error())
            .context("Windows 密钥保护失败，请重新输入 Secret");
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(bytes)
}
#[cfg(windows)]
pub fn protect(secret: &str) -> Result<Vec<u8>> {
    transform(secret.as_bytes(), false)
}
#[cfg(windows)]
pub fn unprotect(bytes: &[u8]) -> Result<String> {
    String::from_utf8(transform(bytes, true)?).context("已保存的密钥格式错误")
}

#[cfg(not(windows))]
pub fn random_secret() -> Result<String> {
    bail!("此版本初始化仅支持 Windows")
}
#[cfg(not(windows))]
pub fn random_text(_: usize) -> Result<String> {
    bail!("此版本仅支持 Windows")
}
#[cfg(not(windows))]
pub fn protect(_: &str) -> Result<Vec<u8>> {
    bail!("此版本密钥保存仅支持 Windows")
}
#[cfg(not(windows))]
pub fn unprotect(_: &[u8]) -> Result<String> {
    bail!("此版本密钥读取仅支持 Windows")
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn secret_round_trips_without_plaintext_on_disk() {
        let secret = random_secret().unwrap();
        assert_eq!(secret.len(), 64);
        let bytes = protect(&secret).unwrap();
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
        assert_eq!(unprotect(&bytes).unwrap(), secret);
        assert!(unprotect(b"not a protected blob").is_err());
    }
}
