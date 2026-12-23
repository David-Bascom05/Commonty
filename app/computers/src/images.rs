//! How the library's images stand on boxes (docs/design/images.md,
//! Building), for the Images pages: the controller's `image-builds` (the
//! member's own boxes by name, and how many boxes have each ready), asked at
//! most once a minute however often a page draws, and after a failure not
//! again for a minute, doubling up to an hour (computers.rs, Paced)
#[allow(unused_imports)]
use crate::prelude::*;
use crate::computers::{paced_list, Paced};
use commonty_app_device::control::Control;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Held;
use serde_json::{json, Value};

static BUILDS: Held<Paced> = Held::new(Paced::new());

/// Locked: the builds go
pub(crate) fn forget(ended: u64) {
    BUILDS.forget(ended);
}

/// What images.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait ImagesExt {
    fn image_builds(&self) -> Result<Value, String>;
    fn with_builds(&self, answer: Value) -> Value;
}

impl ImagesExt for Device {
    fn image_builds(&self) -> Result<Value, String> {
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let now = commonty_app_device::device::now();
        let sitting = self.this_sitting().ok_or("locked")?;
        // never asked with BUILDS held: a lock takes it, and does not wait on
        // the controller
        let out = paced_list(&BUILDS, || sitting.stands(), &me, now, || {
            let control = Control::from_fleet()?;
            let key = self.with_client(|c| Ok(c.device_key()))?;
            let answer = control.call(&|m| key.sign(m), &hex::encode(key.public()), "image-builds", "null".into())?;
            serde_json::from_str(&answer).map_err(|e| e.to_string())
        });
        if !sitting.now() {
            return Err("locked".into());
        }
        out.map(|(builds, _)| builds)
    }

    /// A library answer (`{images: [...]}`) with each image's builds
    /// beside it; as it was when the controller does not answer
    fn with_builds(&self, mut answer: Value) -> Value {
        if let Ok(b) = self.image_builds() {
            attach(&mut answer, &b);
        }
        answer
    }
}

/// `builds`: the member's own boxes' word, each with its use; `ready`: how
/// many boxes have the image ready, for any use
pub fn attach(answer: &mut Value, builds: &Value) {
    let Some(images) = answer.get_mut("images").and_then(Value::as_array_mut) else { return };
    for img in images {
        let Some(id) = img.get("id").and_then(Value::as_str).map(String::from) else { continue };
        let mine: Vec<&Value> = builds["images"].as_array().into_iter().flatten().filter(|b| b["image"] == id.as_str()).collect();
        let rows: Vec<Value> = mine
            .iter()
            .flat_map(|b| {
                let use_ = b["use"].clone();
                b["boxes"].as_array().cloned().unwrap_or_default().into_iter().map(move |x| {
                    json!({ "box": x["box"], "use": use_, "state": x["state"], "reason": x["reason"], "at": x["at"] })
                })
            })
            .collect();
        img["builds"] = Value::Array(rows);
        img["ready"] = json!(mine.iter().filter_map(|b| b["ready"].as_u64()).max().unwrap_or(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_go_beside_their_image() {
        let mut a = json!({ "images": [{ "id": "commonty/nixos" }, { "id": "alice/dev" }] });
        let b = json!({ "images": [
            { "image": "commonty/nixos", "use": "ci", "ready": 3, "boxes": [{ "box": "home1", "state": "ready", "reason": "", "at": 1 }] },
            { "image": "commonty/nixos", "use": "computers", "ready": 2, "boxes": [{ "box": "home1", "state": "building", "reason": "", "at": 2 }] },
        ] });
        attach(&mut a, &b);
        assert_eq!(a["images"][0]["builds"].as_array().unwrap().len(), 2);
        assert_eq!(a["images"][0]["builds"][1]["state"], "building");
        assert_eq!(a["images"][0]["ready"], 3);
        assert_eq!(a["images"][1]["builds"], json!([]));
        assert_eq!(a["images"][1]["ready"], 0);
    }
}
