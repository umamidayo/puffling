//! Icons: built-in Lucide icons (`builtin:<name>`) and the user's own (`custom:<file>`).
use iced::widget::{image, svg};
use iced::{Color, Element};
use std::path::Path;
use std::str::FromStr;

/// Largest file accepted as an icon.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const SIZE: u32 = 64;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("Icons can be PNG, JPG, ICO or SVG, not {0}")]
    UnsupportedType(String),
    #[error("That file is {mb:.1} MB; icons can be up to 2 MB")]
    TooLarge { mb: f32 },
    #[error("Couldn't read that file as an image: {0}")]
    Unreadable(String),
    #[error("Couldn't save the icon: {0}")]
    Io(String),
}

/// Built-in icon names for a search; the first `limit` icons when the query is empty.
pub fn search(query: &str, limit: usize) -> Vec<&'static str> {
    if query.trim().is_empty() {
        return typed_lucide::Icon::ALL.iter().take(limit).map(|i| i.name()).collect();
    }
    let mut hits: Vec<_> = typed_lucide::search(query.trim()).collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.relevance));
    hits.into_iter().take(limit).map(|h| h.icon.name()).collect()
}

/// Copy a picture into `<data>/icons/` under a new id: rasters become 64 px square PNGs, SVGs are kept.
/// Nothing is written unless the whole import succeeds.
pub fn import(src: &Path, data_dir: &Path) -> Result<String, ImportError> {
    let ext = src.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !["png", "jpg", "jpeg", "ico", "svg"].contains(&ext.as_str()) {
        return Err(ImportError::UnsupportedType(if ext.is_empty() { "a file without a type".into() } else { format!(".{ext}") }));
    }
    let len = std::fs::metadata(src).map_err(|e| ImportError::Io(e.to_string()))?.len();
    if len > MAX_BYTES {
        return Err(ImportError::TooLarge { mb: len as f32 / (1024.0 * 1024.0) });
    }
    let bytes = std::fs::read(src).map_err(|e| ImportError::Io(e.to_string()))?;
    let (out, out_ext) = if ext == "svg" {
        let text = std::str::from_utf8(&bytes).map_err(|_| ImportError::Unreadable("not a text SVG".into()))?;
        if !text.contains("<svg") {
            return Err(ImportError::Unreadable("no <svg> element".into()));
        }
        (bytes, "svg")
    } else {
        // Decoded by content, not by name: a renamed .exe fails here.
        let img = ::image::load_from_memory(&bytes).map_err(|e| ImportError::Unreadable(e.to_string()))?;
        let side = img.width().min(img.height());
        let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
        let icon = square.resize_exact(SIZE, SIZE, ::image::imageops::FilterType::Lanczos3);
        let mut png = std::io::Cursor::new(Vec::new());
        icon.write_to(&mut png, ::image::ImageFormat::Png).map_err(|e| ImportError::Io(e.to_string()))?;
        (png.into_inner(), "png")
    };
    let file = format!("{}.{out_ext}", kanban_core::ids::new_id());
    kanban_core::storage::atomic_write(&data_dir.join("icons").join(&file), &out).map_err(|e| ImportError::Io(e.to_string()))?;
    Ok(format!("custom:{file}"))
}

/// The file name of a `custom:` ref, if it is a plain name inside `icons/`.
fn custom_file(icon_ref: &str) -> Option<&str> {
    icon_ref.strip_prefix("custom:").filter(|f| !f.is_empty() && !f.contains(['/', '\\', ':']) && !f.starts_with('.'))
}

/// The user's icons, newest first.
pub fn list_custom(data_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(data_dir.join("icons")) else { return Vec::new() };
    let mut files: Vec<(std::time::SystemTime, String)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            (name.ends_with(".png") || name.ends_with(".svg")).then_some(())?;
            Some((e.metadata().and_then(|m| m.modified()).ok()?, format!("custom:{name}")))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    files.into_iter().map(|f| f.1).collect()
}

/// Move one of the user's icons to the Recycle Bin.
pub fn delete_custom(data_dir: &Path, icon_ref: &str) -> std::io::Result<()> {
    let file = custom_file(icon_ref).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a custom icon"))?;
    trash::delete(data_dir.join("icons").join(file)).map_err(std::io::Error::other)
}

#[derive(Clone)]
pub enum IconHandle {
    Svg(svg::Handle),
    Image(image::Handle),
}

pub fn handle(icon_ref: &str, data_dir: &Path) -> Option<IconHandle> {
    if let Some(name) = icon_ref.strip_prefix("builtin:") {
        let icon = typed_lucide::Icon::from_str(name).ok()?;
        return Some(IconHandle::Svg(svg::Handle::from_memory(icon.svg().into_bytes())));
    }
    let file = custom_file(icon_ref)?;
    let path = data_dir.join("icons").join(file);
    if !path.is_file() {
        return None;
    }
    Some(if file.ends_with(".svg") { IconHandle::Svg(svg::Handle::from_path(path)) } else { IconHandle::Image(image::Handle::from_path(path)) })
}

