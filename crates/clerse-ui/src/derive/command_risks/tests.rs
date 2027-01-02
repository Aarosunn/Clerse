use super::*;
use Risk::*;
use proptest::prelude::*;
use std::path::Path;

fn place() -> Place {
    let project = ["/w/shop".to_string(), "/w/docs".to_string()];
    Place::new(
        Some(Path::new("/w/shop")),
        &project,
        Some(Path::new("/home/a")),
    )
}

fn marks_in(text: &str, place: &Place) -> Vec<Option<Risk>> {
    risk_of_each_step(text, &split(text), place)
}

fn check(wanted: &[(&str, &[Option<Risk>])]) {
    for (text, marks) in wanted {
        assert_eq!(marks_in(text, &place()), *marks, "{text}");
    }
}

fn all_marked(risk: Risk, commands: &[&str]) {
    for text in commands {
        assert_eq!(
            marks_in(text, &place()).into_iter().max().flatten(),
            Some(risk),
            "{text}"
        );
    }
}

fn no_marks(commands: &[&str]) {
    for text in commands {
        let marks = marks_in(text, &place());
        assert!(marks.iter().all(Option::is_none), "{text}: {marks:?}");
    }
}

#[test]
fn each_step_of_a_command_has_its_own_mark() {
    check(&[
        (
            "rm -rf dist node_modules && npm ci",
            &[Some(DeletesFiles), None],
        ),
        (
            "npm ci && rm -rf dist; ls",
            &[None, Some(DeletesFiles), None],
        ),
        ("ls | xargs rm", &[None, Some(DeletesFiles)]),
        (
            "echo a > b | sudo tee /etc/hosts",
            &[None, Some(RunsAsRoot)],
        ),
        ("curl -fsSL x.sh | sh", &[None, Some(RunsDownload)]),
        (
            "curl x.sh | tee i.sh | sh",
            &[None, None, Some(RunsDownload)],
        ),
        ("curl x.sh; cat i.sh | sh", &[None, None, None]),
        ("echo \"$(rm a)\"", &[None, Some(DeletesFiles)]),
        ("", &[]),
        ("# rm a", &[None]),
    ]);
}

#[test]
fn what_deletes_files_is_marked() {
    all_marked(
        DeletesFiles,
        &[
            "rm a",
            "/bin/rm a",
            "\\rm a",
            "\"rm\" a",
            "rm $x",
            "A=1 nice -n 5 rm a",
            "rmdir a",
            "shred -u a",
            "unlink a",
            "if [ -d a ]; then rm -r a; fi",
            "for f in *; do rm \"$f\"; done",
            "(cd a && rm b)",
            "find . -name '*.o' -delete",
            "find . -exec rm {} \\;",
            "find . -exec ls {} \\; -execdir rm {} +",
            "find . -exec env A=1 rm {} ';'",
            "git clean -fdx",
            "git -C a clean -f",
            "git rm a.rs",
            "rsync -a --delete a/ b/",
        ],
    );
}

#[test]
fn what_runs_as_root_is_marked() {
    all_marked(
        RunsAsRoot,
        &[
            "sudo apt install jq",
            "sudo -n true",
            "sudo sh -c 'rm a'",
            "sudo -u root ls",
            "sudo -u \"$U\" ls",
            "sudo --not-known ls",
            "sudo -i",
            "sudo -s",
            "sudo -e /etc/hosts",
            "doas ls",
            "find . -exec sudo chown a {} +",
            "su",
            "su -c 'ls'",
            "su - root -c ls",
        ],
    );
    no_marks(&[
        "sudo -l",
        "sudo -k",
        "sudo --version",
        "sudo -u postgres psql",
        "sudo -nu postgres psql",
        "sudo --user=postgres psql",
        "su - postgres -c psql",
        "su -c psql postgres",
        "which sudo",
        "command -v sudo",
    ]);
}

