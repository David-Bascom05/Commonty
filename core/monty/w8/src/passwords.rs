//! Passwords: places and routines, nothing else (monty.md, Build plan, W8).
//!
//! No state, no index, no actions: the manifest test says so. Monty can take
//! the member to a screen and walk them through a setup. He never sees an
//! item, a name, a count or whether the vault is open. While locked there is
//! no button at all (W1's rule; nothing here changes that).

use crate::build::*;
use crate::{Expect, Phrasing};
use commonty_monty_api::{IndexSpec, Manifest, StateSchema};

pub fn manifest() -> Manifest {
    Manifest {
        app: "passwords".to_string(),
        version: 1,
        places: vec![
            place("passwords.browse", "Passwords", "The vault and its folders, search, favourites and trash", &["my passwords", "vault", "logins"], "passwords/browse"),
            place("passwords.trash", "Passwords trash", "Deleted password items kept for a while; restore or empty them", &["deleted passwords", "password bin"], "passwords/trash"),
            place("passwords.generator", "Password generator", "Make a password, passphrase or username", &["generate a password", "make a passphrase"], "passwords/generator"),
            place("passwords.sends", "Sends", "Send a secret or file that expires; list and delete your sends", &["send a secret", "bitwarden send"], "passwords/sends"),
            place("passwords.emergency", "Emergency access", "Who can ask for your vault, requests to refuse, vaults given to you", &["emergency contact", "trusted person"], "passwords/emergency"),
            place("passwords.import-export", "Import and export", "Bring passwords in from Bitwarden or another manager, or export a copy", &["import passwords", "export my vault", "move from another manager"], "passwords/import-export"),
            place("passwords.settings", "Settings, Passwords", "Stay-open time, website icons and Bitwarden apps", &["password settings", "how long stays unlocked"], "passwords/settings"),
            place("passwords.bitwarden-apps", "Bitwarden apps", "The address to paste into a Bitwarden app or extension, and trusting this device's certificate", &["bitwarden extension", "connect bitwarden", "browser extension"], "passwords/settings/bitwarden-apps"),
        ],
        controls: vec![
            control("passwords.server-address", "passwords.bitwarden-apps", "Server address"),
            control("passwords.trust-certificate", "passwords.bitwarden-apps", "Trust this device's certificate"),
        ],
        routines: vec![
            routine("passwords.connect-bitwarden-app", "Connect a Bitwarden app", "Walk through pointing a Bitwarden browser extension or phone app at Commonty", vec![
                    go("passwords.bitwarden-apps"),
                    say("In the Bitwarden app, choose self-hosted and paste this address."),
                    point("passwords.server-address", "Paste this address into the Bitwarden app"),
                    say("If a browser warns about the certificate, trust it here."),
                    point("passwords.trust-certificate", "Press this to trust the certificate"),
                ]),
            routine("passwords.tour", "Tour of Passwords", "A short look at where things are in Passwords", vec![
                    go("passwords.browse"),
                    say("Your vault and its folders are here."),
                    go("passwords.generator"),
                    say("The generator makes passwords and passphrases."),
                ]),
        ],
        actions: vec![],
        index: IndexSpec::none(),
        state: StateSchema::none(),
    }
}

pub fn phrasings() -> &'static [Phrasing] {
    use Expect::*;
    &[
        Phrasing {
            text: "open my passwords",
            expect: Go("passwords.browse"),
        },
        Phrasing {
            text: "take me to the vault",
            expect: Go("passwords.browse"),
        },
        Phrasing {
            text: "where are my logins",
            expect: Go("passwords.browse"),
        },
        Phrasing {
            text: "restore a deleted password",
            expect: Go("passwords.trash"),
        },
        Phrasing {
            text: "make me a strong password",
            expect: Go("passwords.generator"),
        },
        Phrasing {
            text: "I want a passphrase",
            expect: Go("passwords.generator"),
        },
        Phrasing {
            text: "send someone a secret that expires",
            expect: Go("passwords.sends"),
        },
        Phrasing {
            text: "set up emergency access",
            expect: Go("passwords.emergency"),
        },
        Phrasing {
            text: "import from lastpass",
            expect: Go("passwords.import-export"),
        },
        Phrasing {
            text: "export my vault",
            expect: Go("passwords.import-export"),
        },
        Phrasing {
            text: "what is the address for the bitwarden app",
            expect: Go("passwords.bitwarden-apps"),
        },
        Phrasing {
            text: "how long does the vault stay unlocked",
            expect: Go("passwords.settings"),
        },
        Phrasing {
            text: "connect the bitwarden browser extension",
            expect: Run("passwords.connect-bitwarden-app"),
        },
        Phrasing {
            text: "how do I use my passwords in chrome",
            expect: Run("passwords.connect-bitwarden-app"),
        },
        Phrasing {
            text: "show me around passwords",
            expect: Run("passwords.tour"),
        },
        Phrasing {
            text: "is my password strong enough",
            expect: Hand,
        },
    ]
}
