# App: notes on what differs from the design, and what is not done

## The device key

- The device's own storage key pair (storage's `keys::DeviceKey`) has its
  secret in the app's key store (TPM, keyring, Android keystore, Mac login
  keychain) under `device-key`, and in memory only while unlocked
  (`tauri/src/devkey.rs`). The storage folder holds no secret: the catalog,
  the account (signed, public), `inbox-key` (public) and sealed inbox items.
  The owner key generations are opened from the account with the device key
  at each unlock and never written (`Client::open_with`).
- Not encrypted at rest yet: the catalog (file names, sizes, times) is
  readable by whoever reads the folder. File contents are sealed.

## Devices from before per-device keys

A device set up earlier has the owner's master key in a file in its storage
folder: `key`, or `recovery-pending` where an earlier build of the app moved
it. Earlier builds also left `device-key` and `ring` there. The app reads the
master key into memory only until the account lists this device: the first
unlock that reaches a box adds the device's own key with a link the recovery
key signs (storage's `refresh_account`). From then on none of those files is
read, and each unlock prints the paths of those still there.

The app never deletes them. Remove them by hand after that unlock (the app
quit), from the storage folder in the app's data folder:

- Linux: `shred -u ~/.local/share/org.commonty.app/storage/{key,recovery-pending,device-key,ring}`
- Mac: `rm -P ~/Library/Application\ Support/org.commonty.app/storage/{key,recovery-pending,device-key,ring}`
- Windows: delete `key`, `recovery-pending`, `device-key` and `ring` in
  `%APPDATA%\org.commonty.app\storage`

Removing `key` or `recovery-pending` before a box was reached leaves the
device unable to open its files; the recovery key still sets it up again.

On Linux the app's `storage` folder is the same folder WebKitGTK keeps the
window's site storage in (per-origin folders and a `salt` file; the app's
data folder is the window's too). Their names differ, but moving the app's
to a folder of its own is open.

## Saving while locked

A file saved while locked is sealed to the inbox key of the account's current
generation (a public key derived from it, storage's `inbox.rs`) and kept in
`storage/inbox/` on the device. The next unlock opens each item and saves it
like any file, in the order saved, and the next sync uploads it. Not done:
uploading while locked, since every request to a box is signed with the
device key. If the account moved to a new generation since the last unlock,
saving waits for an unlock. A crash between taking an item and removing it
takes it again at the next unlock: one more identical version.

## Locking with the computer

Linux: logind's Lock signal, LockedHint and sleep. Windows: a hidden window
registered for the session's notifications (`WM_WTSSESSION_CHANGE`,
`WTS_SESSION_LOCK`) and `WM_POWERBROADCAST` suspend. Mac: the distributed
notification `com.apple.screenIsLocked` and NSWorkspace's will-sleep. Windows
and Mac are compile-checked here; GitHub's runners run them.

## Android

The keystore key needs the person: it works for 30 minutes (the idle lock's
default; `keystore::AUTH_WINDOW_SECS`) after a fingerprint, face or the
phone's PIN (Android 11+: strong biometric or device credential; older: any
unlock). Past that, unlocking shows the phone's confirm screen and asks to
unlock again. Turning the lock screen off ends the key; the phone then joins
again. The key has a new name, so a key made by an earlier build is not used.

## The device PIN

The TPM store wants the device PIN, typed into the page. The page reads it
from the field straight into the one `unlock` call and empties the field
before awaiting it; no page variable keeps it (checked by
`core/tests/config.rs`). Rust takes it as `Zeroizing<String>`. What remains:
the field holds it while it is typed; the JavaScript string lives until the
page's garbage collector takes it, and cannot be wiped; Tauri's IPC buffers
(the isolation frame's sealed payload, opened and parsed in Rust) are freed,
not wiped. A native prompt would avoid the page but not the toolkit's own
buffers; it is not built.

## Connections to boxes

Boxes in the catalog named by network address (`net:<key>?direct=...&relay=...`,
added by a device with the storage command) are reached with storage/net's
`RemoteStore`: straight over Noise on a shared network, through the relay
otherwise, every request signed by the device key, nearest first by measured
round trips (`tauri/src/net.rs`). The relay's Worker is given the account once
per run. Where boxes are is taken from the Worker only when the device knows
the Worker's key, and checked by the client. Each unlock connects, takes in
the inbox, syncs (other devices' files appear) and connects again. The window's
commands are unchanged. A device the boxes' account no longer lists (revoked)
does not unlock. Not done: syncing again while unlocked, and showing a box
that is away; an unlock waits out each away box's connect timeout (3 s a
try).
