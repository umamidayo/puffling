//! Pictures, video and audio for pages: adding files, reading them, and opening them in Windows.
//! Everything here may take a while; run it off the UI thread.
use iced::widget::image::Handle;
use image::codecs::bmp::BmpDecoder;
use image::{DynamicImage, ImageDecoder, ImageReader};
use kanban_core::markdown::{MediaKind, media_kind};
use kanban_core::model::is_web;
use kanban_core::ops::docs::sanitize_title;
use kanban_core::ops::files::create_free;
use rodio::{Decoder, Source};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Largest file that can be added to a page.
pub const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// Pictures are kept in memory at most this large: twice the page width, and not endlessly tall.
const MAX_PIXELS: (u32, u32) = (2000, 4096);

#[derive(Debug, Clone)]
pub enum Loaded {
    Picture(Handle),
    /// How long an audio file is, when it says.
    Clip(Option<Duration>),
    /// The first picture of a video, and how long it is.
    Film(Handle, Option<Duration>),
    Broken(String),
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn picture(path: &Path) -> Result<DynamicImage, String> {
    let mut d = ImageReader::open(path).map_err(say)?.with_guessed_format().map_err(say)?.into_decoder().map_err(say)?;
    let turn = d.orientation().map_err(say)?;
    let mut img = DynamicImage::from_decoder(d).map_err(say)?;
    img.apply_orientation(turn);
    Ok(img)
}

pub fn decoder(path: &Path) -> Result<Decoder<BufReader<File>>, String> {
    Decoder::try_from(File::open(path).map_err(say)?).map_err(say)
}

/// Checks `src` and copies it into `dir`; returns its new name.
pub fn import(src: &Path, dir: &Path) -> Result<String, String> {
    let name = src.file_name().unwrap_or_default().to_string_lossy();
    let len = std::fs::metadata(src).map_err(|e| format!("Couldn't read “{name}”: {e}"))?.len();
    if len > MAX_BYTES {
        return Err(format!("That file is {} MB; files can be up to 200 MB", len.div_ceil(1024 * 1024)));
    }
    let bad = |e| format!("Couldn't read “{name}”: {e}");
    match media_kind(&name) {
        Some(MediaKind::Image) => drop(picture(src).map_err(bad)?),
        Some(MediaKind::Audio) => drop(decoder(src).map_err(bad)?),
        // It may be a kind that only another player can show.
        Some(MediaKind::Video) => {}
        None => return Err(format!("“{name}” isn't a picture, video or audio file")),
    }
    save(dir, &name, |mut to| std::io::copy(&mut File::open(src)?, &mut to).map(drop))
}

/// A new file in `dir`, or nothing at all when writing it fails.
fn save(dir: &Path, name: &str, write: impl FnOnce(&File) -> std::io::Result<()>) -> Result<String, String> {
    let failed = |e| format!("Couldn't save “{name}”: {e}");
    let (name, to) = create_free(dir, name).map_err(failed)?;
    let done = write(&to);
    drop(to);
    if let Err(e) = done {
        let _ = std::fs::remove_file(dir.join(&name));
        return Err(failed(e));
    }
    Ok(name)
}

/// The clipboard's picture, saved as `Pasted image yyyymmddhhmmss.png`.
pub fn import_clipboard(dir: &Path) -> Result<String, String> {
    let dib: Vec<u8> = clipboard_win::get_clipboard(clipboard_win::formats::RawData(DIB)).map_err(|e| format!("Couldn't read the clipboard: {e}"))?;
    save_dib(&dib, dir, jiff::ZonedDateTime::now().datetime())
}

/// A clipboard bitmap is a BMP without its file header.
fn save_dib(dib: &[u8], dir: &Path, now: jiff::civil::DateTime) -> Result<String, String> {
    let img = BmpDecoder::new_without_file_header(Cursor::new(dib)).and_then(DynamicImage::from_decoder).map_err(|e| format!("Couldn't read the copied picture: {e}"))?;
    save(dir, &format!("Pasted image {}.png", now.strftime("%Y%m%d%H%M%S")), |to| {
        img.write_to(&mut std::io::BufWriter::new(to), image::ImageFormat::Png).map_err(std::io::Error::other)
    })
}

fn load_picture(path: &Path) -> Result<Loaded, String> {
    let mut img = picture(path)?;
    if img.width() > MAX_PIXELS.0 || img.height() > MAX_PIXELS.1 {
        img = img.thumbnail(MAX_PIXELS.0, MAX_PIXELS.1);
    }
    Ok(Loaded::Picture(Handle::from_rgba(img.width(), img.height(), img.into_rgba8().into_raw())))
}

/// Reads a picture, a video's first one, or an audio file's length.
pub fn load(path: &Path) -> Loaded {
    match media_kind(&path.to_string_lossy()) {
        Some(MediaKind::Audio) => decoder(path).map(|d| Loaded::Clip(d.total_duration())),
        Some(MediaKind::Video) => crate::app::docs::video::poster(path).map(|(h, t)| Loaded::Film(h, t)),
        _ => load_picture(path),
    }
    .unwrap_or_else(Loaded::Broken)
}

/// How many bars a sound's shape has.
pub const BARS: usize = 72;

/// What a sound looks like: how loud each part of it is (0 to 1), and how long it really is.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub bars: Vec<f32>,
    pub length: Duration,
}

