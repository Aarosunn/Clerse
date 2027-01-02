use std::borrow::Cow;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

pub const SWITCHES: &str = "sprigs.json";

#[derive(Clone, Copy, Debug)]
pub struct About {
    pub name: &'static str,
    pub version: &'static str,
}

impl About {
    pub fn is_on(&self, off: &[String]) -> bool {
        !off.iter().any(|name| name == self.name)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TextHalf {
    pub about: About,
    pub plain: fn(&str) -> Vec<Plain>,
    pub how_to_answer: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plain {
    pub bytes: Range<usize>,
    pub words: String,
}

static ON: OnceLock<Vec<TextHalf>> = OnceLock::new();

pub fn start(bundled: impl IntoIterator<Item = TextHalf>, off: &[String]) {
    let on = bundled.into_iter().filter(|half| half.about.is_on(off));
    let is_first = ON.set(on.collect()).is_ok();
    assert!(
        is_first,
        "the sprigs are started once, where the program starts"
    );
}

fn on() -> &'static [TextHalf] {
    ON.get().map_or(&[], Vec::as_slice)
}

#[derive(serde::Deserialize)]
struct Switches {
    off: Vec<String>,
}

pub fn switched_off(data_dir: &Path, say: impl FnOnce(&str)) -> Vec<String> {
    let file = data_dir.join(SWITCHES);
    let read = match std::fs::read(&file) {
        Err(e) if e.kind() == ErrorKind::NotFound => return vec![],
        Err(e) => Err(e.to_string()),
        Ok(text) => serde_json::from_slice::<Switches>(&text).map_err(|e| e.to_string()),
    };
    read.map_or_else(
        |why| {
            let file = file.display();
            say(&format!(
                "every sprig is on, for {file} cannot be read: {why}"
            ));
            vec![]
        },
        |switches| switches.off,
    )
}

fn pieces(text: &str) -> Vec<Plain> {
    let mut all: Vec<Plain> = on().iter().flat_map(|half| (half.plain)(text)).collect();
    all.sort_by_key(|piece| piece.bytes.start);
    let mut end = 0;
    all.retain(|piece| {
        let is_free = piece.bytes.start >= end;
        if is_free {
            end = piece.bytes.end;
        }
        is_free
    });
    all
}

fn replaced(text: &str, pieces: &[Plain], with: impl Fn(&mut String, &str)) -> String {
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    for piece in pieces {
        out.push_str(&text[at..piece.bytes.start]);
        with(&mut out, &piece.words);
        at = piece.bytes.end;
    }
    out.push_str(&text[at..]);
    out
}

pub fn plain(text: &str) -> Cow<'_, str> {
    let pieces = pieces(text);
    if pieces.is_empty() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(replaced(text, &pieces, String::push_str))
}

pub fn set_aside(text: &str, sign: char) -> (String, Vec<String>) {
    let without_sign = text.replace(sign, "");
    let pieces = pieces(&without_sign);
    if pieces.is_empty() {
        return (text.to_owned(), vec![]);
    }
    let words = replaced(&without_sign, &pieces, |out, _| out.push(sign));
    (words, pieces.into_iter().map(|piece| piece.words).collect())
}

pub fn how_to_answer() -> Option<&'static str> {
    on().first().map(|half| half.how_to_answer)
}

#[cfg(test)]
mod tests;
