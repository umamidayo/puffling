//! The window that installs the app, and the one that removes it.
mod files;

use crate::app::titlebar;
use crate::theme::{self, MEDIUM, SEMIBOLD, SOFT, resolve, ts};
use crate::widgets::controls::{action, tile};
use crate::widgets::{fx, puffling::puffling};
pub use files::{is_installer, make_installer};
use files::{NAME, Places};
use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Element, Fill, Font, Size, Subscription, Task, window};

const SIZE: Size = Size::new(420.0, 476.0);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Job {
    Install,
    Update,
    Remove,
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    Ready,
    Busy,
    /// Is an older copy still running?
    Done(bool),
    Failed(String),
}

struct Setup {
    job: Job,
    stage: Stage,
    desktop: bool,
    places: Places,
}

#[derive(Debug, Clone)]
enum Msg {
    Opened(window::Id),
    Desktop,
    Go,
    Went(Result<bool, String>),
    /// Opens the installed app.
    Open,
    Minimize,
    Close,
}

pub fn run(remove: bool) -> iced::Result {
    let places = match Places::real() {
        Ok(p) => p,
        Err(e) => {
            rfd::MessageDialog::new().set_title(NAME).set_description(format!("Windows didn't say where apps go: {e}")).show();
            return Ok(());
        }
    };
    iced::application(move || Setup::new(remove, places.clone()), Setup::update, Setup::view)
        .title(NAME)
        .theme(|_: &Setup| theme::app_theme())
        .default_font(Font::with_name("Segoe UI"))
        .subscription(|_| Subscription::batch([window::open_events().map(Msg::Opened)]))
        .window(window::Settings { size: SIZE, resizable: false, decorations: false, position: window::Position::Centered, ..Default::default() })
        .run()
}

