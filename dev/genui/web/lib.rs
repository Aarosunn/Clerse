extern crate self as clerse_theme;

#[path = "../../../crates/clerse-genui/src/build/mod.rs"]
pub mod build;
#[path = "../../../crates/clerse-genui/src/figure.rs"]
pub mod figure;
#[path = "../../../crates/clerse-genui/src/lang.rs"]
pub mod lang;
#[path = "../../../crates/clerse-genui/src/layered.rs"]
pub mod layered;
#[path = "../../../crates/clerse-genui/src/motion.rs"]
pub mod motion;
#[path = "../../../crates/clerse-genui/src/node.rs"]
pub mod node;
#[path = "../../../crates/clerse-genui/src/pace.rs"]
pub mod pace;
#[path = "../../../crates/clerse-genui/src/score.rs"]
pub mod score;

pub mod tokens {
    include!(env!("GENUI_TOKENS"));
}

mod page;
