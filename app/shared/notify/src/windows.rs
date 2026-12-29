//! Windows' own toasts, under the name the installer gives the app
use crate::{Pressed, Shown, System};
use windows::core::{IInspectable, Result, HSTRING};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier, ToastTemplateType};

const APP: &str = "org.commonty.app";

struct Toasts {
    to: ToastNotifier,
    pressed: Pressed,
}

pub fn open(pressed: Pressed) -> Option<Box<dyn System>> {
    match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP)) {
        Ok(to) => Some(Box::new(Toasts { to, pressed })),
        Err(e) => {
            eprintln!("notifications: Windows shows none: {e}");
            None
        }
    }
}

impl Toasts {
    fn toast(&self, n: &Shown) -> Result<()> {
        // a title and a text, each put in as text, never as XML
        let xml = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
        let places = xml.GetElementsByTagName(&HSTRING::from("text"))?;
        for (at, words) in [(0, &n.title), (1, &n.text)] {
            places.Item(at)?.AppendChild(&xml.CreateTextNode(&HSTRING::from(words.as_str()))?)?;
        }
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        toast.SetTag(&HSTRING::from(n.key.as_str()))?;
        toast.SetGroup(&HSTRING::from("commonty"))?;
        let (key, pressed) = (n.key.clone(), self.pressed.clone());
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            pressed(&key);
            Ok(())
        }))?;
        self.to.Show(&toast)
    }
}

impl System for Toasts {
    fn show(&mut self, n: &Shown) {
        if let Err(e) = self.toast(n) {
            eprintln!("notifications: not shown: {e}");
        }
    }

    fn take(&mut self, keys: &[String]) {
        let Ok(history) = ToastNotificationManager::History() else { return };
        for key in keys {
            let _ = history.RemoveGroupedTagWithId(&HSTRING::from(key.as_str()), &HSTRING::from("commonty"), &HSTRING::from(APP));
        }
    }
}
