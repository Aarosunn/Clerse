use super::*;

fn said_of(dir: &Path) -> (Vec<String>, Option<String>) {
    let mut said = None;
    let off = switched_off(dir, |why| said = Some(why.to_owned()));
    (off, said)
}

#[test]
fn a_broken_switch_file_is_said() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(said_of(dir.path()), (vec![], None), "no file");
    let file = dir.path().join(SWITCHES);
    for broken in ["", "{", "[]", "{}", "{\"off\": \"tiny\"}", "{\"off\": [1]}"] {
        std::fs::write(&file, broken).unwrap();
        let (off, said) = said_of(dir.path());
        assert_eq!(off, [""; 0], "{broken}");
        let said = said.unwrap_or_else(|| panic!("nothing is said of {broken:?}"));
        assert!(said.contains("every sprig is on") && said.contains(SWITCHES));
    }
    std::fs::write(&file, "{\"off\": [\"tiny\", \"other\"]}").unwrap();
    let off = vec!["tiny".to_owned(), "other".to_owned()];
    assert_eq!(said_of(dir.path()), (off, None));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let (off, said) = said_of(dir.path());
    assert!(off.is_empty() && said.is_some(), "a folder in its place");
}

fn half(name: &'static str, plain: fn(&str) -> Vec<Plain>) -> TextHalf {
    TextHalf {
        about: About { name, version: "1" },
        plain,
        how_to_answer: "",
    }
}

fn each(text: &str, sign: &str, words: &str) -> Vec<Plain> {
    let found = text.match_indices(sign).map(|(at, _)| Plain {
        bytes: at..at + sign.len(),
        words: words.into(),
    });
    found.collect()
}

#[test]
fn the_pieces_of_two_sprigs_are_read_in_the_order_of_the_text() {
    let one = half("one", |text| each(text, "éa", "1"));
    let two = half("two", |text| each(text, "ab", "2"));
    let gone = half("gone", |text| each(text, "x", "3"));
    start([two, gone, one], &["gone".into()]);
    assert_eq!(plain("ab éa éab x ab"), "2 1 1b x 2");
    assert_eq!(plain("nothing"), "nothing");
    assert_eq!(plain(""), "");
    let (words, aside) = set_aside("ab * éa", '*');
    assert_eq!((&*words, aside), ("*  *", vec!["2".into(), "1".into()]));
    assert_eq!(set_aside("* x", '*'), ("* x".into(), vec![]));
}