impl Setup {
    fn new(remove: bool, places: Places) -> Setup {
        let had = places.exe().exists();
        let job = if remove { Job::Remove } else if had { Job::Update } else { Job::Install };
        Setup { job, stage: Stage::Ready, desktop: !had || places.has_desktop_icon(), places }
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Opened(id) => return titlebar::hook(id),
            Msg::Desktop => self.desktop = !self.desktop,
            Msg::Go if self.stage != Stage::Busy => {
                self.stage = Stage::Busy;
                let (job, places, desktop) = (self.job, self.places.clone(), self.desktop);
                let work = move || if job == Job::Remove { files::uninstall(&places).map(|_| false) } else { files::install(&places, desktop) };
                return Task::perform(async move { tokio::task::spawn_blocking(work).await }, |r| Msg::Went(r.unwrap_or_else(|e| Err(e.to_string()))));
            }
            Msg::Go => {}
            Msg::Went(r) => self.stage = r.map_or_else(Stage::Failed, Stage::Done),
            Msg::Open => match std::process::Command::new(self.places.exe()).spawn() {
                Ok(_) => return iced::exit(),
                Err(e) => self.stage = Stage::Failed(format!("Couldn't open {NAME}: {e}")),
            },
            Msg::Minimize => return window::latest().and_then(|id| window::minimize(id, true)),
            Msg::Close => return iced::exit(),
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        let removing = self.job == Job::Remove;
        let done = matches!(self.stage, Stage::Done(_));
        let (title, line) = match (&self.stage, self.job) {
            (Stage::Done(_), Job::Remove) => ("Puffling is gone", "Your boards are still on this computer."),
            (Stage::Done(true), _) => ("Puffling is ready", "Puffling or your AI app still has the old version open. Close and reopen them to get the new one."),
            (Stage::Done(false), _) => ("Puffling is ready", "You can also find it in the Start menu."),
            (Stage::Failed(e), _) => ("That didn't work", e.as_str()),
            (_, Job::Remove) => ("Remove Puffling?", "Your boards stay on this computer."),
            (_, Job::Update) => ("Puffling", "A new version is ready. Your boards stay as they are."),
            (_, Job::Install) => ("Puffling", "Your boards, cards and docs, all in one place."),
        };
        let failed = matches!(self.stage, Stage::Failed(_));
        let go = |icon, word| action(icon, word).on_press_maybe((self.stage != Stage::Busy).then_some(Msg::Go));
        let buttons: Element<'_, Msg> = match (&self.stage, self.job) {
            (Stage::Done(_), Job::Remove) => action("check", "Close").main().on_press(Msg::Close).into(),
            (Stage::Done(_), _) => action("arrow-right", "Open Puffling").main().on_press(Msg::Open).into(),
            (_, Job::Remove) => row![Element::from(go("trash-2", "Remove").danger()), Element::from(action("x", "Keep it").on_press(Msg::Close))].spacing(10).into(),
            (Stage::Busy, _) => go("download", "Installing…").main().into(),
            (Stage::Failed(_), _) => go("refresh-cw", "Try again").main().into(),
            (_, Job::Update) => go("download", "Update").main().into(),
            (_, Job::Install) => go("download", "Install").main().into(),
        };
        // Keeps its room when it's gone, so nothing jumps.
        let options: Element<'_, Msg> = if removing || done {
            Space::new().height(ts(58.0)).into()
        } else {
            tile("monitor", "Desktop icon", "", self.desktop, resolve("violet"), Msg::Desktop)
        };
        let words = column![
            text(title).size(ts(24.0)).font(SEMIBOLD),
            text(line).size(ts(13.0)).font(MEDIUM).color(if failed { resolve("red") } else { SOFT }).center().width(Fill).height(ts(40.0)),
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        let body = column![puffling(132.0, true, done && !removing), words, options, buttons].spacing(20).align_x(Alignment::Center);
        let bar = titlebar::bar(vec![titlebar::control("minus", "Minimize", Msg::Minimize, false), titlebar::control("x", "Close", Msg::Close, true)]);
        fx::layer(container(column![bar, container(body).padding([26, 40]).width(Fill)]).width(Fill).height(Fill).style(theme::main_area))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use files::tests::places;
    use iced_test::Simulator;

    fn ui(s: &Setup) -> Simulator<'_, Msg> {
        Simulator::with_size(iced::Settings { default_font: Font::with_name("Segoe UI"), ..Default::default() }, SIZE, s.view())
    }

    #[test]
    fn offers_what_fits_the_computer() {
        let t = places();
        let mut s = Setup::new(false, t.1.clone());
        assert!(s.job == Job::Install && s.desktop);
        let mut u = ui(&s);
        u.click("Desktop icon").unwrap();
        u.click("Install").unwrap();
        let msgs: Vec<Msg> = u.into_messages().collect();
        assert!(matches!(msgs[..], [Msg::Desktop, Msg::Go]));
        for m in msgs {
            let _ = s.update(m);
        }
        assert!(!s.desktop && s.stage == Stage::Busy);
        assert_eq!(s.update(Msg::Go).units(), 0, "once is enough");

        std::fs::create_dir_all(&t.1.program).unwrap();
        std::fs::write(t.1.exe(), "x").unwrap();
        let s = Setup::new(false, t.1.clone());
        assert!(s.job == Job::Update && !s.desktop, "an update leaves the desktop as it is");
        assert_eq!(Setup::new(true, t.1.clone()).job, Job::Remove);
    }

    #[test]
    fn a_failure_says_why_and_can_be_tried_again() {
        let t = places();
        let mut s = Setup::new(false, t.1.clone());
        let _ = s.update(Msg::Went(Err("Couldn't copy the app: disk full".into())));
        let mut u = ui(&s);
        u.find("Couldn't copy the app: disk full").unwrap();
        u.click("Try again").unwrap();
        assert!(matches!(u.into_messages().collect::<Vec<_>>()[..], [Msg::Go]));
    }

    /// `FIT_DIR=<folder> cargo test setup::tests::pictures -- --ignored`
    #[test]
    #[ignore = "writes pictures for a person to look at"]
    fn pictures() {
        let dir = std::path::PathBuf::from(std::env::var_os("FIT_DIR").expect("set FIT_DIR"));
        let t = places();
        crate::app::anim::set_on(false);
        let why = "Couldn't copy the app: There is not enough space on the disk. (os error 112)";
        for (name, job, stage) in [
            ("install", Job::Install, Stage::Ready),
            ("busy", Job::Install, Stage::Busy),
            ("done", Job::Install, Stage::Done(false)),
            ("done-old", Job::Update, Stage::Done(true)),
            ("update", Job::Update, Stage::Ready),
            ("failed", Job::Install, Stage::Failed(why.into())),
            ("remove", Job::Remove, Stage::Ready),
            ("removed", Job::Remove, Stage::Done(false)),
        ] {
            let s = Setup { job, stage, desktop: true, places: t.1.clone() };
            let pic = ui(&s).snapshot(&theme::app_theme()).unwrap();
            assert!(pic.matches_image(dir.join(format!("setup-{name}.png"))).unwrap());
        }
        crate::app::anim::set_on(true);
    }
}
