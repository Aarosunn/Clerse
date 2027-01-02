use super::*;
use clerse_protocol::Hex32;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

pub(crate) const NO_NAMES: [&str; 22] = [
    "",
    "-",
    "-oProxyCommand=touch made",
    "--",
    "@far",
    "far@",
    "me@-oProxyCommand=touch made",
    ".far",
    ":22",
    "far away",
    " far",
    "far\n",
    "far\nHost *",
    "far\0",
    "\"far\"",
    "'far'",
    "far;touch made",
    "$(touch made)",
    "`touch made`",
    "%h",
    "far/../..",
    "f\u{e4}r",
];

fn id(digit: &str) -> MachineId {
    MachineId(Hex32::try_from(digit.repeat(32)).unwrap())
}

fn list(text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("machines.json");
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

#[test]
fn a_name_for_ssh_is_never_an_option_or_more_than_one_word() {
    for name in NO_NAMES {
        assert!(check_ssh_name(name).is_err(), "{name:?}");
    }
    assert!(check_ssh_name(&"a".repeat(256)).is_err());
    let longest = "a".repeat(255);
    for name in [
        "far",
        "me@far",
        "_x",
        "7",
        "a-b_c.d",
        "me@[fe80::1]",
        "[::1]",
        &longest,
    ] {
        assert_eq!(check_ssh_name(name), Ok(()), "{name:?}");
    }
}

#[test]
fn the_id_of_a_machine_is_noted_and_all_else_in_the_list_stays() {
    let before = json!({"version": 1, "later": [1], "machines": [
        {"name": "Server", "ssh": "myserver", "color": "blue"},
        {"name": "Other", "ssh": "me@other"}]});
    let (dir, path) = list(&before.to_string());
    assert_eq!(named(&path, "Server").unwrap().ssh, "myserver");
    assert_eq!(met(&path, "Server", &id("a")), Ok(()));
    let mut after = before;
    after["machines"][0]["id"] = json!("a".repeat(32));
    let now = || -> Value { serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap() };
    assert_eq!(now(), after);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let twice = met(&path, "Other", &id("a")).unwrap_err();
    assert_eq!(twice, "That is Server already.");
    assert_eq!(now(), after);
    assert_eq!(met(&path, "Server", &id("b")), Ok(()), "it was set up anew");
    assert_eq!(named(&path, "Server").unwrap().id, Some(id("b")));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_list_that_cannot_be_used_is_said_and_left_as_it_is() {
    let machines = |names: &[String]| {
        let all: Vec<_> = (names.iter())
            .map(|name| json!({"name": name, "ssh": "far"}))
            .collect();
        json!({"version": 1, "machines": all}).to_string()
    };
    let many: Vec<_> = (0..33).map(|n| format!("m{n}")).collect();
    for (text, why) in [
        ("{not json".to_owned(), "can't be used"),
        (
            json!({"version": 2, "machines": []}).to_string(),
            "version is 2",
        ),
        (machines(&many), "more than 32"),
        (machines(&["a".into(), "a".into()]), "two machines"),
        (machines(&["a\u{1b}[2J".into()]), "is no name"),
        (machines(&["b".into()]), "has no machine \"a\""),
    ] {
        let (_dir, path) = list(&text);
        let said = named(&path, "a").unwrap_err();
        assert!(said.contains(why), "{said}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
    assert!(named(Path::new("/nowhere/machines.json"), "a").is_err());
}
