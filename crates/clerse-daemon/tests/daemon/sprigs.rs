use crate::harness::Env;
use crate::messages::{last_message, texts_of};
use clerse_sprig::{About, Plain, TextHalf, start};
use serde_json::json;

const HOW: &str = "Answer in the signs of the tiny sprig.";

fn plain(text: &str) -> Vec<Plain> {
    let found = text.match_indices("{{a}}").map(|(at, piece)| Plain {
        bytes: at..at + piece.len(),
        words: "wow! a".into(),
    });
    found.collect()
}

const TINY: TextHalf = TextHalf {
    about: About {
        name: "tiny",
        version: "1",
    },
    plain,
    how_to_answer: HOW,
};

const PROMPT: &str = "please solve \\(x^2\\) and {{a}} and {{b}} \\(y^3\\) now. Then stop";

async fn title_after(env: &Env) -> String {
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    c.turn(root, PROMPT).await;
    let nodes = c.nodes(pid).await;
    let head = nodes.iter().find(|n| n.id == root).unwrap();
    assert_eq!(head.content.text, PROMPT, "the message is as it was typed");
    assert_eq!(texts_of(&last_message(env)).pop().unwrap(), PROMPT);
    head.content.title.clone().unwrap()
}

#[tokio::test]
async fn a_sprig_changes_the_title_not_the_message() {
    start([TINY], &[]);
    let env = Env::new("allow").await;
    let title = title_after(&env).await;
    assert_eq!(title, "Solve x^2 and wow! a and {{b}} y^3 now");
}

#[tokio::test]
async fn a_sprig_switched_off_leaves_the_title_as_typed() {
    start([TINY], &["tiny".into()]);
    let env = Env::new("allow").await;
    let title = title_after(&env).await;
    assert_eq!(title, "Solve x^2 and {{a}} and {{b}} y^3 now");
}

#[tokio::test]
async fn a_branch_is_named_by_the_plain_words_of_a_sprig() {
    start([TINY], &[]);
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let branch = json!({"project_id": pid, "parent_id": reply});
    let branch = c.call("branch.create", branch).await["id"]
        .as_i64()
        .unwrap();
    c.turn(branch, "try {{a}} now").await;
    let nodes = c.nodes(pid).await;
    let head = nodes.iter().find(|n| n.id == branch).unwrap();
    assert_eq!(head.content.title.as_deref(), Some("try wow! a now"));
    assert_eq!(head.content.description.as_deref(), Some("try wow! a now"));
}

async fn told_to_correct(env: &Env) -> String {
    let mut c = env.client().await;
    let (_, root) = c.setup(&env.proj()).await;
    let reply = c.turn(root, "hi").await;
    let ask = json!({"node_id": reply, "prompt": "Correct it.", "formula": {"source": "{{"}});
    let a = c.call("aside.ask", ask).await;
    c.aside_done(a["id"].as_i64().unwrap()).await;
    texts_of(&last_message(env)).concat()
}

#[tokio::test]
async fn a_sprig_says_how_to_answer() {
    start([TINY], &[]);
    let env = Env::with_aside("allow", "aside_A", "").await;
    let told = told_to_correct(&env).await;
    assert!(told.contains(HOW) && !told.contains("KaTeX"), "{told}");
}

#[tokio::test]
async fn without_a_sprig_the_core_says_how_to_answer() {
    start([TINY], &["tiny".into()]);
    let env = Env::with_aside("allow", "aside_A", "").await;
    let told = told_to_correct(&env).await;
    assert!(!told.contains(HOW) && told.contains("KaTeX"), "{told}");
}
