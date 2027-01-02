//! This device: its memory, its network, and which files it translates with
use crate::files::{self, Manifest};
use crate::{Host, Load, Pack, Translation, APP, IDLE};
use commonty_app_device::device::Device;

/// The least memory for the translator, text alone: measured on a computer it
/// takes 2 GB while it works, and the system and the person's programs want
/// theirs
#[cfg(not(target_os = "android"))]
const MEMORY: u64 = 6_000_000_000;
/// A phone's is what a talk was tried with (app/core apps.rs); less is not tried yet
#[cfg(target_os = "android")]
const MEMORY: u64 = commonty_app_core::apps::TRANSLATE_MEMORY;

struct Here(Device);

impl Host for Here {
    fn metered(&self) -> bool {
        #[cfg(target_os = "android")]
        return commonty_app_device::android::metered();
        #[cfg(not(target_os = "android"))]
        false
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        self.0.behind(APP, |_| work())
    }
    fn language(&self) -> String {
        self.0.settings().reads
    }
    fn free(&self) -> Option<u64> {
        free(&self.0)
    }
}

fn free(device: &Device) -> Option<u64> {
    commonty_storage::boxes::disk_space(&device.dir).ok().map(|(free, _)| free)
}

fn memory() -> Option<u64> {
    #[cfg(target_os = "android")]
    return commonty_app_device::android::memory();
    #[cfg(target_os = "linux")]
    return Some(commonty_ai_device::models::ram());
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    None
}

fn with(manifest: Manifest) -> Option<Load> {
    #[cfg(target_os = "android")]
    return manifest.published().then(|| Box::new(|dir: &std::path::Path| commonty_translate::Engine::load_text(dir).map(Into::into)) as Load);
    #[cfg(target_os = "linux")]
    return manifest.files.first().cloned().map(|file| Box::new(move |dir: &std::path::Path| crate::computer::open(dir, &file)) as Load);
    // the engine is not built there yet (docs/design/ai.md)
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    {
        let _ = manifest;
        None
    }
}

/// The files a device with so much memory translates with; none: too small
pub fn pack(memory: Option<u64>) -> Option<Pack> {
    if memory.is_some_and(|m| m < MEMORY) {
        return None;
    }
    let manifest = files::text();
    with(manifest.clone()).map(|load| Pack { manifest, load })
}

pub fn this_device(device: &Device) -> Translation {
    // beside the Translate app's own files, which are the same ones
    Translation::new(device.dir.join("translate"), pack(memory()), Box::new(Here(device.clone())), IDLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_too_small_has_nothing_to_translate_with() {
        assert!(pack(Some(MEMORY - 1)).is_none());
        #[cfg(target_os = "linux")]
        assert!(pack(Some(MEMORY)).is_some_and(|p| p.manifest.files.len() == 1));
    }
}
