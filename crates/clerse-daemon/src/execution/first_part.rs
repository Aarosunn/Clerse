use clerse_protocol::{FilePatch, PatchCut, PatchHunk};

pub(crate) const MAX_SENT_BYTES: usize = 64 * 1024;
const MAX_KEPT_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct Edit {
    pub sent: Vec<FilePatch>,
    pub whole: Option<Vec<FilePatch>>,
}

pub(crate) fn first_part(files: Vec<FilePatch>) -> Edit {
    let sizes: Vec<usize> = files.iter().map(bytes).collect();
    let mut left = MAX_SENT_BYTES;
    let mut fits = |size: &usize| {
        let fits = *size <= left;
        left -= if fits { *size } else { 0 };
        fits
    };
    let fits: Vec<bool> = sizes.iter().map(&mut fits).collect();
    if fits.iter().all(|fits| *fits) {
        return Edit {
            sent: files,
            whole: None,
        };
    }
    let kept = sizes.iter().sum::<usize>() <= MAX_KEPT_BYTES;
    let part = |(file, fits): (&FilePatch, bool)| match fits {
        true => file.clone(),
        false => FilePatch {
            path: file.path.clone(),
            change: file.change,
            hunks: first_lines(&file.hunks, &mut left),
            cut: Some(PatchCut::FirstPart {
                size: file.whole_size(),
                kept,
            }),
        },
    };
    Edit {
        sent: files.iter().zip(fits).map(part).collect(),
        whole: kept.then_some(files),
    }
}

pub(super) fn rest_is_lost(files: &mut [FilePatch]) {
    for file in files {
        if let Some(PatchCut::FirstPart { kept, .. }) = &mut file.cut {
            *kept = false;
        }
    }
}

fn bytes(file: &FilePatch) -> usize {
    let lines = file.hunks.iter().flat_map(|h| &h.lines);
    lines.map(String::len).sum()
}

fn first_lines(hunks: &[PatchHunk], left: &mut usize) -> Vec<PatchHunk> {
    let mut out = vec![];
    for hunk in hunks {
        let fits = |line: &&String| {
            let fits = line.len() <= *left;
            *left -= if fits { line.len() } else { 0 };
            fits
        };
        let lines: Vec<String> = hunk.lines.iter().take_while(fits).cloned().collect();
        let whole = lines.len() == hunk.lines.len();
        if !lines.is_empty() {
            out.push(PatchHunk { lines, ..*hunk });
        }
        if !whole {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::PatchSize;

    fn file(path: &str, lines: usize) -> FilePatch {
        let hunk = |start| PatchHunk {
            old_start: start,
            new_start: start,
            lines: vec![format!("+{}", "x".repeat(1023)); lines / 2],
        };
        FilePatch {
            path: path.into(),
            hunks: vec![hunk(1), hunk(1000)],
            ..Default::default()
        }
    }

    #[test]
    fn a_large_file_leaves_the_small_ones_whole_and_takes_what_is_left() {
        let files = vec![file("big", 100), file("small", 10), file("huge", 200)];
        let edit = first_part(files.clone());
        assert_eq!(edit.whole, Some(files.clone()));
        assert_eq!(edit.sent[1], files[1]);
        let shown = |f: &FilePatch| f.hunks.iter().map(|h| h.lines.len()).collect::<Vec<_>>();
        assert_eq!(shown(&edit.sent[0]), [50, 4]);
        assert_eq!(shown(&edit.sent[2]), [0; 0]);
        for (sent, whole) in [(0, 100), (2, 200)] {
            let size = PatchSize {
                added: whole,
                removed: 0,
                places: 2,
            };
            let cut = Some(PatchCut::FirstPart { size, kept: true });
            assert_eq!(edit.sent[sent].cut, cut);
        }
    }

    #[test]
    fn a_rest_that_could_not_be_stored_is_not_promised() {
        let mut edit = first_part(vec![file("a", 100), file("b", 2)]);
        rest_is_lost(&mut edit.sent);
        let kept = |f: &FilePatch| match f.cut {
            Some(PatchCut::FirstPart { kept, .. }) => Some(kept),
            _ => None,
        };
        assert_eq!(
            (kept(&edit.sent[0]), kept(&edit.sent[1])),
            (Some(false), None)
        );
    }
}
