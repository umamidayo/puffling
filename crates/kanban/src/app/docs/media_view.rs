//! How pictures, videos, audio and YouTube links look in a page.
use super::audio::clock;
use super::editor::{self, block_id, boxed};
use super::{Msg, msg, thumb_path};
use crate::app::{App, Message};
use crate::icons;
use crate::media::{BARS, Loaded};
use crate::theme::{self, SEMIBOLD, SOFT, tok, ts};
use crate::widgets::bars::{Bars, bars};
use crate::widgets::controls::{hint, round_in};
use crate::widgets::cut::cut;
use crate::widgets::live::{glyph, live};
use iced::widget::image::Handle;
use iced::widget::{Space, button, column, container, image, mouse_area, row, stack, text, text_input, tooltip::Position};
use iced::{Alignment, Element, Fill, Length, mouse};
use kanban_core::markdown::{Block, Kind, MediaKind, embed_file, media_kind, youtube_id};
use kanban_core::ops::files::files_dir;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn remove<'a>(i: usize) -> Element<'a, Message> {
    round_in("x", "Remove from page", SOFT, 24.0, Some(msg(Msg::Editor(editor::Msg::Remove(i)))))
}

fn muted<'a>(s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(s).size(ts(12.0)).color(tok().muted)
}

/// A one-line box: an icon, what it is, and ×.
fn strip<'a>(i: usize, icon: &str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let line = row![icons::ui(icon, 18.0, SOFT), container(body).width(Fill), remove(i)].spacing(10).align_y(Alignment::Center);
    container(line).padding([10, 12]).width(Fill).style(boxed).into()
}

/// A card that opens something outside the app, by its button or a click anywhere on it.
fn card<'a>(i: usize, art: Element<'a, Message>, title: &'a str, note: &'a str, open: Msg) -> Element<'a, Message> {
    let line = row![
        art,
        column![text(title).font(SEMIBOLD).size(ts(14.0)), muted(note)].spacing(3).width(Fill),
        button(text("Open").size(ts(12.0))).padding([4, 10]).style(theme::choice(tok().accent, true)).on_press(msg(open.clone())),
        remove(i),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let card = container(line).padding([10, 12]).width(Fill).style(boxed);
    mouse_area(card).on_press(msg(open)).interaction(mouse::Interaction::Pointer).into()
}

pub fn view<'a>(app: &'a App, i: usize, b: &'a Block) -> Element<'a, Message> {
    let Some(ctx) = &app.ctx else { return Space::new().into() };
    if b.kind == Kind::YouTube {
        let Some(id) = youtube_id(&b.text) else { return youtube_input(i, &b.text) };
        let art = match app.docs.media.get(&thumb_path(&ctx.docs_dir, id)) {
            Some(Some(Loaded::Picture(handle))) => image(handle.clone()).width(160).into(),
            _ => icons::ui("circle-play", 28.0, theme::resolve("red")),
        };
        return card(i, art, "YouTube", &b.text, Msg::OpenLink(b.text.clone()));
    }
    let Some(name) = embed_file(&b.text) else { return Space::new().into() };
    if !app.docs.has_file(name) {
        return strip(i, "file-x", muted(format!("“{name}” isn't in this board's files")));
    }
    let path = files_dir(&ctx.docs_dir).join(name);
    match app.docs.media.get(&path) {
        Some(Some(Loaded::Film(first, _))) => {
            let screen = container(screen(app, first, &path, false)).center_x(Fill).max_height(ts(540.0));
            container(column![screen, controls(app, name, path, Some(i))].spacing(8)).padding([12, 14]).width(Fill).style(boxed).into()
        }
        // Windows can't play it here, but another player may.
        Some(Some(Loaded::Broken(_))) if media_kind(name) == Some(MediaKind::Video) => card(i, icons::ui("film", 28.0, SOFT), name, "Opens in your video player", Msg::Outside(name.into())),
        Some(Some(Loaded::Picture(handle))) => column![
            mouse_area(image(handle.clone())).on_press(msg(Msg::OpenFile(name.into()))).interaction(mouse::Interaction::ZoomIn),
            row![muted(name), remove(i)].spacing(6).align_y(Alignment::Center),
        ]
        .spacing(2)
        .into(),
        Some(Some(Loaded::Clip(_))) => container(controls(app, name, path, Some(i))).padding([12, 14]).width(Fill).style(boxed).into(),
        Some(Some(Loaded::Broken(e))) => strip(i, "triangle-alert", muted(format!("Couldn't read “{name}”: {e}"))),
        _ => strip(i, "image", muted("Loading…")),
    }
}

/// Play or pause, round.
fn toggle<'a>(path: PathBuf, playing: bool, across: f32) -> Element<'a, Message> {
    let (d, g) = (ts(across), glyph(if playing { "pause" } else { "play" }));
    let b = live(Space::new().width(d).height(d), move |p, l| {
        // It gives a little when clicked.
        let give = l.click.map_or(0.0, |s| ((s / 0.17).min(1.0) * std::f32::consts::PI).sin() * 0.12);
        let at = p.bounds.center();
        p.circle(at, d * (1.0 + 0.06 * l.hover - give), tok().accent);
        p.icon(&g, at, d * 0.42, theme::on(tok().accent), 0.0);
    })
    .after_click(0.17, false)
    .on_press(msg(Msg::Play(path)));
    hint(b, if playing { "Pause" } else { "Play" }, Position::Bottom)
}