/// Plays the whole file through in silence to see its shape.
pub fn shape(path: &Path) -> Result<Shape, String> {
    let clip = decoder(path)?;
    let per_second = f64::from(clip.sample_rate().get()) * f64::from(clip.channels().get());
    // The length isn't known yet, so parts are joined two by two whenever there get to be too many.
    let (mut parts, mut each) = (Vec::new(), 256usize);
    let (mut sum, mut n, mut all) = (0.0f32, 0usize, 0u64);
    for s in clip {
        sum += s.abs();
        n += 1;
        all += 1;
        if n == each {
            parts.push(sum / n as f32);
            (sum, n) = (0.0, 0);
            if parts.len() == 8192 {
                parts = parts.chunks(2).map(|p| (p[0] + p[1]) / 2.0).collect();
                each *= 2;
            }
        }
    }
    if n > 0 {
        parts.push(sum / n as f32);
    }
    if parts.is_empty() {
        return Err("it's empty".into());
    }
    let at = |i: usize| i * parts.len() / BARS;
    let mut bars: Vec<f32> = (0..BARS).map(|i| &parts[at(i)..at(i + 1).max(at(i) + 1)]).map(|p| p.iter().sum::<f32>() / p.len() as f32).collect();
    let top = bars.iter().copied().fold(0.0, f32::max);
    for b in &mut bars {
        *b = if top > 0.0 { 0.12 + 0.88 * *b / top } else { 0.12 };
    }
    Ok(Shape { bars, length: Duration::from_secs_f64(all as f64 / per_second) })
}

/// A YouTube thumbnail, fetched on first use. This and `fetch_picture` are all the app gets from the network.
/// `path` is `<folder>/<video id>.jpg`.
pub fn thumbnail(path: &Path) -> Loaded {
    if !path.is_file()
        && let Err(e) = fetch_thumbnail(path)
    {
        return Loaded::Broken(e);
    }
    load_picture(path).unwrap_or_else(Loaded::Broken)
}

fn fetch_thumbnail(path: &Path) -> Result<(), String> {
    let id = path.file_stem().unwrap_or_default().to_string_lossy();
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(""))).map_err(say)?;
    let tmp = path.with_extension("jpg.tmp");
    let url = format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg");
    let got = curl(&url, "=https", &tmp, 10, 2_000_000).and_then(|()| picture(&tmp)).and_then(|_| std::fs::rename(&tmp, path).map_err(say));
    if got.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    got
}

/// Fetches `url` with the curl of Windows, only over `protocols` and no further than `seconds` and `bytes`.
pub fn curl(url: &str, protocols: &str, to: &Path, seconds: u32, bytes: u64) -> Result<(), String> {
    let curl = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\curl.exe");
    let mut cmd = std::process::Command::new(curl);
    cmd.args(["--silent", "--fail", "--location", "--globoff", "--proto", protocols, "--proto-redir", protocols, "--max-time", &seconds.to_string(), "--max-filesize", &bytes.to_string(), "-o"])
        .arg(to)
        .arg("--")
        .arg(url);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    match cmd.status().map_err(say)?.code() {
        Some(0) => Ok(()),
        Some(6 | 7) => Err("the website can't be reached".into()),
        Some(22) => Err("the website doesn't give it out".into()),
        Some(28) => Err("it took too long".into()),
        Some(63) => Err("it's too large".into()),
        _ => Err("it couldn't be fetched".into()),
    }
}

