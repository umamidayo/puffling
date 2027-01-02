//! Names and faces: who did something, on one's own boards and the team's.
use super::App;
use crate::theme::{CLAUDE, SEMIBOLD, dot, on, resolve, tok};
use iced::widget::{Space, container, row, stack, text};
use iced::{Color, Element};
use kanban_core::model::Author;

#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    pub name: String,
    pub letter: String,
    pub color: Color,
    pub me: bool,
    pub ai: bool,
}

impl Who {
    pub fn words(&self) -> String {
        match (self.me, self.ai) {
            (true, false) => "You".into(),
            (true, true) => self.name.clone(),
            (false, false) => self.name.clone(),
            (false, true) => format!("{}'s AI", self.name),
        }
    }
}

impl App {
    /// Who one is on the shown boards, if those are the team's.
    pub fn me(&self) -> Option<&str> {
        self.account.as_ref().filter(|_| self.shows_cloud()).map(|a| a.me.as_str())
    }

    /// Everyone in the shown boards' team, oneself first.
    pub fn teammates(&self) -> Vec<(String, Who)> {
        let Some(a) = self.account.as_ref().filter(|_| self.shows_cloud()) else { return Vec::new() };
        let mut all: Vec<_> = a.team.people.iter().filter(|p| !p.gone).map(|p| (p.id.clone(), self.who(Author::User, Some(&p.id)))).collect();
        all.sort_by_key(|p| !p.1.me);
        all
    }

    /// Who made a change. One's own AI by its app's name, as there may be several.
    pub fn signed(&self, e: &kanban_core::activity::ActivityEntry) -> Who {
        let mut w = self.who(e.by, e.who.as_deref());
        if let Some(ai) = e.ai.as_deref().filter(|_| w.me && w.ai) {
            w.name = app_name(ai);
            w.letter = w.name.chars().take(1).flat_map(char::to_uppercase).collect();
        }
        w
    }

    pub fn who(&self, by: Author, who: Option<&str>) -> Who {
        let (me, ai) = (!self.shows_cloud() || who.is_some() && who == self.me(), by == Author::Claude);
        if me && ai {
            return Who { name: "AI".into(), letter: "C".into(), color: CLAUDE, me, ai };
        }
        let person = self.account.as_ref().filter(|_| self.shows_cloud()).and_then(|a| a.team.people.iter().find(|p| Some(p.id.as_str()) == who));
        let (name, color) = person.map_or((if me { "You" } else { "Someone" }, "slate"), |p| (&p.name, &p.color));
        Who { name: name.into(), letter: name.chars().take(1).flat_map(char::to_uppercase).collect(), color: resolve(color), me, ai }
    }
}

/// What an AI app is called, from what it calls itself (`codex-mcp-client`).
fn app_name(ai: &str) -> String {
    let low = ai.to_lowercase();
    for (part, name) in [("codex", "Codex"), ("claude", "Claude"), ("cursor", "Cursor"), ("gemini", "Gemini"), ("copilot", "Copilot"), ("visual studio code", "VS Code"), ("vscode", "VS Code")] {
        if low.contains(part) {
            return name.into();
        }
    }
    ai.chars().take(24).collect()
}

/// A circle with their letter. Someone else's AI has a violet dot beside it.
pub fn face<'a, M: 'a>(w: &Who, across: f32) -> Element<'a, M> {
    let circle = container(text(w.letter.clone()).size(across * 0.43).font(SEMIBOLD).color(on(w.color))).center(across).style(dot(w.color));
    let ai = (w.ai && !w.me).then(|| {
        let small = container(Space::new().width(across * 0.34).height(across * 0.34)).style(dot(CLAUDE));
        container(small).align_right(across).align_bottom(across)
    });
    stack![circle].push(ai).into()
}

/// Several, each over a quarter of the one before.
pub fn faces<'a, M: 'a>(list: &[Who], across: f32) -> Element<'a, M> {
    let rim = |w: &Who| container(face(w, across - 2.0)).padding(1).style(dot(tok().card));
    let each = list.iter().enumerate().map(|(i, w)| row![Space::new().width(across * 0.75 * i as f32), rim(w)].into());
    // A stack is as wide as its first part.
    let wide = Space::new().width(across * (1.0 + 0.75 * list.len().saturating_sub(1) as f32)).height(across);
    stack(std::iter::once(wide.into()).chain(each)).into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn apps_have_short_names() {
        for (ai, name) in [("codex-mcp-client", "Codex"), ("claude-ai", "Claude"), ("Visual Studio Code - Insiders", "VS Code"), ("Zed", "Zed")] {
            assert_eq!(super::app_name(ai), name);
        }
    }
}
