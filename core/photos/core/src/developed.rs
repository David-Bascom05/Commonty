//! What a camera's raw file is shown as (photos.md, Photo types): the picture
//! its camera put inside, until it is edited; from then on its sensor's own
//! light, developed. Read and written here alone, as a field of its own in the
//! entry.
use crate::library::Item;
use serde_json::Value;

const KEY: &str = "developed";

impl Item {
    /// Whether the pictures kept of it are of the developed photo
    pub fn developed(&self) -> bool { self.other.get(KEY) == Some(&Value::Bool(true)) }
    pub fn set_developed(&mut self) { self.other.insert(KEY.into(), Value::Bool(true)); }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_kept_with_the_entry() {
        let mut i = crate::library::item(1, 5);
        assert!(!i.developed());
        i.set_developed();
        let back: super::Item = serde_json::from_str(&serde_json::to_string(&i).unwrap()).unwrap();
        assert!(back.developed());
    }
}