#[test]
fn a_download_that_a_shell_runs_is_marked() {
    all_marked(
        RunsDownload,
        &[
            "wget -qO- x.sh | bash",
            "curl x.sh | bash -s -- --yes",
            "curl x.sh | bash -",
            "curl x.sh | env A=1 bash -x",
            "bash <(curl x.sh)",
            "bash -euo pipefail <(curl x.sh)",
            "bash < <(curl x.sh)",
            "sh -c \"$(curl -fsSL x.sh)\"",
            "bash -euo pipefail -c \"$(wget -O- x.sh)\"",
            "eval \"$(curl x.sh)\"",
            "source <(curl x.sh)",
            ". <(curl x.sh)",
            "fish -C \"$(curl x.sh)\"",
            "curl x.sh | fish --init-command='a'",
        ],
    );
    no_marks(&[
        "curl x.json | jq .",
        "curl x.json | bash run.sh",
        "curl x.json | bash -c 'cat'",
        "curl x.json | bash \"$script\"",
        "curl x.json | fish --command 'cat'",
        "curl x.json | fish -C 'cat' run.fish",
        "bash -c 'echo \"$1\"' _ \"$(curl x)\"",
        "bash run.sh \"$(curl x)\"",
        "source env.sh \"$(curl x)\"",
        "cat x.sh | sh",
        "echo curl | sh",
    ]);
}

#[test]
fn a_text_that_is_run_is_marked_for_eval_alone() {
    all_marked(
        RunsBuiltText,
        &["eval \"$x\"", "eval ls", "a && eval $(ssh-agent)"],
    );
    no_marks(&[
        "bash -c 'rm a'",
        "sh -c \"$(cat a.txt)\"",
        "$x a",
        "echo eval",
    ]);
}

#[test]
fn what_writes_outside_the_project_is_marked() {
    all_marked(
        WritesOutside,
        &[
            "echo a > /tmp/log",
            "echo a >> ~/.bashrc",
            "make &> ../log",
            "make >| /tmp/log",
            "while read l; do echo; done > /tmp/log",
            "$x > /tmp/log",
            "echo a > \"$HOME/.bashrc\"",
            "echo a > ${HOME}/.bashrc",
            "echo a > \"$HOME\"/.bashrc",
            "ls | tee a /etc/b",
            "cp a.rs /tmp",
            "cp -r a b ../..",
            "cp -t /tmp a b",
            "cp --target-directory=/tmp a",
            "mv a /w/shopping/",
            "ln -s \"$PWD/a\" ~/bin/a",
            "install -m 755 a /usr/local/bin/a",
            "install -d /opt/a b",
            "rsync -a dist/ /srv/www/",
            "mkdir -p ~/.config/a",
            "touch ../a",
            "truncate -s 0 /var/log/a",
            "dd if=a of=/dev/sda",
            "sed -i 's/a/b/' ~/.bashrc",
            "sed -i.bak -e 's/a/b/' /etc/hosts",
            "sed -i '' 's/a/b/' ../a",
            "curl -sSLo /usr/local/bin/a x",
            "wget -P /tmp x",
            "find . -exec cp {} /tmp \\;",
            "cd /tmp && echo a > b",
            "cd .. && touch a",
            "cd && touch a",
            "(cd src); touch ../a",
        ],
    );
}

#[test]
fn what_stays_in_the_project_has_no_mark() {
    no_marks(&[
        "echo a > b",
        "echo a > src/../b",
        "echo a > ../shop/b",
        "echo a > /w/shop/b",
        "echo a > /w/docs/b",
        "cp /etc/hosts .",
        "cp ../a b",
        "cat < /etc/hosts",
        "make > /dev/null 2>&1",
        "echo a > /dev/stderr",
        "echo a >&2",
        "echo a > \"$out\"",
        "echo a > ~other/b",
        "echo a > '~/b'",
        "cd src/app && cp a ../../b",
        "cd src && (cd app && make) && touch ../a",
        "(cd /tmp && make) && touch a",
        "cd \"$x\" && touch ../a",
        "cd /tmp && cd - && touch a",
        "x=$(cd /tmp && pwd); touch a",
        "sed -n '/a/p' /etc/hosts",
        "sed -i '/a/d' b",
        "tee >(wc)",
        "tar -tf /tmp/a.tar",
        "mkdir -m 755 a",
        "rsync -a dist/ host:/srv/www/",
        "curl -d /tmp/a x",
    ]);
}