/// A video's picture of now, with a play button on it while it stands still.
fn screen<'a>(app: &'a App, first: &Handle, path: &Path, large: bool) -> Element<'a, Message> {
    let now = app.docs.video.as_ref().filter(|v| v.path == *path).map(|v| v.now());
    let playing = now.as_ref().is_some_and(|n| !n.paused);
    let fill = if large { Fill } else { Length::Shrink };
    let frame = image(now.and_then(|n| n.frame).unwrap_or_else(|| first.clone())).width(fill).height(fill);
    let start: Element<'_, Message> = if playing { Space::new().into() } else { container(toggle(path.into(), false, 64.0)).center(Fill).into() };
    mouse_area(stack![frame, start]).on_press(msg(Msg::Play(path.into()))).interaction(mouse::Interaction::Pointer).into()
}

/// The picture or video shown over the whole app, under the title bar.
pub fn large(app: &App) -> Option<Element<'_, Message>> {
    let name = app.large()?;
    let path = files_dir(&app.ctx.as_ref()?.docs_dir).join(name);
    let body: Element<'_, Message> = match app.docs.media.get(&path) {
        Some(Some(Loaded::Picture(h))) => image::viewer(h.clone()).width(Fill).height(Fill).content_fit(iced::ContentFit::ScaleDown).min_scale(1.0).into(),
        Some(Some(Loaded::Film(first, _))) => column![screen(app, first, &path, true), container(controls(app, name, path.clone(), None)).max_width(900)].spacing(12).align_x(Alignment::Center).into(),
        Some(Some(Loaded::Broken(e))) => container(muted(format!("Couldn't read “{name}”: {e}"))).center(Fill).into(),
        _ => container(muted("Loading…")).center(Fill).into(),
    };
    // Each starts out unzoomed.
    let key = {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        name.hash(&mut h);
        h.finish()
    };
    let body = iced::widget::keyed_column([(key, body)]).width(Fill).height(Fill);
    let many = app.large_set().len() > 1;
    let turn = |icon, word, on| many.then(|| round_in(icon, word, iced::Color::WHITE, 44.0, Some(msg(Msg::Turn(on)))));
    let top = row![
        container(text(name).font(SEMIBOLD).size(ts(14.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true),
        round_in("external-link", "Open in another app", iced::Color::WHITE, 34.0, Some(msg(Msg::Outside(name.into())))),
        round_in("x", "Close", iced::Color::WHITE, 34.0, Some(msg(Msg::CloseLarge))),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let middle = row![].push(turn("chevron-left", "Previous", false)).push(body).push(turn("chevron-right", "Next", true)).spacing(10).align_y(Alignment::Center);
    let all = container(column![top, middle.height(Fill)].spacing(10)).padding([12, 18]).width(Fill).height(Fill);
    let all = all.style(|_| container::Style { background: Some(iced::Color::BLACK.into()), text_color: Some(iced::Color::WHITE), ..Default::default() });
    Some(column![Space::new().height(crate::app::titlebar::HEIGHT), iced::widget::opaque(all)].into())
}

/// The player's line: play, the name and time, and the place in it. `i`: the block it's in.
fn controls<'a>(app: &'a App, name: &'a str, path: PathBuf, i: Option<usize>) -> Element<'a, Message> {
    let film = media_kind(name) == Some(MediaKind::Video);
    let clip = app.docs.audio.as_ref().filter(|a| a.path == path);
    let video = app.docs.video.as_ref().filter(|v| v.path == path).map(|v| v.now());
    let playing = clip.is_some_and(|a| !a.paused()) || video.as_ref().is_some_and(|v| !v.paused);
    let place = clip.map(|a| a.position()).or(video.map(|v| v.at)).unwrap_or_default();
    let length = app.docs.length(&path);
    let dragged = app.docs.scrub.as_ref().filter(|s| s.0 == path).map(|s| s.1);
    let at = dragged.unwrap_or(place.as_secs_f32());
    let shown = clock(Duration::try_from_secs_f32(at).unwrap_or_default());
    let time = muted(length.map_or(shown.clone(), |t| format!("{shown} / {}", clock(t)))).wrapping(text::Wrapping::None);
    let button = toggle(path.clone(), playing, 44.0);
    let shape = app.docs.shapes.get(&path).and_then(|s| s.as_ref());
    let total = length.map_or(0.0, |t| t.as_secs_f32());
    let wave = Bars {
        heights: shape.map_or_else(|| vec![0.35; BARS], |s| s.bars.clone()),
        // A file can play on past the length it states.
        value: if total > 0.0 { (at / total).min(1.0) } else { 0.0 },
        standing: false,
        set: (total > 0.0).then(|| Box::new(move |v: f32| msg(Msg::Scrub(path.clone(), v * total))) as Box<dyn Fn(f32) -> Message>),
        done: msg(Msg::ScrubDone),
    };
    let label = cut(container(text(name).size(ts(13.0)).wrapping(text::Wrapping::None)).width(Fill).clip(true), name, ts(13.0), iced::Font::with_name("Segoe UI"));
    let line = row![
        button,
        column![row![label, time].spacing(10).align_y(Alignment::Center), bars(wave, if film { 26.0 } else { 46.0 })].spacing(2).width(Fill),
    ]
    .push(i.filter(|_| film).map(|_| round_in("expand", "Show it large", SOFT, 24.0, Some(msg(Msg::OpenFile(name.into()))))))
    .push(i.map(remove));
    line.spacing(14).align_y(Alignment::Center).into()
}

fn youtube_input<'a>(i: usize, typed: &'a str) -> Element<'a, Message> {
    let input = text_input("Paste a YouTube link", typed)
        .id(block_id(i))
        .on_input(move |v| msg(Msg::Editor(editor::Msg::YouTube(i, v))))
        .size(ts(13.0))
        .padding([8, 12])
        .style(theme::text_input_style);
    let bad = !typed.trim().is_empty();
    let hint = bad.then(|| muted("That isn't a link to a YouTube video"));
    strip(i, "circle-play", column![crate::widgets::controls::well(input, bad), hint].spacing(4))
}
