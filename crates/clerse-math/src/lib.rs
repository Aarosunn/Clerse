//! Math typed inside a text. In an open bracket of a formula every key belongs to the formula, words too,
//! until the bracket is closed or a new line, a backtick or a dollar ends it; the switch gives the text back.

pub mod cursor;
pub mod doc;
pub mod edit;
pub mod flow;
pub mod font;
pub mod latex;
pub mod math;
pub mod node;
pub mod page;
mod piece;
pub mod rules;
pub mod typed;
#[cfg(test)]
mod work;
