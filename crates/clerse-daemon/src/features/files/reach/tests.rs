use super::*;
use std::os::unix::fs::symlink;

fn below_it(folder: &Path, rest: &str) -> Allowed {
    below([folder.to_owned()], &folder.join(rest)).unwrap()
}

#[test]
fn the_keys_in_a_home_folder_are_refused_by_every_way() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    for folder in [".ssh", ".gnupg"] {
        std::fs::create_dir(home.join(folder)).unwrap();
        std::fs::write(home.join(folder).join("x"), "x").unwrap();
    }
    std::fs::write(home.join("a"), "a").unwrap();
    symlink(".ssh/x", home.join("link")).unwrap();
    let never = keys_in(&home);
    for path in [
        ".ssh/x",
        ".gnupg/x",
        "link",
        ".ssh/../.gnupg/x",
        ".ssh/../a",
    ] {
        let found = below_it(&home, path).find(&never).map(|found| found.path);
        assert!(matches!(found, Err(NoFile::Refused)), "{path}: {found:?}");
    }
    assert!(below_it(&home.join(".ssh"), "x").find(&never).is_err());
    let found = below_it(&home, "a").find(&never).map(|found| found.path);
    assert_eq!(found.unwrap(), home.join("a"));
    std::fs::rename(home.join(".ssh"), home.join("moved")).unwrap();
    symlink("moved", home.join(".ssh")).unwrap();
    assert!(below_it(&home, "moved/x").find(&never).is_err());
}

#[test]
fn what_was_found_stays_what_is_opened_when_its_folder_is_exchanged() {
    use std::io::Read;
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    for folder in ["sub", "out"] {
        std::fs::create_dir(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("a"), folder).unwrap();
    }
    let found = below_it(&root, "sub/a").find(&[]).map_err(|_| "not found");
    let found = found.unwrap();
    std::fs::rename(root.join("sub"), root.join("was")).unwrap();
    symlink("out", root.join("sub")).unwrap();
    let mut text = String::new();
    let mut file = found.open(OFlags::RDONLY).unwrap();
    file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "sub");
    std::fs::remove_file(root.join("was/a")).unwrap();
    symlink("../out/a", root.join("was/a")).unwrap();
    assert!(matches!(found.open(OFlags::RDONLY), Err(NoFile::Refused)));
}

#[test]
fn an_allowed_folder_that_became_a_link_is_not_opened() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("out")).unwrap();
    std::fs::write(root.join("out/a"), "").unwrap();
    symlink("out", root.join("project")).unwrap();
    let found = below_it(&root.join("project"), "a").find(&[]);
    assert!(matches!(found, Err(NoFile::Refused)));
    assert!(below_it(&root.join("out"), "a").find(&[]).is_ok());
}