/// An icon at `size` px. Built-in and SVG icons are tinted with `color`; pictures keep their colors.
pub fn view<'a, M: 'a>(icon_ref: Option<&str>, data_dir: &Path, size: f32, color: Color) -> Option<Element<'a, M>> {
    Some(match handle(icon_ref?, data_dir)? {
        IconHandle::Svg(h) => svg(h).width(size).height(size).style(move |_, _| svg::Style { color: Some(color) }).into(),
        IconHandle::Image(h) => image(h).width(size).height(size).into(),
    })
}

/// A built-in icon used by the app's own chrome.
pub fn ui<'a, M: 'a>(name: &str, size: f32, color: Color) -> Element<'a, M> {
    view(Some(&format!("builtin:{name}")), Path::new(""), size, color).unwrap_or_else(|| iced::widget::Space::new().width(size).height(size).into())
}

/// A built-in icon's handle, for controls that draw it themselves.
pub fn builtin(name: &str) -> Option<IconHandle> {
    handle(&format!("builtin:{name}"), Path::new(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(dir: &Path) -> usize {
        std::fs::read_dir(dir.join("icons")).map(|r| r.count()).unwrap_or(0)
    }

    fn is_safe_ref(r: &str, ext: &str) -> bool {
        let id = r.strip_prefix("custom:").and_then(|f| f.strip_suffix(&format!(".{ext}")));
        id.is_some_and(|id| id.len() == 10 && id.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase()))
    }

    #[test]
    fn search_finds_bug() {
        assert!(search("bug", 20).contains(&"bug"));
        assert_eq!(search("", 5).len(), 5);
        assert!(search("zzzzqqqq", 10).is_empty());
    }

    #[test]
    fn import_png_is_64px() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("wide.PNG");
        ::image::RgbaImage::from_pixel(300, 120, ::image::Rgba([200, 30, 30, 255])).save_with_format(&src, ::image::ImageFormat::Png).unwrap();
        let r = import(&src, d.path()).unwrap();
        assert!(is_safe_ref(&r, "png"), "{r}");
        let out = ::image::open(d.path().join("icons").join(r.strip_prefix("custom:").unwrap())).unwrap();
        assert_eq!((out.width(), out.height()), (64, 64));
        assert!(handle(&r, d.path()).is_some());
    }

    #[test]
    fn import_svg_is_copied() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("i.svg");
        std::fs::write(&src, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/></svg>"#).unwrap();
        let r = import(&src, d.path()).unwrap();
        assert!(is_safe_ref(&r, "svg"), "{r}");
    }

    #[test]
    fn rejects_oversize() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("big.png");
        std::fs::write(&src, vec![0u8; 3 * 1024 * 1024]).unwrap();
        assert!(matches!(import(&src, d.path()), Err(ImportError::TooLarge { .. })));
        assert_eq!(files(d.path()), 0);
    }

    #[test]
    fn rejects_undecodable() {
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("fake.png");
        std::fs::write(&fake, b"MZ\x90\x00 this is really an exe").unwrap();
        assert!(matches!(import(&fake, d.path()), Err(ImportError::Unreadable(_))));
        let svg = d.path().join("x.svg");
        std::fs::write(&svg, b"hello").unwrap();
        assert!(matches!(import(&svg, d.path()), Err(ImportError::Unreadable(_))));
        assert_eq!(files(d.path()), 0);
    }

    #[test]
    fn rejects_unsupported_extension() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.gif");
        std::fs::write(&src, b"GIF89a").unwrap();
        assert!(matches!(import(&src, d.path()), Err(ImportError::UnsupportedType(_))));
        assert!(matches!(import(&d.path().join("noext"), d.path()), Err(ImportError::UnsupportedType(_))));
    }

    #[test]
    fn import_names_are_unique_and_safe() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("my icon ü.png");
        ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([1, 2, 3, 255])).save_with_format(&src, ::image::ImageFormat::Png).unwrap();
        let (a, b) = (import(&src, d.path()).unwrap(), import(&src, d.path()).unwrap());
        assert_ne!(a, b);
        assert!(is_safe_ref(&a, "png") && is_safe_ref(&b, "png"));
    }

    #[test]
    fn delete_custom_removes_file_and_list() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.png");
        ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([1, 2, 3, 255])).save_with_format(&src, ::image::ImageFormat::Png).unwrap();
        let r = import(&src, d.path()).unwrap();
        assert_eq!(list_custom(d.path()), std::slice::from_ref(&r));
        delete_custom(d.path(), &r).unwrap();
        assert!(list_custom(d.path()).is_empty());
        assert!(handle(&r, d.path()).is_none());
        assert!(delete_custom(d.path(), "custom:../boards.json").is_err());
    }

    #[test]
    fn builtin_handles_resolve() {
        let d = tempfile::tempdir().unwrap();
        assert!(handle("builtin:bug", d.path()).is_some());
        assert!(handle("builtin:activity", d.path()).is_some()); // the Activity button
        assert!(handle("builtin:not-an-icon", d.path()).is_none());
        assert!(handle("nonsense", d.path()).is_none());
    }
}
