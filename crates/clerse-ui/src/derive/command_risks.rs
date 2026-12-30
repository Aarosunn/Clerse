mod paths;
#[cfg(test)]
mod tests;
mod words;

use super::command::{
    OperatorKind, Part, PartKind, SHELLS, Split, as_read_by_the_shell, gives_text, name_of, split,
};
use super::command_words::{FIND_GOES_ON, FIND_STARTS_A_PROGRAM};
use clerse_theme::components::Risk;
use paths::Folder;
pub(super) use paths::Place;
use std::collections::HashMap;
use std::ops::Range;
use words::Words;

const DOWNLOADERS: [&str; 2] = ["curl", "wget"];

pub(super) fn risk_of_each_step(text: &str, split: &Split, place: &Place) -> Vec<Option<Risk>> {
    risks_from(text, split, place, &place.folder(), Finds::Read)
}

#[derive(Clone, Copy, PartialEq)]
enum Finds {
    Read,
    LeftToTheOuterOne,
}

fn risks_from(
    text: &str,
    split: &Split,
    place: &Place,
    folder: &Folder,
    finds: Finds,
) -> Vec<Option<Risk>> {
    let mut parts = vec![vec![]; split.steps.len()];
    for (at, part) in split.parts.iter().enumerate() {
        parts[part.step].push((at, part));
    }
    let mut downloads: Vec<usize> = (split.parts.iter())
        .filter(|p| p.kind == PartKind::Command && is_downloader(&text[p.at.clone()]))
        .map(|p| p.at.start)
        .collect();
    downloads.sort_unstable();
    let mut runs: HashMap<Option<usize>, Run> = HashMap::new();
    let mut folders: Vec<Folder> = vec![];
    let mut all = vec![];
    for (step, parts) in split.steps.iter().zip(&parts) {
        let start = parts.first().map_or(text.len(), |(_, p)| p.at.start);
        let run = runs.entry(step.inside_step).or_insert_with(|| {
            let (folder, read_to) = match step.inside_step {
                Some(outer) => (&folders[outer], start),
                None => (folder, 0),
            };
            Run {
                folder: folder.clone(),
                outside_group: vec![],
                read_to,
                brings_download: false,
            }
        });
        run.enter_groups(text.get(run.read_to..start).unwrap_or(""));
        run.read_to = parts
            .iter()
            .fold(run.read_to, |to, (_, p)| to.max(p.at.end));
        let is_piped = (step.led_by.as_ref()).is_some_and(|o| o.kind == OperatorKind::Pipe);
        run.brings_download &= is_piped;
        let reader = StepReader {
            text,
            parts,
            place,
            folder: &run.folder,
            finds,
            downloads: &downloads,
            takes_download: run.brings_download,
            cant_tell: step.cant_tell,
        };
        all.push(reader.risk());
        let goes_to = reader.goes_to();
        run.brings_download |= reader
            .commands()
            .any(|(_, p)| is_downloader(reader.word(p)));
        folders.push(run.folder.clone());
        if let Some(goes_to) = goes_to {
            run.folder = goes_to;
        }
    }
    all
}

fn is_downloader(command: &str) -> bool {
    name_of(command).is_some_and(|name| DOWNLOADERS.contains(&&*name))
}

struct Run {
    folder: Folder,
    outside_group: Vec<Folder>,
    read_to: usize,
    brings_download: bool,
}

impl Run {
    fn enter_groups(&mut self, between_steps: &str) {
        for sign in between_steps.chars() {
            if sign == '(' {
                self.outside_group.push(self.folder.clone());
            } else if sign == ')'
                && let Some(folder) = self.outside_group.pop()
            {
                self.folder = folder;
            }
        }
    }
}

struct StepReader<'a> {
    text: &'a str,
    parts: &'a [(usize, &'a Part)],
    place: &'a Place,
    folder: &'a Folder,
    finds: Finds,
    downloads: &'a [usize],
    takes_download: bool,
    cant_tell: bool,
}

