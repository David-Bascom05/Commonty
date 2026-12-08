//! Bytes in JSON as base64 (a third larger) rather than an array of numbers
//! (three to four times larger); an array is still read.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de, Deserializer, Serializer};

pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&STANDARD.encode(bytes))
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    struct V;
    impl<'de> de::Visitor<'de> for V {
        type Value = Vec<u8>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("base64 or an array of bytes")
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Vec<u8>, E> {
            STANDARD.decode(v).map_err(E::custom)
        }
        fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<u8>, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1 << 20));
            while let Some(b) = seq.next_element::<u8>()? {
                out.push(b);
            }
            Ok(out)
        }
    }
    d.deserialize_any(V)
}

#[cfg(test)]
mod tests {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct T {
        #[serde(with = "super")]
        b: Vec<u8>,
    }
    #[test]
    fn base64_out_either_in() {
        let t = T { b: vec![0, 1, 255] };
        let s = serde_json::to_string(&t).unwrap();
        assert_eq!(s, r#"{"b":"AAH/"}"#);
        assert_eq!(serde_json::from_str::<T>(&s).unwrap(), t);
        assert_eq!(serde_json::from_str::<T>(r#"{"b":[0,1,255]}"#).unwrap(), t);
        assert!(serde_json::from_str::<T>(r#"{"b":[256]}"#).is_err());
        assert!(serde_json::from_str::<T>(r#"{"b":"!!"}"#).is_err());
    }
}
