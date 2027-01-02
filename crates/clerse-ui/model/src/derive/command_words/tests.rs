use super::super::command::split;
use super::lines::whole;
use super::*;

fn says_at(text: &str, asked: &str, nth: usize) -> Option<String> {
    let split = split(text);
    let is_asked = |(_, part): &(usize, &Part)| &text[part.at.clone()] == asked;
    let parts = split.parts.iter().enumerate();
    let part = parts.filter(is_asked).nth(nth);
    let (part, _) = part.unwrap_or_else(|| panic!("{asked}"));
    about_each(text, &split).swap_remove(part)
}

fn says(text: &str, asked: &str) -> Option<String> {
    says_at(text, asked, 0)
}

fn check(wanted: &[(&str, &str, &str)]) {
    for (text, asked, line) in wanted {
        assert_eq!(
            says(text, asked).as_deref(),
            Some(*line),
            "{asked} in {text}"
        );
    }
}

fn unknown(wanted: &[(&str, &str)]) {
    for (text, asked) in wanted {
        assert_eq!(says(text, asked), None, "{asked} in {text}");
    }
}

#[test]
fn a_command_is_told() {
    check(&[
        (
            "rm a",
            "rm",
            "Deletes files for good, without a trash folder",
        ),
        (
            "ls; /usr/bin/rm a",
            "/usr/bin/rm",
            "Deletes files for good, without a trash folder",
        ),
        (
            "sudo rm a",
            "rm",
            "Deletes files for good, without a trash folder",
        ),
        ("rustup update", "rustup", "The Rust toolchain installer"),
        (
            "kubectl get pods",
            "kubectl",
            "Controls a Kubernetes cluster",
        ),
    ]);
}

#[test]
fn a_flag_means_what_its_command_says() {
    check(&[
        (
            "tail -n 5 a",
            "-n",
            "How many lines to show; +5 means from line 5 on",
        ),
        (
            "sed -n 5p a",
            "-n",
            "Prints only what the script tells it to",
        ),
        (
            "cat a | tail -n 5",
            "-n",
            "How many lines to show; +5 means from line 5 on",
        ),
        ("sort --key=2 a", "--key=2", "Which column to sort by"),
        (
            "find . -name '*.rs'",
            "-name",
            "The file name matches this pattern",
        ),
        ("ssh -p 22 host", "-p", "The port to connect to"),
        ("cd -", "-", "Goes back to the folder before"),
    ]);
}

#[test]
fn a_subcommand_has_flags_of_its_own() {
    check(&[
        (
            "git commit -m x",
            "commit",
            "Saves the staged changes in the history",
        ),
        (
            "git commit -m x",
            "-m",
            "Use the given message as the commit message",
        ),
        (
            "git branch -m x",
            "-m",
            "Move/rename a branch and its reflog",
        ),
        (
            "docker compose up -d",
            "-d",
            "Detached mode: Run containers in the background",
        ),
        (
            "npm i -D x",
            "-D",
            "Package will appear in your `devDependencies`",
        ),
        (
            "apt list --installed",
            "--installed",
            "Only those that are installed",
        ),
    ]);
}

#[test]
fn flags_in_one_are_told_one_by_one() {
    let unpack = "-x: Unpacks the archive · -z: Packed with gzip (.gz) · -f: The archive file";
    check(&[
        ("tar -xzf a.tgz", "-xzf", unpack),
        ("tar xzf a.tgz", "xzf", &unpack.replace('-', "")),
        (
            "comm -12 a b",
            "-12",
            "-1: Leaves out lines only in the first file · -2: Leaves out lines only in the second file",
        ),
        (
            "ssh -vvv host",
            "-vvv",
            "Tells what it does; more v, more detail",
        ),
        (
            "git commit -vam x",
            "-vam",
            "-v: Show unified diff of all file changes · -a: Stage all modified and deleted paths · -m: Use the given message as the commit message",
        ),
        (
            "rsync -avz a b",
            "-avz",
            "-a: Archive mode; equals -rlptgoD (no -H,-A,-X) · -v: Increase verbosity · -z: Compress file data during the transfer",
        ),
        (
            "git clean -fdq",
            "-fdq",
            "-f: Really deletes; without it git usually refuses · -d: Deletes such folders too · -q: Be quiet, only report errors, but not the files that are successfully removed",
        ),
        (
            "docker run -itd x",
            "-itd",
            "-i: Keep STDIN open even if not attached · -t: Allocate a pseudo-TTY · -d: Run container in background and print container ID",
        ),
        (
            "set -euo pipefail",
            "-euo",
            "-e: Ends the script when a command fails · -u: Takes a variable that is not set as a fault · -o: Switches on this option; pipefail: a pipe fails if one part of it does",
        ),
    ]);
}

#[test]
fn what_is_attached_to_a_flag_is_its_value() {
    check(&[
        ("sort -k2,2 a", "-k2,2", "Which column to sort by"),
        (
            "sort -rk2 a",
            "-rk2",
            "-r: Turns the order around · -k: Which column to sort by",
        ),
        (
            "sed -i.bak s/a/b/ a",
            "-i.bak",
            "Changes the file itself; an ending such as .bak keeps the old one",
        ),
        ("curl -XPOST a", "-XPOST", "Specify request command to use"),
        ("make -j8", "-j8", "How many steps to run at the same time"),
        ("head -20 a", "-20", "Shows this many lines"),
        ("git log -n5", "-n5", "How many commits to show"),
        ("git log -5 --oneline", "-5", "Shows this many commits"),
    ]);
}

