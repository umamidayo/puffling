//! Windows notifications, and clicks on them.
use iced::Subscription;
use iced::futures::StreamExt;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use std::sync::{Mutex, Once};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoIncrementMTAUsage, CoRegisterClassObject, IClassFactory, IClassFactory_Impl, REGCLS_MULTIPLEUSE};
use windows::Win32::UI::Notifications::{INotificationActivationCallback, INotificationActivationCallback_Impl, NOTIFICATION_USER_INPUT_DATA};
use windows::core::{BOOL, GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement};

/// What Windows knows the app by.
pub const APP_ID: &str = "Kanban.Desktop";
/// Where Windows sends clicks: the id of `ReceiverFactory`.
const RECEIVER_ID: GUID = GUID::from_u128(0x3e6a9d41_8c27_4f5b_b1d0_92c4e7a5f613);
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

/// `s` shortened and escaped for XML, without the characters XML refuses.
fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .take(MAX_CHARS)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn xml(n: &Note, silent: bool) -> String {
    // What Windows hands back on a click: "board/card", or "board/" without a card.
    let launch = n.target.as_ref().map(|t| format!("{}/{}", t.board, t.card.as_deref().unwrap_or_default())).unwrap_or_default();
    format!(
        r#"<toast launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{}</toast>"#,
        escape(&launch),
        escape(&n.title),
        escape(&n.body),
        if silent || n.quietly { r#"<audio silent="true"/>"# } else { "" }
    )
}

/// Receives clicks. The notification's own `Activated` event isn't enough:
/// it stays silent once the pop-up has moved to the Action Center.
#[implement(INotificationActivationCallback)]
struct Receiver;

impl INotificationActivationCallback_Impl for Receiver_Impl {
    fn Activate(&self, _: &PCWSTR, launch: &PCWSTR, _: *const NOTIFICATION_USER_INPUT_DATA, _: u32) -> windows::core::Result<()> {
        // SAFETY: Windows passes a nul-terminated string.
        let launch = unsafe { launch.to_string() }.unwrap_or_default();
        if let (Some((board, card)), Some(tx)) = (launch.split_once('/'), &*CLICKS.lock().unwrap()) {
            let card = (!card.is_empty()).then(|| card.to_string());
            let _ = tx.unbounded_send(Target { board: board.into(), card });
        }
        Ok(())
    }
}

#[implement(IClassFactory)]
struct ReceiverFactory;

impl IClassFactory_Impl for ReceiverFactory_Impl {
    fn CreateInstance(&self, _: Ref<'_, IUnknown>, iid: *const GUID, out: *mut *mut std::ffi::c_void) -> windows::core::Result<()> {
        let receiver: IUnknown = Receiver.into();
        // SAFETY: both pointers come from COM.
        unsafe { receiver.query(iid, out).ok() }
    }

    fn LockServer(&self, _: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Starts receiving clicks, until the app closes. If it fails, clicks do nothing.
fn receive_clicks() {
    // A thread of its own: the UI thread has another kind of COM setup.
    std::thread::spawn(|| {
        let factory: IClassFactory = ReceiverFactory.into();
        // SAFETY: plain COM calls; COM keeps its own reference to the factory.
        unsafe { CoIncrementMTAUsage().and_then(|_| CoRegisterClassObject(&RECEIVER_ID, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE)) }
    });
}

/// Tells Windows the name to show above notifications, and who receives clicks.
fn register() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}"));
    for (name, value) in [("DisplayName", "Puffling".to_string()), ("CustomActivator", format!("{{{RECEIVER_ID:?}}}"))] {
        let (name, value) = (wide(name), wide(&value));
        // SAFETY: all three strings are nul-terminated and outlive the call. If it fails, Windows shows the id instead.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
    }
}

/// Shows `n`; `silent` when the app plays its own sound. Takes a few milliseconds.
pub fn show(n: &Note, silent: bool) -> Result<(), String> {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(register);
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).map_err(|e| e.message())?;
    // The very first time, Windows may not know the app yet and answers with an error.
    if notifier.Setting().is_ok_and(|s| s != NotificationSetting::Enabled) {
        return Err("Windows has notifications turned off for Puffling".into());
    }
    let show = || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml(n, silent)))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from(&n.tag))?;
        toast.SetGroup(&HSTRING::from("kanban"))?;
        toast.SetSuppressPopup(n.quietly)?;
        notifier.Show(&toast)
    };
    show().map_err(|e| e.message())
}

/// Clicks on notifications, also on ones shown before the app was last closed.
pub fn clicks() -> Subscription<Target> {
    Subscription::run(|| {
        let (tx, rx) = unbounded();
        *CLICKS.lock().unwrap() = Some(tx);
        static RECEIVING: Once = Once::new();
        RECEIVING.call_once(receive_clicks);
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

    /// What Windows does on a click, without Windows.
    #[test]
    fn click_reaches_the_app_with_its_target() {
        let (tx, mut rx) = unbounded();
        *CLICKS.lock().unwrap() = Some(tx);
        for card in [Some("c1".to_string()), None] {
            let target = Target { board: "b1".into(), card };
            let doc = XmlDocument::new().unwrap();
            doc.LoadXml(&HSTRING::from(xml(&Note { target: Some(target.clone()), ..note("a") }, false))).unwrap();
            let launch = doc.DocumentElement().unwrap().GetAttribute(&HSTRING::from("launch")).unwrap();
            let factory: IClassFactory = ReceiverFactory.into();
            // SAFETY: the strings outlive the call; there is no user input.
            unsafe {
                let receiver: INotificationActivationCallback = factory.CreateInstance(None).unwrap();
                receiver.Activate(&HSTRING::from(APP_ID), &launch, &[]).unwrap();
            }
            assert_eq!(rx.try_recv().unwrap(), target);
        }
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
