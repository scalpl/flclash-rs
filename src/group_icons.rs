//! Proxy group icons, from FlClash be847366 `lib/widgets/icon.dart`
//! (CommonTargetIcon, _decodeIcon, ImageCacheWidget, the 192 px decode
//! extent) and `lib/common/string.dart` (isSvg, getBase64): a group's
//! `icon` is inline base64 (`data:...;base64,`) or an http(s) URL, drawn
//! in place of GroupMonogram once it loads.
//!
//! Adaptations: remote icons are downloaded by a background thread through
//! the app's own proxy into a bounded disk cache (upstream uses
//! flutter_cache_manager); the window decodes them on demand.
use anyhow::{bail, Context, Result};
use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// _iconDecodeExtent.
const EXTENT: u32 = 192;
const MAX_ICON_BYTES: usize = 4 << 20;
const MAX_CACHE_BYTES: u64 = 64 << 20;
const MAX_QUEUED: usize = 512;
const CACHE_DIR: &str = "icon-cache";

/// string.dart isSvg.
pub fn is_svg(src: &str) -> bool {
    if src.starts_with("data:") {
        return src.starts_with("data:image/svg+xml");
    }
    url::Url::parse(src).map(|u| u.path().to_string()).unwrap_or_else(|_| src.to_string()).to_lowercase().ends_with(".svg")
}

/// Inline data for tests and previews.