#[test]
fn what_nobody_knows_stays_unsaid() {
    unknown(&[
        ("frobnicate -l", "frobnicate"),
        ("frobnicate -l", "-l"),
        ("./install -m 5", "./install"),
        ("./install -m 5", "-m"),
        ("rm --frobnicate a", "--frobnicate"),
        ("rm -rq a", "-rq"),
        ("rm -5 a", "-5"),
        ("rm - a", "-"),
        ("npm install -gD a", "-gD"),
        ("rm a", "a"),
        ("tar a.tgz", "a.tgz"),
        ("tar -cf x.tar x", "x"),
        ("make if=1", "if=1"),
        ("git lg -p", "lg"),
        ("git lg -p", "-p"),
        ("git commit --paginate", "--paginate"),
        ("rm '-r' > a # b", "'-r'"),
        ("rm '-r' > a # b", "> a"),
        ("rm '-r' > a # b", "# b"),
        ("if true; then ls; fi", "if"),
    ]);
}

#[test]
fn the_value_of_a_flag_is_no_flag_and_no_subcommand() {
    unknown(&[
        ("grep -e -v a", "-v"),
        ("kubectl -n logs get pods -o wide", "logs"),
        ("find . -mtime -5 -print", "-5"),
    ]);
    check(&[
        (
            "kubectl -n logs get pods -o wide",
            "get",
            "Display one or many resources",
        ),
        (
            "git -C log commit -m x",
            "commit",
            "Saves the staged changes in the history",
        ),
        ("grep -e a -v b", "-v", "Shows the lines that do not match"),
        (
            "sed -i -n p a",
            "-n",
            "Prints only what the script tells it to",
        ),
        (
            "grep --regexp=a -v b",
            "-v",
            "Shows the lines that do not match",
        ),
        (
            "cargo +nightly build",
            "build",
            "Compile a local package and all of its dependencies",
        ),
    ]);
}

#[test]
fn the_words_of_another_program_are_left_alone() {
    unknown(&[
        ("docker run -it --name a -p80:80 img ls -l", "-l"),
        ("docker compose exec -T web ls -u", "-u"),
        ("ssh -p 22 host ls -l", "-l"),
        ("python3 -m pytest -v", "-v"),
        ("npx -y tsc -p .", "-p"),
        ("find . -exec grep -L a {} + -print", "-L"),
        ("grep -- -v a", "-v"),
        ("echo a -n", "-n"),
    ]);
    check(&[
        (
            "docker run -it --name a -p80:80 img ls -l",
            "-p80:80",
            "Publish a container's port(s) to the host",
        ),
        (
            "find . -exec grep -L a {} + -print",
            "-print",
            "Writes the path of each file found",
        ),
        (
            "find . -exec grep -L a {} \\; -print",
            "-print",
            "Writes the path of each file found",
        ),
        (
            "python3 -m pytest -v",
            "-m",
            "Search sys.path for the named module and execute its contents as the __main__ module",
        ),
        ("sudo -u me ls -u", "-u", "Runs it as this user"),
        (
            "xargs -n 1 grep -n a",
            "-n",
            "How many names each command gets at most",
        ),
    ]);
    let line = says_at("xargs -n 1 grep -n a", "-n", 1);
    assert_eq!(line.as_deref(), Some("Writes the line number in front"));
}

#[test]
fn some_flags_of_a_command_hold_for_its_subcommands() {
    check(&[
        (
            "kubectl get pods -n a",
            "-n",
            "If present, the namespace scope for this CLI request",
        ),
        (
            "apt-get install -y a",
            "-y",
            "Answers every question with yes",
        ),
    ]);
}

#[test]
fn words_without_a_dash_can_be_known() {
    check(&[
        ("dd if=a of=b", "if=a", "Reads from this file or device"),
        (
            "ps aux",
            "aux",
            "a: Also those of other users, if they have a terminal · u: With user, processor and memory · x: Also those without a terminal",
        ),
        (
            "ps -aux",
            "-aux",
            "Shows all processes, with user, processor and memory",
        ),
    ]);
}

#[test]
fn our_own_list_is_well_formed() {
    let mut depth = 0;
    let mut names_at: Vec<Vec<&str>> = vec![vec![]];
    for line in whole::own_text().lines() {
        let text = line.trim_start_matches(' ');
        let deep = line.len() - text.len();
        assert!(deep <= depth + 1, "too deep: {line}");
        depth = deep;
        names_at.truncate(depth + 1);
        names_at.resize(depth + 1, vec![]);
        let (names, says) = text.split_once(": ").expect(line);
        assert!(
            !says.is_empty() && says == says.trim() && !says.ends_with('.'),
            "{line}"
        );
        for name in names.split(' ') {
            let name = name.trim_start_matches('+').trim_end_matches(['=', '~']);
            assert!(
                !name.is_empty() && !names_at[depth].contains(&name),
                "twice: {line}"
            );
            names_at[depth].push(name);
        }
        names_at.push(vec![]);
    }
}

#[test]
fn each_command_of_fig_unpacks_to_its_own_words() {
    let mut commands = 0;
    for name in whole::names_of_fig() {
        let text = lines::unpack_fig(name).unwrap();
        let mut lines = Lines::of(&text).each();
        assert_eq!(lines.next().map(Line::name), Some(name));
        assert!(lines.next().is_none(), "{name}");
        commands += 1;
    }
    assert_eq!(commands, 599);
}
