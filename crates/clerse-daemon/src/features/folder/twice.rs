//! JSON in which an object has a key twice. Ours keeps the last one; another reader may keep the first, or
//! put both together.

use std::cell::Cell;
use std::collections::HashSet;
use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};

pub fn has_a_key_twice(json: &[u8]) -> bool {
    let found = Cell::new(false);
    let read = Look(&found).deserialize(&mut serde_json::Deserializer::from_slice(json));
    read.is_ok() && found.get()
}

/// Goes through a value, whatever it is, and keeps nothing of it.
struct Look<'a>(&'a Cell<bool>);

impl<'de> DeserializeSeed<'de> for Look<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, value: D) -> Result<(), D::Error> {
        value.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Look<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any value")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut all: A) -> Result<(), A::Error> {
        let mut keys = HashSet::new();
        while let Some(key) = all.next_key::<String>()? {
            if !keys.insert(key) {
                self.0.set(true);
            }
            all.next_value_seed(Look(self.0))?;
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut all: A) -> Result<(), A::Error> {
        while all.next_element_seed(Look(self.0))?.is_some() {}
        Ok(())
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: Error>(self) -> Result<(), E> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::has_a_key_twice;

    #[test]
    fn a_key_counts_in_its_own_object_alone() {
        for (json, want) in [
            (r#"{"a": 1, "a": 2}"#, true),
            (r#"{"a": 1, "\u0061": 2}"#, true),
            (
                r#"[0, -1, 1.5, null, true, "a", {"b": [{"a": {}, "a": {}}]}]"#,
                true,
            ),
            (r#"{"a": {"a": 1}, "b": [{"a": 1}, {"a": 1}]}"#, false),
            (r#"{"a": 1, "a": 2"#, false), // shown whole anyway
        ] {
            assert_eq!(has_a_key_twice(json.as_bytes()), want, "{json}");
        }
    }
}
