//! The text selected in the app that has the keyboard, asked of the app through UI Automation, as a screen reader asks: no key is
//! pressed and the clipboard is not touched. A password field says that it is one, and is not asked for its text.
use commonty_voice::select::{self, Unread};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation2, IUIAutomationTextPattern, UIA_TextPatternId};

/// How long the app has to answer each question, in milliseconds
const ANSWER: u32 = 700;

/// The text that is selected in the app that has the keyboard.
pub fn selected() -> Result<String, Unread> {
    // on a thread of its own: how a thread uses COM is set once, and the caller's may be set otherwise
    std::thread::spawn(|| {
        // SAFETY: COM is begun and ended on this thread, and what is made in between is gone before it ends.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(failed)?;
            let said = ask();
            CoUninitialize();
            said
        }
    })
    .join()
    .unwrap_or_else(|_| Err(Unread::Failed("the thread that asked ended".into())))
}

fn failed(e: windows::core::Error) -> Unread {
    Unread::Failed(e.message())
}

/// # Safety
/// COM is begun on this thread.
unsafe fn ask() -> Result<String, Unread> {
    // SAFETY: each call is on an object the one before gave, on the thread that made them.
    unsafe {
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(failed)?;
        ui.SetConnectionTimeout(ANSWER).map_err(failed)?;
        ui.SetTransactionTimeout(ANSWER).map_err(failed)?;
        let field = ui.GetFocusedElement().map_err(|_| Unread::Silent)?;
        // one that does not say is not asked either
        if field.CurrentIsPassword().map_or(true, |p| p.as_bool()) {
            return Err(Unread::Nothing);
        }
        let text: IUIAutomationTextPattern = field.GetCurrentPatternAs(UIA_TextPatternId).map_err(|_| Unread::Nothing)?;
        let ranges = text.GetSelection().map_err(|_| Unread::Nothing)?;
        // several at once, as in a column of a table, would not be written over as one
        if ranges.Length().map_err(failed)? != 1 {
            return Err(Unread::Nothing);
        }
        // counted in halves of a character, for those that take two
        let read = ranges.GetElement(0).and_then(|r| r.GetText(select::MOST as i32 * 2 + 1)).map_err(|_| Unread::Silent)?;
        select::text(read.to_string())
    }
}
