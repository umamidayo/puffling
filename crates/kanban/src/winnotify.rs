//! Windows notifications, and clicks on them.
use iced::Subscription;
use iced::futures::StreamExt;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, Once};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager};
use windows::core::HSTRING;

/// What Windows knows the app by.
const APP_ID: &str = "Kanban.Desktop";
const MAX_CHARS: usize = 200;

/// What a click on a notification opens.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub board: String,
    pub card: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// A new note replaces the earlier one with the same tag. At most 64 characters.
    pub tag: String,
    pub title: String,
    pub body: String,
    pub target: Option<Target>,
    /// Goes to the Action Center without a pop-up.
    pub quietly: bool,
}

/// Where clicks go: the running subscription.
static CLICKS: Mutex<Option<UnboundedSender<Target>>> = Mutex::new(None);
/// Windows reports clicks only while the notification object lives.
static SHOWN: LazyLock<Mutex<HashMap<String, ToastNotification>>> = LazyLock::new(Default::default);

/// `s` shortened and escaped for XML, without the characters XML refuses.
fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .take(MAX_CHARS)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn xml(n: &Note, silent: bool) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{}</toast>"#,
        escape(&n.title),
        escape(&n.body),
        if silent || n.quietly { r#"<audio silent="true"/>"# } else { "" }
    )
}

/// Tells Windows the name to show above notifications.
fn register() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name, value) = (wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}")), wide("DisplayName"), wide("Kanban"));
    // SAFETY: all three strings are nul-terminated and outlive the call. If it fails, Windows shows the id instead.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
}

/// Shows `n`; `silent` when the app plays its own sound. Takes a few milliseconds.
pub fn show(n: &Note, silent: bool) -> Result<(), String> {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(register);
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).map_err(|e| e.message())?;
    // The very first time, Windows may not know the app yet and answers with an error.
    if notifier.Setting().is_ok_and(|s| s != NotificationSetting::Enabled) {
        return Err("Windows has notifications turned off for Kanban".into());
    }
    let build = || -> windows::core::Result<ToastNotification> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml(n, silent)))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from(&n.tag))?;
        toast.SetGroup(&HSTRING::from("kanban"))?;
        toast.SetSuppressPopup(n.quietly)?;
        if let Some(target) = n.target.clone() {
            toast.Activated(&TypedEventHandler::new(move |_, _| {
                if let Some(tx) = &*CLICKS.lock().unwrap() {
                    let _ = tx.unbounded_send(target.clone());
                }
                Ok(())
            }))?;
        }
        notifier.Show(&toast)?;
        Ok(toast)
    };
    let toast = build().map_err(|e| e.message())?;
    SHOWN.lock().unwrap().insert(n.tag.clone(), toast);
    Ok(())
}

/// Clicks on notifications this run has shown.
pub fn clicks() -> Subscription<Target> {
    Subscription::run(|| {
        let (tx, rx) = unbounded();
        *CLICKS.lock().unwrap() = Some(tx);
        rx.boxed()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(title: &str) -> Note {
        Note { tag: "test".into(), title: title.into(), body: "Board".into(), target: None, quietly: false }
    }

    #[test]
    fn any_text_makes_valid_xml() {
        for (title, shown) in [
            ("a <b> & \"c\"", "a <b> & \"c\"".to_string()),
            ("tab\u{1}\u{0}end\u{ffff}", "tabend".into()),
            (&"é".repeat(5000), "é".repeat(200)),
            ("🎉", "🎉".into()),
        ] {
            let doc = XmlDocument::new().unwrap();
            doc.LoadXml(&HSTRING::from(xml(&note(title), false))).unwrap();
            let first = doc.GetElementsByTagName(&HSTRING::from("text")).unwrap().Item(0).unwrap();
            assert_eq!(first.InnerText().unwrap().to_string(), shown);
        }
    }

    #[test]
    fn silent_only_when_asked() {
        let audio = r#"<audio silent="true"/>"#;
        assert!(xml(&note("a"), true).contains(audio));
        assert!(!xml(&note("a"), false).contains("<audio"));
        // An update without a pop-up never chimes.
        assert!(xml(&Note { quietly: true, ..note("a") }, false).contains(audio));
    }

    #[test]
    #[ignore = "shows a real notification; run by hand"]
    fn notification_shows() {
        let mut n = note("Kanban test");
        show(&n, true).unwrap();
        n.quietly = true;
        n.body = "Updated quietly".into();
        show(&n, true).unwrap();
    }
}