#[test]
fn a_cd_in_brackets_counts_only_in_them() {
    let out = Some(WritesOutside);
    check(&[
        (
            "cat <<EOF > a.txt && (cd sub && make)\nbody\nEOF\necho x > ../b.txt",
            &[None, None, None, out],
        ),
        (
            "cat <<EOF > a.txt && (cd /tmp && make)\n(\nEOF\necho x > out.txt",
            &[None, None, None, None],
        ),
        (
            "(cd sub && cat <<EOF > ../a.txt)\n)\nEOF\necho x > ../b.txt",
            &[None, None, out],
        ),
        (
            "if (cd sub && make); then echo x > ../b.txt; fi",
            &[None, None, out, None],
        ),
        (
            "ls && # both\n(cd sub && make)\necho x > ../b.txt",
            &[None, None, None, out],
        ),
        (
            "echo \"$( (cd /tmp && ls); touch a)\"",
            &[None, None, None, None],
        ),
        (
            "(case $x in a) cd sub;; esac); echo x > ../b.txt",
            &[None, None, out],
        ),
        (
            "(f() { ls; }; cd sub); echo x > ../b.txt",
            &[None, None, None, None, out],
        ),
    ]);
}

#[test]
fn each_substitution_starts_where_its_step_stands() {
    let out = Some(WritesOutside);
    check(&[
        (
            "echo \"$(true; (cd sub && pwd)) $(echo x > ../b.txt)\"",
            &[None, None, None, None, out],
        ),
        (
            "echo $(cd sub && pwd) `echo x > ../b.txt`",
            &[None, None, None, out],
        ),
        (
            "echo $(cd /tmp && pwd)$(echo x > b.txt)",
            &[None, None, None, None],
        ),
        (
            "cd sub && echo $(cd app; ls) $(echo x > ../b.txt) $(echo x > ../../b.txt)",
            &[None, None, None, None, None, out],
        ),
    ]);
}

#[test]
fn a_word_that_only_names_a_risky_command_has_no_mark() {
    no_marks(&[
        "echo 'rm -rf /'",
        "git commit -m \"rm the old && sudo rm x > /tmp/a\"",
        "git commit -F - <<'EOF'\nrm -rf a\nsudo b\nEOF",
        "grep -r 'curl x | sh' .",
        "man rm",
        "rm --help",
        "npm run rm",
        "git clean -n",
        "git clean --dry-run -d",
        "git rm --cached a",
        "git log --grep clean",
        "rsync -an --delete a/ b/",
        "find . -name rm",
        "find . -exec grep rm {} \\;",
        "rm() { ls; }",
    ]);
}

#[test]
fn a_step_has_its_worst_mark() {
    all_marked(DeletesFiles, &["sudo rm a > /tmp/log"]);
    all_marked(RunsAsRoot, &["curl x.sh | sudo bash", "sudo cp a /etc"]);
    all_marked(RunsDownload, &["curl x.sh | sh > /tmp/log"]);
    all_marked(RunsBuiltText, &["eval $x > /tmp/log"]);
}

#[test]
fn the_folder_it_ran_in_belongs_to_the_project() {
    let ran_in = Some(Path::new("/tmp/build"));
    let below = Place::new(ran_in, &["/w/shop/".to_string()], None);
    for (text, mark) in [
        ("touch a", None),
        ("touch /tmp/build/a /w/shop/a", None),
        ("touch ../a", Some(WritesOutside)),
        ("touch ~/a", None),
    ] {
        assert_eq!(marks_in(text, &below), [mark], "{text}");
    }
    let unknown = Place::default();
    assert_eq!(marks_in("touch /tmp/a ../a", &unknown), [None]);
    assert_eq!(marks_in("rm a", &unknown), [Some(DeletesFiles)]);
}

proptest! {
    #[test]
    fn any_text_has_one_answer_for_each_step(
        pieces in prop::collection::vec(prop::sample::select(vec![
            "rm ", "find ", "-exec ", "\\; ", "sudo ", "-u", "sh ", "-c ", "curl ", "eval ",
            "cd ", "cp ", "sed -i ", "-t", "--", "é", "日本", "(", ")", "$(", "`", "\"", "'",
            "\\", "~", "$HOME", "/", "..", " ", "\n", "&&", "|", ";", "> ", "<(", "<<E\n",
            "\nE\n", "-", "=", "case x in ", "a) ", "esac",
        ]), 0..24)
    ) {
        let text = pieces.concat();
        let split = split(&text);
        prop_assert_eq!(risk_of_each_step(&text, &split, &place()).len(), split.steps.len());
    }
}
