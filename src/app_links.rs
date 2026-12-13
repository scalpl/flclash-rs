//! link.dart, protocol.dart and picker.dart: the profile link a web page's
//! `clash://install-config?url=…` or a QR code's picture carries, and
//! rust_api's window/link.rs hand-off from a second launch to the running one.
use anyhow::{anyhow, Context, Result};
use std::{ffi::OsString, path::Path};

/// protocol.dart protocolSchemes.
pub const SCHEMES: [&str; 3] = ["clash", "clashmeta", "flclash"];
/// Links waiting in the data directory for the running instance.
const FOLDER: &str = "links";
const LIMIT: u64 = 16 * 1024;
const QUEUE: usize = 16;
/// A picture decodes to at most this many pixels on a side.
const EXTENT: u32 = 12_000;

/// link.dart _handle / _installConfigUrl. The address is shown before it is
/// fetched; only a web address is taken.
pub fn install_url(link: &str) -> Option<String> {
    let uri = url::Url::parse(link.trim()).ok()?;
    if !SCHEMES.contains(&uri.scheme()) || !uri.host_str().is_some_and(|h| h.eq_ignore_ascii_case("install-config")) {
        return None;
    }
    let url = uri.query_pairs().find(|(k, _)| k == "url")?.1.trim().to_string();
    crate::rule_sets::url_issue(&url).is_none().then_some(url)
}

/// profileUrlFromQrCodes.
pub fn profile_link(values: impl IntoIterator<Item = String>) -> Option<String> {
    values.into_iter().find_map(|value| {
        let text = value.trim();
        if crate::link_import::is_share_link(text) || crate::rule_sets::url_issue(text).is_none() {
            return Some(text.to_string());
        }
        install_url(text)
    })
}

/// window/link.rs launch_links.
pub fn launch_links(arguments: impl IntoIterator<Item = OsString>) -> Vec<String> {
    arguments.into_iter().filter_map(|a| a.into_string().ok()).filter(|a| a.contains("://")).collect()
}

/// Leaves the links for whichever instance owns `dir`, this one included.
pub fn forward(dir: &Path, links: &[String]) -> Result<()> {
    let folder = dir.join(FOLDER);
    for (index, link) in links.iter().filter(|l| l.len() as u64 <= LIMIT && install_url(l).is_some()).take(QUEUE).enumerate() {
        std::fs::create_dir_all(&folder)?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
        let name = folder.join(format!("{stamp:032}-{index:02}-{}", std::process::id()));
        let partial = name.with_extension("part");
        std::fs::write(&partial, link)?;
        std::fs::rename(&partial, name.with_extension("link"))?;
    }
    Ok(())
}

/// The profile addresses left for this instance, oldest first. The files may
/// hold a token, so they go as they are read.
pub fn take(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir.join(FOLDER)) else { return Vec::new() };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "link")).collect();
    files.sort();
    let mut urls = Vec::new();
    for file in files {
        let text = std::fs::metadata(&file).ok().filter(|m| m.len() <= LIMIT).and_then(|_| std::fs::read_to_string(&file).ok());
        let _ = std::fs::remove_file(&file);
        if let Some(url) = text.and_then(|t| install_url(&t)).filter(|_| urls.len() < QUEUE) {
            urls.push(url);
        }
    }
    urls
}

/// picker.dart pickerConfigQRCode: the profile link in the picture at `path`.
pub fn read_picture(path: &Path) -> Result<String> {
    use image::GenericImageView;
    let mut reader = image::ImageReader::open(path).context("无法读取图片")?.with_guessed_format().context("无法读取图片")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(EXTENT);
    limits.max_image_height = Some(EXTENT);
    reader.limits(limits);
    let picture = reader.decode().map_err(|_| anyhow!("无法读取图片"))?;
    // A code drawn on a transparent ground reads as on paper.
    let (width, height) = picture.dimensions();
    let gray: Vec<u8> = picture
        .to_rgba8()
        .pixels()
        .map(|p| {
            let alpha = u32::from(p[3]);
            let luma = (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000;
            ((luma * alpha + 255 * (255 - alpha)) / 255) as u8
        })
        .collect();
    let (width, height) = (width as usize, height as usize);
    let mut found = codes(width, height, |x, y| gray[y * width + x]);
    if found.is_empty() {
        // A picture light on dark.
        found = codes(width, height, |x, y| 255 - gray[y * width + x]);
    }
    profile_link(found).ok_or_else(|| anyhow!("请上传有效的二维码"))
}

fn codes(width: usize, height: usize, pixel: impl Fn(usize, usize) -> u8) -> Vec<String> {
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| pixel(x, y));
    prepared.detect_grids().into_iter().filter_map(|grid| grid.decode().ok()).map(|(_, text)| text).collect()
}

/// protocol.dart registerWindows, which takes the schemes on every launch.
/// Here a scheme another installed program answers to stays with it, the
/// original FlClash above all.
#[cfg(windows)]
pub fn register() {
    let Ok(executable) = std::env::current_exe() else { return };
    for scheme in SCHEMES {
        let command = winreg::RegKey::predef(winreg::enums::HKEY_CLASSES_ROOT)
            .open_subkey(format!(r"{scheme}\shell\open\command"))
            .and_then(|key| key.get_value::<String, _>(""))
            .unwrap_or_default();
        if claims(&command, &executable, Path::exists) {
            crate::launch::register_url_scheme(scheme, &executable.to_string_lossy());
        }
    }
}
#[cfg(not(windows))]
pub fn register() {}