/// The last part of an address's path.
fn file_of(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.split_once("://").and_then(|(_, p)| p.rsplit_once('/')).map_or("", |(_, f)| f)
}

/// Whether an address plainly names a picture, by its file name or something like `?format=png`.
pub fn picture_address(url: &str) -> bool {
    let is = |s: &str| media_kind(&format!("x.{}", s.rsplit('.').next().unwrap_or(s))) == Some(MediaKind::Image);
    let query = url.split('#').next().and_then(|u| u.split_once('?')).map_or("", |(_, q)| q);
    let file = file_of(url);
    is_web(url) && (file.contains('.') && is(file) || query.split('&').filter_map(|p| p.split_once('=')).any(|(_, v)| is(v)))
}

/// The file name for a picture from `url`: the address's own, with the ending the picture really has.
fn picture_name(url: &str, ending: &str) -> String {
    let file = file_of(url);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s).replace("%20", " ");
    // Signs that can't be in the `![[name]]` of a page go too.
    let stem: String = stem.chars().filter(|c| c.is_alphanumeric() || " -_().".contains(*c)).take(60).collect();
    let stem = stem.trim_matches([' ', '.']);
    sanitize_title(&format!("{}.{ending}", if stem.is_empty() { "Picture" } else { stem }))
}

/// Fetches the picture at `url` into `dir`; returns its new name.
pub fn fetch_picture(url: &str, dir: &Path) -> Result<String, String> {
    let tmp = std::env::temp_dir().join(format!("puffling-{}.tmp", kanban_core::ids::new_id()));
    let kind = |p: &Path| ImageReader::open(p).and_then(|r| r.with_guessed_format()).ok().and_then(|r| r.format());
    let got = curl(url, "=http,https", &tmp, 30, 25_000_000).and_then(|()| {
        let ending = kind(&tmp).and_then(|f| f.extensions_str().first().copied()).filter(|e| media_kind(&format!("x.{e}")) == Some(MediaKind::Image));
        let ending = ending.ok_or("there's no picture there")?;
        picture(&tmp)?;
        save(dir, &picture_name(url, ending), |mut to| std::io::copy(&mut File::open(&tmp)?, &mut to).map(drop))
    });
    let _ = std::fs::remove_file(&tmp);
    got.map_err(|e| format!("Couldn't show that address as a picture: {e}"))
}