pub fn base64_encode(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= chunk.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// _decodeIcon: the bytes after `base64,`.
pub fn inline(src: &str) -> Option<Vec<u8>> {
    use base64_lite::decode;
    let (_, data) = src.split_once("base64,")?;
    decode(data.trim())
}

pub fn remote(src: &str) -> bool {
    !src.contains("base64,") && url::Url::parse(src).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

pub fn cache_path(dir: &Path, src: &str) -> PathBuf {
    let digest = ring::digest::digest(&ring::digest::SHA256, src.as_bytes());
    let name: String = digest.as_ref().iter().take(16).map(|b| format!("{b:02x}")).collect();
    dir.join(CACHE_DIR).join(name)
}

fn looks_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
    head.contains("<svg")
}

/// Decoded pixels at most EXTENT on a side, or SVG text.
pub enum Decoded {
    Svg(Vec<u8>),
    Rgba { width: u32, height: u32, pixels: Vec<u8> },
}

pub fn decode(src: &str, bytes: Vec<u8>) -> Option<Decoded> {
    if is_svg(src) || looks_svg(&bytes) {
        return Some(Decoded::Svg(bytes));
    }
    let image = image::load_from_memory(&bytes).ok()?;
    let image = if image.width() > EXTENT || image.height() > EXTENT {
        image.thumbnail(EXTENT, EXTENT)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    Some(Decoded::Rgba { width: rgba.width(), height: rgba.height(), pixels: rgba.into_raw() })
}

/// The bytes a source draws from now: inline data, or a cached download.
pub fn bytes(dir: &Path, src: &str) -> Option<Vec<u8>> {
    if src.is_empty() {
        return None;
    }
    if let Some(data) = inline(src) {
        return Some(data);
    }
    std::fs::read(cache_path(dir, src)).ok().filter(|b| !b.is_empty())
}

pub fn fetch(url: &str, proxy: Option<&str>) -> Result<Vec<u8>> {
    if !remote(url) {
        bail!("图标地址无效");
    }
    let mut client = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .danger_accept_invalid_certs(crate::http_prefs::accept_invalid_certs());
    if let Some(proxy) = proxy {
        client = client.proxy(reqwest::Proxy::all(proxy)?);
    }
    let response = client.build()?.get(url).send().map_err(crate::network_error::transport)?;
    if !response.status().is_success() {
        return Err(crate::network_error::status(response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    response.take(MAX_ICON_BYTES as u64 + 1).read_to_end(&mut bytes).context("读取图标失败")?;
    if bytes.len() > MAX_ICON_BYTES || bytes.is_empty() {
        bail!("图标为空或过大");
    }
    if decode(url, bytes.clone()).is_none() {
        bail!("图标格式无法识别");
    }
    Ok(bytes)
}

/// Keeps the cache under its size by dropping the oldest files.
fn trim(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir.join(CACHE_DIR)) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= MAX_CACHE_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// One background downloader: sources are fetched once per session, and
/// the revision moves when a new icon lands so the window redraws.
pub struct Fetcher {
    tx: mpsc::SyncSender<(String, Option<String>)>,
    asked: Mutex<HashSet<String>>,
    pub revision: Arc<AtomicU64>,
    /// The proxy the worker last gave; None until the worker runs, so a
    /// window without one (the offscreen previews) never downloads.
    proxy: Mutex<Option<Option<String>>>,
    dir: PathBuf,
}

/// The one fetcher of the process, shared by the worker (group icons) and
/// the window (the icon picker's tiles as they are drawn).
pub fn shared(dir: &Path) -> Arc<Fetcher> {
    static SHARED: std::sync::OnceLock<Arc<Fetcher>> = std::sync::OnceLock::new();
    SHARED.get_or_init(|| Arc::new(Fetcher::new(dir.to_path_buf()))).clone()
}

impl Fetcher {
    pub fn new(dir: PathBuf) -> Self {
        let self_dir = dir.clone();
        let (tx, rx) = mpsc::sync_channel::<(String, Option<String>)>(MAX_QUEUED);
        let revision = Arc::new(AtomicU64::new(0));
        let done = revision.clone();
        std::thread::Builder::new()
            .name("group-icons".into())
            .spawn(move || {
                let mut pending = VecDeque::new();
                while let Ok(job) = rx.recv() {
                    pending.push_back(job);
                    while let Ok(more) = rx.try_recv() {
                        pending.push_back(more);
                    }
                    while let Some((url, proxy)) = pending.pop_front() {
                        let path = cache_path(&dir, &url);
                        if path.exists() {
                            continue;
                        }
                        if let Ok(bytes) = fetch(&url, proxy.as_deref()) {
                            let _ = std::fs::create_dir_all(dir.join(CACHE_DIR));
                            let partial = path.with_extension("part");
                            if std::fs::write(&partial, &bytes).is_ok() && std::fs::rename(&partial, &path).is_ok() {
                                trim(&dir);
                                done.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
            })
            .expect("icon thread");
        Self { tx, asked: Mutex::new(HashSet::new()), revision, proxy: Mutex::new(None), dir: self_dir }
    }

    /// A tile drawn from the window: fetched through the worker's proxy.
    pub fn want_drawn(&self, src: &str) {
        let Some(proxy) = self.proxy.lock().unwrap().clone() else { return };
        self.want(&self.dir.clone(), [src], proxy);
    }

    /// Queues the remote sources not cached or asked for yet.
    pub fn want<'a>(&self, dir: &Path, sources: impl IntoIterator<Item = &'a str>, proxy: Option<String>) {
        *self.proxy.lock().unwrap() = Some(proxy.clone());
        let mut asked = self.asked.lock().unwrap();
        for src in sources {
            if !remote(src) || asked.contains(src) {
                continue;
            }
            if cache_path(dir, src).exists() {
                asked.insert(src.to_string());
                continue;
            }
            if self.tx.try_send((src.to_string(), proxy.clone())).is_ok() {
                asked.insert(src.to_string());
            }
        }
    }
}

/// The window side: GroupIcons.present / resolve take the source and the
/// download revision, so a binding redraws when an icon lands. Decoded
/// images stay cached; a miss is retried on the next revision.
static SHARED_FOR_WINDOW: std::sync::OnceLock<Arc<Fetcher>> = std::sync::OnceLock::new();

/// Lets the window's misses download (the app, not the previews).
pub fn arm_window(fetcher: Arc<Fetcher>) {
    let _ = SHARED_FOR_WINDOW.set(fetcher);
}

pub fn install(window: &crate::AppWindow, dir: PathBuf) {
    use slint::ComponentHandle;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    type Cache = Rc<RefCell<(i32, HashMap<String, Option<slint::Image>>)>>;
    let cache: Cache = Rc::new(RefCell::new((0, HashMap::new())));
    let load = move |cache: &Cache, src: &str, revision: i32| -> Option<slint::Image> {
        let mut cache = cache.borrow_mut();
        if cache.0 != revision {
            cache.0 = revision;
            cache.1.retain(|_, image| image.is_some());
        }
        if let Some(found) = cache.1.get(src) {
            return found.clone();
        }
        let image = bytes(&dir, src).and_then(|data| decode(src, data)).and_then(|decoded| match decoded {
            Decoded::Svg(data) => slint::Image::load_from_svg_data(&data).ok(),
            Decoded::Rgba { width, height, pixels } => Some(slint::Image::from_rgba8(
                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels, width, height),
            )),
        });
        if image.is_none() && remote(src) {
            if let Some(fetcher) = SHARED_FOR_WINDOW.get() {
                fetcher.want_drawn(src);
            }
        }
        if cache.1.len() > 256 {
            cache.1.clear();
        }
        cache.1.insert(src.to_string(), image.clone());
        image
    };
    let load = Rc::new(load);
    let global = window.global::<crate::GroupIcons>();
    let (c, l) = (cache.clone(), load.clone());
    global.on_present(move |src, revision| l(&c, &src, revision).is_some());
    global.on_resolve(move |src, revision| load(&cache, &src, revision).unwrap_or_default());
}

/// Standard base64 with or without padding, also the URL-safe alphabet.
mod base64_lite {
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len() * 3 / 4);
        let mut buffer = 0u32;
        let mut bits = 0;
        for c in text.bytes() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                b'=' => break,
                b'\r' | b'\n' | b' ' => continue,
                _ => return None,
            };
            buffer = (buffer << 6) | u32::from(v);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buffer >> bits) as u8);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_follow_upstream() {
        assert!(is_svg("https://a.example/x/icon.SVG?v=1"));
        assert!(is_svg("data:image/svg+xml;base64,PHN2Zz4="));
        assert!(!is_svg("data:image/png;base64,AAAA"));
        assert_eq!(inline("data:image/svg+xml;base64,PHN2Zz4=").unwrap(), b"<svg>");
        assert!(inline("https://a.example/a.png").is_none());
        assert!(remote("https://a.example/a.png"));
        assert!(!remote("file:///c:/a.png"));
        assert!(!remote("data:image/png;base64,AAAA"));
        let dir = Path::new("x");
        assert_eq!(cache_path(dir, "a"), cache_path(dir, "a"));
        assert_ne!(cache_path(dir, "a"), cache_path(dir, "b"));
    }

    #[test]
    fn rasters_shrink_to_the_decode_extent_and_svg_passes_through() {
        let big = image::RgbaImage::from_pixel(400, 200, image::Rgba([1, 2, 3, 255]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(big).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        match decode("https://a.example/a.png", png).unwrap() {
            Decoded::Rgba { width, height, pixels } => {
                assert_eq!((width, height), (192, 96));
                assert_eq!(pixels.len(), 192 * 96 * 4);
            }
            Decoded::Svg(_) => panic!("raster"),
        }
        assert!(matches!(decode("https://a.example/a", b"<?xml?><svg/>".to_vec()), Some(Decoded::Svg(_))));
        assert!(decode("https://a.example/a.png", b"nope".to_vec()).is_none());
    }

    /// A site's favicon.ico: the largest picture it holds.
    #[test]
    fn an_ico_file_draws_its_largest_picture() {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        let frames: Vec<_> = [16u32, 48]
            .into_iter()
            .map(|side| {
                let pixels = [1u8, 2, 3, 255].repeat((side * side) as usize);
                IcoFrame::as_png(&pixels, side, side, image::ExtendedColorType::Rgba8).unwrap()
            })
            .collect();
        let mut ico = Vec::new();
        IcoEncoder::new(&mut ico).encode_images(&frames).unwrap();
        for source in ["https://a.example/favicon.ico", "https://a.example/icon"] {
            match decode(source, ico.clone()).unwrap() {
                Decoded::Rgba { width, height, pixels } => {
                    assert_eq!((width, height), (48, 48));
                    assert_eq!(pixels[..4], [1, 2, 3, 255]);
                }
                Decoded::Svg(_) => panic!("raster"),
            }
        }
        // The app's own icon holds bitmap pictures as well.
        assert!(matches!(decode("https://a.example/a.ico", include_bytes!("../ui/icons/app_icon.ico").to_vec()), Some(Decoded::Rgba { .. })));
    }

    #[test]
    fn downloads_land_in_the_cache_once() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicU64::new(0));
        let served = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut head = [0u8; 2048];
                let _ = std::io::Read::read(&mut stream, &mut head);
                served.fetch_add(1, Ordering::Relaxed);
                let body = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
        });
        let dir = std::env::temp_dir().join(format!("flclash-rs-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let fetcher = Fetcher::new(dir.clone());
        let src = format!("http://127.0.0.1:{port}/g.svg");
        fetcher.want(&dir, [src.as_str()], None);
        fetcher.want(&dir, [src.as_str()], None);
        let start = std::time::Instant::now();
        while fetcher.revision.load(Ordering::Relaxed) == 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "download did not land");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bytes(&dir, &src).unwrap().starts_with(b"<svg"));
        assert_eq!(hits.load(Ordering::Relaxed), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
