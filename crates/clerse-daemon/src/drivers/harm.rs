//! What a CLI's lines can go through before we read them, for property tests.

use proptest::prelude::*;
use serde_json::{Value, json};

/// What can happen to a line before we read it.
#[derive(Debug, Clone, Copy)]
pub enum Harm {
    Cut(usize),
    Drop,
    Repeat,
    /// With the next line.
    Swap,
    /// One of its values has another type.
    Retype(usize),
}

pub fn harms() -> impl Strategy<Value = Vec<(usize, Harm)>> {
    let harm = prop_oneof![
        (0..5000_usize).prop_map(Harm::Cut),
        Just(Harm::Drop),
        Just(Harm::Repeat),
        Just(Harm::Swap),
        any::<usize>().prop_map(Harm::Retype),
    ];
    proptest::collection::vec((0..500_usize, harm), 1..12)
}

/// Replaces the `n`-th value in `v`, counted round and round.
fn retype(v: &mut Value, n: usize) {
    fn values(v: &Value) -> usize {
        1 + match v {
            Value::Object(o) => o.values().map(values).sum(),
            Value::Array(a) => a.iter().map(values).sum(),
            _ => 0,
        }
    }
    fn at<'a>(v: &'a mut Value, n: &mut usize) -> Option<&'a mut Value> {
        if *n == 0 {
            return Some(v);
        }
        *n -= 1;
        match v {
            Value::Object(o) => o.values_mut().find_map(|v| at(v, n)),
            Value::Array(a) => a.iter_mut().find_map(|v| at(v, n)),
            _ => None,
        }
    }
    let others = [
        Value::Null,
        json!(u64::MAX),
        json!("x"),
        json!([{}]),
        json!({"a": 1}),
    ];
    let mut place = n % values(v);
    *at(v, &mut place).expect("counted") = others[n % others.len()].clone();
}

/// `lines` after each of `harms`: which line (counted round and round), and what happens to it.
pub fn harmed(mut lines: Vec<String>, harms: &[(usize, Harm)]) -> Vec<String> {
    for (at, harm) in harms {
        if lines.is_empty() {
            break;
        }
        let at = at % lines.len();
        match *harm {
            Harm::Cut(to) => {
                let to = to % (lines[at].len() + 1);
                let to = (0..=to)
                    .rev()
                    .find(|i| lines[at].is_char_boundary(*i))
                    .unwrap();
                lines[at].truncate(to);
            }
            Harm::Drop => drop(lines.remove(at)),
            Harm::Repeat => lines.insert(at, lines[at].clone()),
            Harm::Swap if at + 1 < lines.len() => lines.swap(at, at + 1),
            Harm::Swap => {}
            Harm::Retype(n) => {
                if let Ok(mut v) = serde_json::from_str(&lines[at]) {
                    retype(&mut v, n);
                    lines[at] = v.to_string();
                }
            }
        }
    }
    lines
}