impl<'a> StepReader<'a> {
    fn word(&self, part: &Part) -> &'a str {
        &self.text[part.at.clone()]
    }

    fn commands(&self) -> impl DoubleEndedIterator<Item = (usize, &'a Part)> {
        let parts = self.parts.iter().copied();
        parts.filter(|(_, p)| p.kind == PartKind::Command)
    }

    fn words_of(&self, command: usize) -> Vec<&'a Part> {
        use PartKind::{Argument, Flag, Quoted, Variable};
        let parts = self.parts.iter().map(|(_, part)| *part);
        let words = parts.filter(|p| matches!(p.kind, Argument | Flag | Quoted | Variable));
        words.filter(|p| p.of_command == Some(command)).collect()
    }

    fn downloads_in(&self, at: &Range<usize>) -> bool {
        let next = self.downloads.partition_point(|start| *start < at.start);
        self.downloads
            .get(next)
            .is_some_and(|start| *start < at.end)
    }

    fn goes_to(&self) -> Option<Folder> {
        let (at, command) = self.commands().next_back()?;
        let name = name_of(self.word(command))?;
        let words = self.words_of(at);
        let words = Words::of(words.iter().map(|p| self.word(p)), "");
        match (&*name, words.operands.first()) {
            ("cd", None) => Some(self.place.home()),
            ("cd" | "pushd", Some(to)) if *to != "-" => Some(self.place.path(self.folder, to)),
            ("cd" | "pushd" | "popd", _) => Some(None),
            _ => None,
        }
    }

    fn risk(&self) -> Option<Risk> {
        let last = self.commands().next_back().map(|(at, _)| at);
        let of_commands = (self.commands()).filter_map(|(at, part)| {
            self.risk_of_command(part, &self.words_of(at), last > Some(at))
        });
        let written = self.parts.iter().filter_map(|(_, p)| match &p.kind {
            PartKind::Redirection { file: Some(file) }
                if self.text[p.at.start..file.start].contains('>') =>
            {
                Some(&self.text[file.clone()])
            }
            _ => None,
        });
        of_commands.chain(self.writes_outside(written)).max()
    }

    fn writes_outside(&self, files: impl IntoIterator<Item = &'a str>) -> Option<Risk> {
        let mut files = files.into_iter();
        let is_outside = files.any(|file| self.place.is_outside(self.folder, file));
        is_outside.then_some(Risk::WritesOutside)
    }

    fn risk_of_command(&self, command: &Part, parts: &[&Part], starts_other: bool) -> Option<Risk> {
        let name = name_of(self.word(command))?;
        let words: Vec<&str> = parts.iter().map(|p| self.word(p)).collect();
        if matches!(words[..], ["--help" | "--version"]) {
            return None;
        }
        match &*name {
            "rm" | "rmdir" | "shred" | "unlink" => Some(Risk::DeletesFiles),
            "find" if self.finds == Finds::Read => self.risk_of_find(parts),
            "git" => words::git_deletes(&words).then_some(Risk::DeletesFiles),
            "sudo" | "doas" => {
                let runs = starts_other || self.cant_tell;
                words::sudo_is_root(&name, &words, runs).then_some(Risk::RunsAsRoot)
            }
            "su" => words::su_is_root(&words).then_some(Risk::RunsAsRoot),
            "eval" if parts.iter().any(|p| self.downloads_in(&p.at)) => Some(Risk::RunsDownload),
            "eval" => Some(Risk::RunsBuiltText),
            "." | "source" => (parts.first().is_some_and(|p| self.downloads_in(&p.at)))
                .then_some(Risk::RunsDownload),
            shell if SHELLS.contains(&shell) => (self.cant_tell
                && self.shell_runs_download(shell, parts))
            .then_some(Risk::RunsDownload),
            _ => {
                let deletes = words::rsync_deletes(&name, &words).then_some(Risk::DeletesFiles);
                deletes.or_else(|| self.writes_outside(words::written_by(&name, &words)))
            }
        }
    }

    fn shell_runs_download(&self, shell: &str, parts: &[&Part]) -> bool {
        let is_flag = |p: &&&Part| self.word(p).starts_with(['-', '+']);
        let has = |letter: char| {
            let short = |p: &&&Part| is_flag(p) && !self.word(p).starts_with("--");
            (parts.iter()).position(|p| short(&p) && self.word(p).contains(letter))
        };
        let is_given_text = parts.iter().any(|p| gives_text(shell, self.word(p)));
        let script = match (has('c'), has('s')) {
            _ if is_given_text => parts.iter().find(|p| !is_flag(p)),
            (Some(at), _) => parts[at..].iter().find(|p| !is_flag(p)),
            (None, Some(_)) => None,
            (None, None) => {
                (parts.iter()).find(|p| !is_flag(p) && as_read_by_the_shell(self.word(p)).is_none())
            }
        };
        match script {
            Some(script) => self.downloads_in(&script.at),
            None => self.takes_download || self.input_is_download(),
        }
    }

    fn input_is_download(&self) -> bool {
        let is_input = |p: &Part| matches!(p.kind, PartKind::Redirection { .. });
        (self.parts.iter()).any(|(_, p)| is_input(p) && self.downloads_in(&p.at))
    }

    fn risk_of_find(&self, parts: &[&Part]) -> Option<Risk> {
        let word = |part: &Part| self.word(part);
        let mut worst = (parts.iter().any(|p| word(p) == "-delete")).then_some(Risk::DeletesFiles);
        let starts = |p: &Part| FIND_STARTS_A_PROGRAM.contains(&word(p));
        for (i, _) in parts.iter().enumerate().filter(|(_, p)| starts(p)) {
            let rest = &parts[i + 1..];
            let ends = |p: &&Part| starts(p) || FIND_GOES_ON.contains(&word(p));
            let program = &rest[..rest.iter().position(ends).unwrap_or(rest.len())];
            let ([first, ..], [.., last]) = (program, program) else {
                continue;
            };
            let text = &self.text[first.at.start..last.at.end];
            let split = split(text);
            let finds = Finds::LeftToTheOuterOne;
            let of_program = risks_from(text, &split, self.place, self.folder, finds);
            worst = worst.max(of_program.into_iter().max().flatten());
        }
        worst
    }
}
