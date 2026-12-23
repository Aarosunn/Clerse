extern crate self as clerse_theme;

#[path = "../src/build/mod.rs"]
pub mod build;
#[path = "../src/lang.rs"]
pub mod lang;
#[path = "../src/layered.rs"]
pub mod layered;
#[path = "../src/motion.rs"]
pub mod motion;
#[path = "../src/node.rs"]
pub mod node;
#[path = "../src/pace.rs"]
pub mod pace;
#[path = "../src/score.rs"]
pub mod score;

pub mod tokens {
    include!(env!("GENUI_TOKENS"));
}

mod page;
