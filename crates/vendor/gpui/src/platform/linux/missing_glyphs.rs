//! Which font has a character that the font asked for does not have, found once and remembered.
//!
//! cosmic-text tries every installed font in turn for a word with such a character, shaping the
//! word in each, and remembers the word alone. With a thousand fonts, 200 lines that each hold an
//! escape code, or an icon only one font has, stood still for 20 s. Its own lists of likely fonts
//! come first and are short, so what they have (Chinese, emoji) is left to it.

use collections::HashMap;
use cosmic_text::{
    Attrs, Fallback, Font, FontSystem, PlatformFallback,
    fontdb::{FaceInfo, ID, Stretch, Style, Weight},
    rustybuzz, ttf_parser,
};
use itertools::Itertools as _;
use unicode_script::{Script, UnicodeScript};

/// Where a character comes from that is to be drawn in some font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Has {
    /// The font itself, or one cosmic-text finds soon.
    Soon,
    /// This font, which cosmic-text would find after many others.
    Late(ID),
    /// No font.
    Nowhere,
}

/// Fonts are chosen by how a face looks, not by its name.
type Look = (Weight, Style, Stretch);

/// The first font that has it, for each character of a block of [`BLOCK`].
type Block = Box<[Option<ID>]>;

const BLOCK: u32 = 256;
/// Characters and blocks remembered; past that all are forgotten.
const MOST_CHARS: usize = 8192;
const MOST_BLOCKS: usize = 256;

#[derive(Default)]
pub(super) struct MissingGlyphs {
    chars: HashMap<(ID, char), Has>,
    /// One search through the fonts answers for a whole block: a page of icons is one or two.
    blocks: HashMap<(Look, u32), Block>,
    /// The fonts cosmic-text tries first, by the script of the text.
    likely: HashMap<(Look, Script), Vec<ID>>,
    /// How often all fonts were searched.
    #[cfg(test)]
    pub(super) searches: usize,
}

impl MissingGlyphs {
    /// Who has `c`, which `font` may not have. `beside`: the scripts of the text it stands in.
    pub(super) fn find(
        &mut self,
        c: char,
        beside: &[Script],
        font: &Font,
        fonts: &mut FontSystem,
    ) -> Has {
        if c == '\t' || has(font, c) {
            return Has::Soon;
        }
        // A sign of no script is in the font of those beside it: a full stop after Chinese.
        for &script in beside {
            if self.is_likely(c, script, font, fonts) {
                return Has::Soon;
            }
        }
        let key = (font.id(), c);
        if let Some(found) = self.chars.get(&key) {
            return *found;
        }
        let found = self.search(c, font, fonts);
        if self.chars.len() >= MOST_CHARS {
            self.chars.clear();
        }
        self.chars.insert(key, found);
        found
    }

    fn search(&mut self, c: char, font: &Font, fonts: &mut FontSystem) -> Has {
        // Not in its table, but it can do without: a joiner, or a letter made of two.
        if shapes(font, c) {
            return Has::Soon;
        }
        if self.is_likely(c, c.script(), font, fonts) {
            return Has::Soon;
        }
        let Some(look) = look_of(font, fonts) else {
            return Has::Soon;
        };
        let (block, at) = (c as u32 / BLOCK, (c as u32 % BLOCK) as usize);
        if self.blocks.len() >= MOST_BLOCKS {
            self.blocks.clear();
        }
        let found = self.blocks.entry((look, block)).or_insert_with(|| {
            #[cfg(test)]
            {
                self.searches += 1;
            }
            search_all(look, block, fonts)
        });
        found[at].map_or(Has::Nowhere, Has::Late)
    }

    /// Whether a font has `c` that cosmic-text tries early for text of this script.
    fn is_likely(&mut self, c: char, script: Script, font: &Font, fonts: &mut FontSystem) -> bool {
        let Some(look) = look_of(font, fonts) else {
            return false;
        };
        let likely = (self.likely.entry((look, script)))
            .or_insert_with(|| likely_fonts(look, script, fonts));
        (likely.iter()).any(|id| fonts.get_font(*id).is_some_and(|font| has(&font, c)))
    }
}

/// The scripts in `text` that have fonts of their own.
pub(super) fn scripts_of(text: &str) -> Vec<Script> {
    (text.chars().filter(|c| !c.is_ascii()).map(|c| c.script()))
        .filter(|s| !matches!(s, Script::Common | Script::Inherited | Script::Latin))
        .unique()
        .collect()
}

fn look_of(font: &Font, fonts: &FontSystem) -> Option<Look> {
    let face = fonts.db().face(font.id())?;
    Some((face.weight, face.style, face.stretch))
}

fn has(font: &Font, c: char) -> bool {
    font.rustybuzz().glyph_index(c).is_some()
}

fn shapes(font: &Font, c: char) -> bool {
    let mut text = rustybuzz::UnicodeBuffer::new();
    text.push_str(c.encode_utf8(&mut [0; 4]));
    text.guess_segment_properties();
    let shaped = rustybuzz::shape(font.rustybuzz(), &[], text);
    shaped.glyph_infos().iter().all(|glyph| glyph.glyph_id != 0)
}

/// The faces cosmic-text may use for a look (`FontSystem::get_font_matches`).
fn matching(look: Look, fonts: &FontSystem) -> impl Iterator<Item = &FaceInfo> {
    let (weight, style, stretch) = look;
    let wanted = Attrs::new().weight(weight).style(style).stretch(stretch);
    (fonts.db().faces()).filter(move |face| wanted.matches(face))
}

fn is_one_of(face: &FaceInfo, families: &[&str]) -> bool {
    (face.families.iter()).any(|(name, _)| families.contains(&name.as_str()))
}

fn likely_fonts(look: Look, script: Script, fonts: &FontSystem) -> Vec<ID> {
    let of_script = PlatformFallback.script_fallback(script, fonts.locale());
    let common = PlatformFallback.common_fallback();
    matching(look, fonts)
        .filter(|face| face.weight == look.0)
        .filter(|face| is_one_of(face, of_script) || is_one_of(face, common))
        .map(|face| face.id)
        .collect()
}

/// Goes through all fonts in the order cosmic-text has (`FontMatchKey`).
fn search_all(look: Look, block: u32, fonts: &FontSystem) -> Block {
    let forbidden = PlatformFallback.forbidden_fallback();
    let mut order: Vec<_> = matching(look, fonts)
        .filter(|face| !is_one_of(face, forbidden))
        .map(|face| (look.0.0.abs_diff(face.weight.0), face.weight.0, face.id))
        .collect();
    order.sort();
    let mut found: Block = vec![None; BLOCK as usize].into();
    // Read for this alone: a font that is not used is not kept.
    for (.., id) in order {
        fonts.db().with_face_data(id, |data, index| {
            let Ok(face) = ttf_parser::Face::parse(data, index) else {
                return;
            };
            for (at, found) in found.iter_mut().enumerate().filter(|(_, f)| f.is_none()) {
                let c = char::from_u32(block * BLOCK + at as u32);
                if c.is_some_and(|c| face.glyph_index(c).is_some()) {
                    *found = Some(id);
                }
            }
        });
    }
    found
}
