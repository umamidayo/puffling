//! Icons: built-in Lucide icons (`builtin:<name>`) and the user's own (`custom:<file>`).
use iced::widget::{image, svg};
use iced::{Color, Element};
use std::path::Path;
use std::str::FromStr;

pub enum IconHandle {
    Svg(svg::Handle),
    Image(image::Handle),
}

pub fn handle(icon_ref: &str, data_dir: &Path) -> Option<IconHandle> {
    if let Some(name) = icon_ref.strip_prefix("builtin:") {
        let icon = typed_lucide::Icon::from_str(name).ok()?;
        return Some(IconHandle::Svg(svg::Handle::from_memory(icon.svg().into_bytes())));
    }
    let file = icon_ref.strip_prefix("custom:")?;
    if file.contains(['/', '\\']) || file.starts_with('.') {
        return None;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_handles_resolve() {
        let d = tempfile::tempdir().unwrap();
        assert!(handle("builtin:bug", d.path()).is_some());
        assert!(handle("builtin:not-an-icon", d.path()).is_none());
        assert!(handle("nonsense", d.path()).is_none());
    }
}