/// Opens a file or link in its default program.
pub fn open(target: &OsStr) -> Result<(), String> {
    // A test must never open anything on the computer it runs on.
    if cfg!(test) {
        return Ok(());
    }
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide: Vec<u16> = target.encode_wide().chain([0]).collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    // SAFETY: both strings end in a zero and outlive the call; the other pointers may be null.
    let code = unsafe { ShellExecuteW(0, verb.as_ptr(), wide.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    if code > 32 { Ok(()) } else { Err(format!("Windows couldn't open “{}”", target.to_string_lossy())) }
}

const TEXT: u32 = 13;
const DIB: u32 = 8;
const FILES: u32 = 15;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paste {
    Picture,
    Files,
}

/// What Ctrl+V adds besides text. Text wins: Excel and Word copy a picture of it as well.
pub fn paste_kind(text: bool, picture: bool, files: bool) -> Option<Paste> {
    match (text, files, picture) {
        (true, ..) => None,
        (_, true, _) => Some(Paste::Files),
        (_, _, true) => Some(Paste::Picture),
        _ => None,
    }
}

/// `paste_kind` for what's on the clipboard now.
pub fn clipboard_kind() -> Option<Paste> {
    let has = clipboard_win::is_format_avail;
    paste_kind(has(TEXT), has(DIB), has(FILES))
}

pub fn clipboard_files() -> Vec<PathBuf> {
    clipboard_win::get_clipboard(clipboard_win::formats::FileList).unwrap_or_default()
}

/// Silence: 8 kHz, mono, 16 bit.
#[cfg(test)]
pub(crate) fn wav(seconds: u32) -> Vec<u8> {
    let data = seconds * 16000;
    let mut v = b"RIFF".to_vec();
    v.extend((36 + data).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend([1, 0, 1, 0]);
    v.extend(8000u32.to_le_bytes());
    v.extend(16000u32.to_le_bytes());
    v.extend([2, 0, 16, 0]);
    v.extend(b"data");
    v.extend(data.to_le_bytes());
    v.resize(44 + data as usize, 0);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_shows_its_shape_and_length() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.wav");
        // Silent first, loud after that.
        let mut bytes = wav(2);
        for (i, b) in bytes[44 + 16000..].chunks_mut(2).enumerate() {
            b.copy_from_slice(&(if i % 2 == 0 { 12000i16 } else { -12000 }).to_le_bytes());
        }
        std::fs::write(&p, bytes).unwrap();
        let s = shape(&p).unwrap();
        assert_eq!((s.bars.len(), s.length), (BARS, Duration::from_secs(2)));
        assert!(s.bars[..30].iter().all(|b| *b == 0.12) && s.bars[42..].iter().all(|b| *b > 0.99), "{:?}", s.bars);
        std::fs::write(&p, wav(0)).unwrap();
        assert!(shape(&p).is_err());
        std::fs::write(&p, b"nope").unwrap();
        assert!(shape(&p).is_err());
    }

    fn size(l: Loaded) -> Option<(u32, u32)> {
        match l {
            Loaded::Picture(Handle::Rgba { width, height, .. }) => Some((width, height)),
            _ => None,
        }
    }

    fn files(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |d| d.count())
    }

    #[test]
    fn imports_are_copied_under_free_names() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("attachments");
        let (pic, clip) = (d.path().join("pic.png"), d.path().join("clip.wav"));
        DynamicImage::new_rgb8(3, 2).save(&pic).unwrap();
        std::fs::write(&clip, wav(1)).unwrap();
        assert_eq!(import(&pic, &dir).unwrap(), "pic.png");
        assert_eq!(import(&pic, &dir).unwrap(), "pic (2).png");
        assert_eq!(import(&clip, &dir).unwrap(), "clip.wav");
        assert_eq!(std::fs::read(dir.join("pic (2).png")).unwrap(), std::fs::read(&pic).unwrap());
        assert!(clip.is_file());
    }

    #[test]
    fn bad_files_are_refused_and_leave_nothing() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("attachments");
        for (name, bytes) in [("a.png", "not a picture"), ("b.mp3", "not a song"), ("c.png", ""), ("d.txt", "hi")] {
            std::fs::write(d.path().join(name), bytes).unwrap();
            assert!(import(&d.path().join(name), &dir).is_err(), "{name}");
        }
        assert!(import(&d.path().join("gone.mp4"), &dir).is_err());
        assert_eq!(files(&dir), 0);
    }

    #[test]
    fn too_large_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let big = d.path().join("big.mp4");
        File::create(&big).unwrap().set_len(201 * 1024 * 1024).unwrap();
        assert_eq!(import(&big, &d.path().join("a")).unwrap_err(), "That file is 201 MB; files can be up to 200 MB");
    }

    #[test]
    fn pictures_load_scaled_and_turned() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        DynamicImage::new_rgb8(3, 2).save(&p).unwrap();
        assert_eq!(size(load(&p)), Some((3, 2)));
        DynamicImage::new_rgb8(4000, 10).save(&p).unwrap();
        assert_eq!(size(load(&p)).unwrap().0, 2000);
        // A phone photo: the pixels lie on their side and an EXIF tag says so.
        let mut jpg = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(30, 20).write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
        let mut bytes = jpg.into_inner();
        let mut exif = vec![0xFF, 0xE1, 0, 34];
        exif.extend(b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
        bytes.splice(2..2, exif);
        let p = d.path().join("b.jpg");
        std::fs::write(&p, bytes).unwrap();
        assert_eq!(size(load(&p)), Some((20, 30)));
    }

    #[test]
    fn clips_load_with_their_length() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.wav");
        std::fs::write(&p, wav(2)).unwrap();
        assert!(matches!(load(&p), Loaded::Clip(Some(t)) if t == Duration::from_secs(2)));
        let p = d.path().join("a.mp3");
        assert!(matches!(load(&p), Loaded::Broken(_)));
        std::fs::write(&p, "no").unwrap();
        assert!(matches!(load(&p), Loaded::Broken(_)));
    }

    #[test]
    fn clipboard_picture_becomes_a_png() {
        let d = tempfile::tempdir().unwrap();
        let mut dib = Vec::new();
        for n in [40u32, 2, 1, 1 | 32 << 16, 3, 0, 0, 0, 0, 0, 0xff0000, 0xff00, 0xff] {
            dib.extend(n.to_le_bytes());
        }
        dib.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        let now = jiff::civil::date(2026, 12, 12).at(20, 15, 1, 0);
        assert_eq!(save_dib(&dib, d.path(), now).unwrap(), "Pasted image 20261212201501.png");
        let img = picture(&d.path().join("Pasted image 20261212201501.png")).unwrap().to_rgb8();
        assert_eq!(img.into_raw(), [3, 2, 1, 6, 5, 4]);
        assert!(save_dib(b"junk", d.path(), now).is_err());
        assert_eq!(files(d.path()), 1);
    }

    #[test]
    fn text_wins_over_a_picture() {
        assert_eq!(paste_kind(true, true, false), None);
        assert_eq!(paste_kind(false, true, false), Some(Paste::Picture));
        assert_eq!(paste_kind(false, false, true), Some(Paste::Files));
        assert_eq!(paste_kind(false, true, true), Some(Paste::Files));
        assert_eq!(paste_kind(false, false, false), None);
    }

    #[test]
    fn addresses_that_plainly_name_a_picture() {
        for good in ["https://a.b/c/photo.JPG", "http://a.b/x.png?w=200#top", "https://a.b/i?id=3&format=webp", "https://a.b/?u=/y/z.jpeg"] {
            assert!(picture_address(good), "{good}");
        }
        for bad in ["https://photo.png", "https://a.b/login?token=abc", "https://a.b/page.html", "file:///c:/x.png", "https://a.b/jpg", "x.png", "https://a.b/v.mp4"] {
            assert!(!picture_address(bad), "{bad}");
        }
        assert_eq!(picture_name("https://a.b/my%20cat[1].jpeg?x=/y.gif", "png"), "my cat1.png");
        assert_eq!(picture_name("https://a.b/", "png"), "Picture.png");
        assert_eq!(picture_name("https://a.b/con.jpg", "jpg"), "con_.jpg");
    }

    /// A page on this computer stands in for the website.
    #[test]
    fn pictures_are_fetched_from_an_address() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(3, 2).write_to(&mut png, image::ImageFormat::Png).unwrap();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let mut asked = [0; 1024];
                let n = s.read(&mut asked).unwrap_or(0);
                let (state, body): (&str, &[u8]) = match asked[..n].split(|b| *b == b' ').nth(1) {
                    Some(b"/cat.jpg") => ("200 OK", png.get_ref()),
                    Some(b"/page.png") => ("200 OK", b"<html>"),
                    _ => ("404 Not Found", b""),
                };
                let _ = s.write_all(format!("HTTP/1.1 {state}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = s.write_all(body);
            }
        });
        let d = tempfile::tempdir().unwrap();
        assert_eq!(fetch_picture(&format!("{at}/cat.jpg"), d.path()).unwrap(), "cat.png", "named after what it is");
        assert_eq!(size(load(&d.path().join("cat.png"))), Some((3, 2)));
        assert!(fetch_picture(&format!("{at}/page.png"), d.path()).unwrap_err().ends_with("there's no picture there"));
        assert!(fetch_picture(&format!("{at}/gone.png"), d.path()).unwrap_err().ends_with("doesn't give it out"));
        assert_eq!(files(d.path()), 1);
    }

    #[test]
    fn cached_thumbnail_needs_no_network() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("aqz-KE-bpKQ.jpg");
        DynamicImage::new_rgb8(32, 18).save(&p).unwrap();
        assert_eq!(size(thumbnail(&p)), Some((32, 18)));
    }
}
