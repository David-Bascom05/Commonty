//! Dictation (docs/design/dictation.md): settings and library places.
//! The index is off by default: dictations and meetings are what the member
//! said, so Monty learns their titles only when the member turns it on.

use crate::build::*;
use commonty_monty_api::{Effect, Manifest};

pub fn manifest() -> Manifest {
    Manifest {
        app: "dictation".to_string(),
        version: 1,
        places: vec![
            place(
                "dictation.home",
                "Dictation",
                "Speak and have it typed; the microphone and the last text",
                &["dictate", "speech to text"],
                "dictation/home",
            ),
            place(
                "dictation.library",
                "Dictation library",
                "Saved dictations, meeting notes and transcripts, searchable",
                &["my dictations", "transcripts", "history"],
                "dictation/library",
            ),
            place(
                "dictation.meetings",
                "Meeting notes",
                "Recordings turned into notes and transcripts",
                &["meeting", "recordings"],
                "dictation/library/meetings",
            ),
            place(
                "dictation.settings",
                "Settings, Dictation",
                "Hotkey, clean-up, history period and recordings",
                &["dictation settings", "hotkey"],
                "dictation/settings",
            ),
            place(
                "dictation.languages",
                "Dictation languages",
                "Languages per device, or automatic",
                &["language", "chinese", "spanish"],
                "dictation/settings/languages",
            ),
            place(
                "dictation.vocabulary",
                "Dictation vocabulary",
                "Words and corrections that Dictation learns",
                &["custom words", "names"],
                "dictation/settings/vocabulary",
            ),
            place(
                "dictation.models",
                "Dictation models",
                "Download or remove the speech models stored on this device",
                &["whisper", "download model"],
                "dictation/settings/models",
            ),
            place(
                "dictation.helper",
                "Let my other devices help",
                "Let this device do the recognition for the member's other devices",
                &["helper device", "offload"],
                "dictation/settings/helper",
            ),
        ],
        controls: vec![
            control("dictation.hotkey-field", "dictation.settings", "Hotkey"),
            control("dictation.models-download", "dictation.models", "Download"),
            control(
                "dictation.helper-switch",
                "dictation.helper",
                "Let my other devices use this one",
            ),
        ],
        routines: vec![
            routine(
                "dictation.set-hotkey",
                "Set the dictation hotkey",
                "Show where to choose the key that starts dictating anywhere",
                vec![
                    go("dictation.settings"),
                    point("dictation.hotkey-field", "Click here, then press your keys"),
                    say("Click here and press the keys you want."),
                ],
            ),
            routine(
                "dictation.get-model",
                "Download a speech model",
                "Show where to download a speech model for this device",
                vec![
                    go("dictation.models"),
                    point("dictation.models-download", "Download a model here"),
                ],
            ),
            routine(
                "dictation.use-helper",
                "Use another device for recognition",
                "Show how a strong device can help a weak phone dictate",
                vec![
                    go("dictation.helper"),
                    point(
                        "dictation.helper-switch",
                        "Switch this on the stronger device",
                    ),
                    say("Switch this on the stronger device."),
                ],
            ),
        ],
        actions: vec![
            action(
                "dictation.start",
                "Start dictating",
                "Start listening and typing what is said",
                vec![],
                Effect::Change,
                "dictation.start",
            ),
            action(
                "dictation.stop",
                "Stop dictating",
                "Stop listening",
                vec![],
                Effect::Change,
                "dictation.stop",
            ),
        ],
        index: index(&["dictation", "meeting"], false),
        state: state(&[]),
    }
}