/// Whether the scheme whose handler is `command` is this program's to take.
#[cfg_attr(not(windows), allow(dead_code))]
fn claims(command: &str, executable: &Path, exists: impl Fn(&Path) -> bool) -> bool {
    let command = command.trim();
    let handler = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default(),
        // Unquoted, the path may hold spaces: it ends with its extension.
        None => {
            let lower = command.to_ascii_lowercase();
            lower.find(".exe").map_or(command, |end| &command[..end + 4])
        }
    };
    if handler.is_empty() {
        return true;
    }
    let path = Path::new(handler);
    if path == executable {
        return false;
    }
    // An earlier version of this program, whose file names carry the version.
    let ours = path.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("flclash-rs"));
    ours || !exists(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("flclash-rs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_an_install_link_with_a_web_address_is_taken() {
        let url = Some("https://sub.example.invalid/a?token=x y&b=1".to_string());
        assert_eq!(install_url("clash://install-config?url=https%3A%2F%2Fsub.example.invalid%2Fa%3Ftoken%3Dx+y%26b%3D1"), url);
        assert_eq!(install_url("FLCLASH://Install-Config?name=n&url=https://a.invalid").as_deref(), Some("https://a.invalid"));
        assert_eq!(install_url("clashmeta://install-config/?url=http://a.invalid").as_deref(), Some("http://a.invalid"));
        for other in [
            "clash://install-config",
            "clash://install-config?url=",
            "clash://install-config?url=C:/secret.yaml",
            "clash://install-config?url=file:///C:/secret.yaml",
            "clash://other?url=https://a.invalid",
            "sing-box://install-config?url=https://a.invalid",
            "not a link",
        ] {
            assert_eq!(install_url(other), None, "{other}");
        }
    }

    #[test]
    fn a_second_launch_hands_its_links_over_once() {
        let dir = temp("links");
        assert!(take(&dir).is_empty());
        let arguments = ["--background", "clash://install-config?url=https://a.invalid", "a.yaml", "clash://install-config?url=https://b.invalid"];
        let links = launch_links(arguments.map(OsString::from));
        assert_eq!(links.len(), 2);
        forward(&dir, &links).unwrap();
        forward(&dir, &["https://c.invalid".into()]).unwrap();
        assert_eq!(take(&dir), ["https://a.invalid", "https://b.invalid"]);
        assert!(take(&dir).is_empty());
        assert_eq!(std::fs::read_dir(dir.join(FOLDER)).unwrap().count(), 0, "nothing with a token is left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_scheme_stays_with_another_installed_program() {
        let ours = Path::new(r"D:\apps\FlClash-RS-v0.37.0.exe");
        let there = |_: &Path| true;
        assert!(claims("", ours, there));
        assert!(!claims(r#""C:\Program Files\FlClash\FlClash.exe" "%1""#, ours, there));
        assert!(!claims(r"C:\Program Files\FlClash\FlClash.exe %1", ours, there));
        assert!(claims(r#""C:\Program Files\FlClash\FlClash.exe" "%1""#, ours, |_| false), "uninstalled");
        assert!(claims(r#""D:\apps\FlClash-RS-v0.36.0.exe" "%1""#, ours, there), "an older version");
        assert!(!claims(r#""D:\apps\FlClash-RS-v0.37.0.exe" "%1""#, ours, there), "already this one");
    }

    #[test]
    fn a_picture_gives_up_its_profile_link() {
        let dir = temp("qr");
        let draw = |text: &str, name: &str, dark: image::Rgba<u8>, light: image::Rgba<u8>| {
            let code = qrcode::QrCode::new(text).unwrap();
            let (size, scale, quiet) = (code.width() as u32, 5, 4);
            let extent = (size + 2 * quiet) * scale;
            let picture = image::RgbaImage::from_fn(extent, extent, |x, y| {
                let (x, y) = (x / scale, y / scale);
                let inside = (quiet..quiet + size).contains(&x) && (quiet..quiet + size).contains(&y);
                if inside && code[((x - quiet) as usize, (y - quiet) as usize)] == qrcode::Color::Dark { dark } else { light }
            });
            let path = dir.join(name);
            picture.save(&path).unwrap();
            path
        };
        let (black, white) = (image::Rgba([0, 0, 0, 255]), image::Rgba([255; 4]));
        let plain = draw("https://sub.example.invalid/one", "plain.png", black, white);
        assert_eq!(read_picture(&plain).unwrap(), "https://sub.example.invalid/one");
        let clear = draw("clash://install-config?url=https://a.invalid", "clear.png", black, image::Rgba([0; 4]));
        assert_eq!(read_picture(&clear).unwrap(), "https://a.invalid");
        let dark = draw("trojan://fixture@a.invalid:443#Node", "dark.png", white, black);
        assert_eq!(read_picture(&dark).unwrap(), "trojan://fixture@a.invalid:443#Node");
        let other = draw("just text", "other.png", black, white);
        assert_eq!(read_picture(&other).unwrap_err().to_string(), "请上传有效的二维码");
        std::fs::write(dir.join("broken.png"), b"not a picture").unwrap();
        assert_eq!(read_picture(&dir.join("broken.png")).unwrap_err().to_string(), "无法读取图片");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
