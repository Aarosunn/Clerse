use std::cell::{Cell, UnsafeCell};
use std::cmp::Ordering;
use std::ffi::{c_int, c_void};
use std::fmt;
use std::marker::PhantomData;
use std::mem::offset_of;
use std::ops::Range;
use std::ptr;
use std::rc::Rc;
use std::slice;

mod input;

use crate::screen::{self, Color, Command, Cursor, CursorShape, Row, Screen, Size, Style, Width};
use crate::taken::{BothEnds, Place, Taken, command_line, lossy, printable};

const MOST_BYTES_OF_ANSWERS: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct EngineError(c_int);

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the terminal engine gave GhosttyResult {}", self.0)
    }
}

impl std::error::Error for EngineError {}

pub struct Terminal {
    selection: Option<Selection>,
    prompt: Option<Edge>,
    last_command: Option<MarkedCommand>,
    drawn_cells: Owned<RawCells>,
    drawn_rows: Owned<RawRows>,
    drawn: Owned<RawRenderState>,
    mouse_encoder: Owned<RawMouseEncoder>,
    raw: Owned<RawTerminal>,
    told: Rc<Told>,
    screen: Screen,
}

#[derive(Default)]
struct Told {
    answers: Cell<Vec<u8>>,
    shell_mark: Cell<Option<ShellMark>>,
}

enum ShellMark {
    Prompt,
    CommandStarts { told_text: String },
    CommandEnds,
}

struct MarkedCommand {
    told_text: String,
    prompt: Edge,
    output_start: Edge,
    output_end: Option<Edge>,
}

struct Edge {
    cell: Owned<RawTrackedPlace>,
    is_behind_cell: bool,
}

struct Selection {
    first: Owned<RawTrackedPlace>,
    last: Owned<RawTrackedPlace>,
}

struct KnownRun {
    text: String,
    output_start: RawPlace,
    output_end: RawPlace,
}

impl Terminal {
    pub fn new(size: Size, history_bytes: usize) -> Result<Self, EngineError> {
        let Size { columns, rows } = size;
        let told = Rc::<Told>::default();
        let raw = Owned::new(ghostty_terminal_free, |raw| {
            ghostty_terminal_new(None, raw, columns, rows)
        })?;
        let terminal = raw.as_ptr();
        GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES.set(terminal, history_bytes)?;
        GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT.set(terminal, 0)?;
        GHOSTTY_TERMINAL_OPT_APC_MAX_BYTES.set(terminal, 0)?;
        let several_code_points_in_a_cell = RawMode {
            mode: GHOSTTY_MODE_GRAPHEME_CLUSTER,
            value: 1,
        };
        GHOSTTY_TERMINAL_OPT_MODE_DEFAULT.set(terminal, several_code_points_in_a_cell)?;
        GHOSTTY_TERMINAL_OPT_USERDATA.call(terminal, Rc::as_ptr(&told).cast_mut())?;
        let on_answer = on_answer as OnAnswer;
        GHOSTTY_TERMINAL_OPT_WRITE_PTY.call(terminal, on_answer as *mut OnAnswer)?;
        let on_shell_mark = on_shell_mark as OnShellMark;
        GHOSTTY_TERMINAL_OPT_SEMANTIC_PROMPT.call(terminal, on_shell_mark as *mut OnShellMark)?;
        Ok(Self {
            told,
            mouse_encoder: input::mouse_encoder()?,
            raw,
            drawn: Owned::new(ghostty_render_state_free, |raw| {
                ghostty_render_state_new(None, raw)
            })?,
            drawn_rows: Owned::new(ghostty_render_state_row_iterator_free, |raw| {
                ghostty_render_state_row_iterator_new(None, raw)
            })?,
            drawn_cells: Owned::new(ghostty_render_state_row_cells_free, |raw| {
                ghostty_render_state_row_cells_new(None, raw)
            })?,
            screen: Screen::default(),
            selection: None,
            prompt: None,
            last_command: None,
        })
    }

    #[must_use = "the program waits for these bytes"]
    pub fn write(&mut self, printed: &[u8]) -> Vec<u8> {
        self.watching_the_selection(GHOSTTY_POINT_TAG_ACTIVE, |terminal| terminal.print(printed))
    }

    fn print(&mut self, printed: &[u8]) -> Vec<u8> {
        let mut rest = printed;
        loop {
            let mut stop = RawStop {
                size: size_of::<RawStop>(),
                ..RawStop::default()
            };
            let result = CallWithBytes::Print {
                terminal: self.raw.as_mut(),
                printed: rest,
                stop: &mut stop,
            }
            .call();
            if let Some(mark) = self.told.shell_mark.take()
                && self.remember(mark).is_err()
            {
                (self.prompt, self.last_command) = (None, None);
            }
            if result != GHOSTTY_SUCCESS {
                return self.told.answers.take();
            }
            rest = &rest[stop.consumed..];
        }
    }

    #[must_use = "the program waits for these bytes"]
    pub fn resize(&mut self, size: Size) -> Result<Vec<u8>, EngineError> {
        let Size { columns, rows } = size;
        self.watching_the_selection(GHOSTTY_POINT_TAG_SCREEN, |terminal| {
            let raw = terminal.raw.as_mut();
            check(ghostty_terminal_resize(raw, columns, rows, 0, 0))
        })?;
        Ok(self.told.answers.take())
    }

    pub fn scroll(&mut self, rows: isize) -> Result<(), EngineError> {
        self.scroll_by(GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA, rows)
    }

    pub fn scroll_to_end(&mut self) -> Result<(), EngineError> {
        self.scroll_by(GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM, 0)
    }

    fn scroll_by(&mut self, tag: c_int, delta: isize) -> Result<(), EngineError> {
        let value = RawScrollValue { delta, padding: 0 };
        let scroll = RawScroll { tag, value };
        check(ghostty_terminal_scroll_viewport(self.raw.as_mut(), scroll))
    }

    pub fn look(&mut self) -> Result<(&Screen, Vec<u16>), EngineError> {
        check(ghostty_render_state_update(
            self.drawn.as_mut(),
            self.raw.as_mut(),
        ))?;
        let drawn = self.drawn.as_ptr();
        let rows = GHOSTTY_RENDER_STATE_DATA_ROWS.get(drawn)?;
        self.screen.rows.resize_with(rows.into(), Row::default);
        GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR.set(drawn, self.drawn_rows.as_ptr())?;
        let (mut changed, mut row) = (vec![], 0);
        while ghostty_render_state_row_iterator_next_dirty(self.drawn_rows.as_mut(), &mut row) {
            self.screen.rows[usize::from(row)] = self.drawn_row()?;
            changed.push(row);
        }
        self.screen.cursor = self.cursor()?;
        check(ghostty_render_state_clean(self.drawn.as_mut()))?;
        Ok((&self.screen, changed))
    }

    fn drawn_row(&mut self) -> Result<Row, EngineError> {
        let cells = self.drawn_cells.as_ptr();
        GHOSTTY_RENDER_STATE_ROW_DATA_CELLS.set(self.drawn_rows.as_ptr(), cells)?;
        let mut row = Row::default();
        while ghostty_render_state_row_cells_next(self.drawn_cells.as_mut()) {
            row.cells.push(drawn_cell(cells)?);
        }
        Ok(row)
    }

    fn cursor(&self) -> Result<Option<Cursor>, EngineError> {
        let drawn = self.drawn.as_ptr();
        let is_shown = GHOSTTY_RENDER_STATE_DATA_CURSOR_VISIBLE.get(drawn)? != 0;
        let is_in_sight = GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_HAS_VALUE.get(drawn)? != 0;
        if !is_shown || !is_in_sight {
            return Ok(None);
        }
        Ok(Some(Cursor {
            column: GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_X.get(drawn)?,
            row: GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_Y.get(drawn)?,
            shape: match GHOSTTY_RENDER_STATE_DATA_CURSOR_VISUAL_STYLE.get(drawn)? {
                GHOSTTY_CURSOR_STYLE_BAR => CursorShape::Bar,
                GHOSTTY_CURSOR_STYLE_UNDERLINE => CursorShape::Underline,
                _ => CursorShape::Block,
            },
        }))
    }

    pub fn select(&mut self, from: Place, to: Place) -> Result<(), EngineError> {
        let (from, to) = (self.place_in_sight(from)?, self.place_in_sight(to)?);
        self.select_found(Some(if to < from { (to, from) } else { (from, to) }))
    }

    pub fn select_word(&mut self, at: Place) -> Result<(), EngineError> {
        let options = RawWordOptions {
            size: size_of::<RawWordOptions>(),
            r#ref: self.grid_ref(GHOSTTY_POINT_TAG_VIEWPORT, at.into())?,
            boundary_codepoints: ptr::null(),
            boundary_codepoints_len: 0,
        };
        let word = self.find(|raw, found| ghostty_terminal_select_word(raw, &options, found))?;
        self.select_found(word)
    }

    pub fn select_line(&mut self, at: Place) -> Result<(), EngineError> {
        let options = RawLineOptions {
            size: size_of::<RawLineOptions>(),
            r#ref: self.grid_ref(GHOSTTY_POINT_TAG_VIEWPORT, at.into())?,
            whitespace: &0,
            whitespace_len: 0,
            semantic_prompt_boundary: 0,
        };
        let line = self.find(|raw, found| ghostty_terminal_select_line(raw, &options, found))?;
        self.select_found(line.map(|(first, last)| (RawPlace { x: 0, ..first }, last)))
    }

    pub fn unselect(&mut self) {
        self.selection = None;
    }

    pub fn selected_columns(&self) -> Result<Vec<Range<u16>>, EngineError> {
        let raw = self.raw.as_ptr();
        let columns = GHOSTTY_TERMINAL_DATA_COLS.get(raw)?;
        let mut rows = vec![0..0; GHOSTTY_TERMINAL_DATA_ROWS.get(raw)?.into()];
        if let Some((first, last)) = self.selected_places()? {
            let top = self.place_in_sight(Place { column: 0, row: 0 })?;
            for (y, selected) in (top.y..).zip(&mut rows) {
                if (first.y..=last.y).contains(&y) {
                    let start = if y == first.y { first.x } else { 0 };
                    let end = if y == last.y { last.x + 1 } else { columns };
                    *selected = start..end;
                }
            }
        }
        Ok(rows)
    }

    pub fn selected_text(&self) -> Result<Option<String>, EngineError> {
        let places = self.selected_places()?;
        let text = places.map(|(first, last)| self.text_of(first, last));
        Ok(text.transpose()?.map(|text| printable(&text)))
    }

    pub fn take(&self, most_bytes: usize) -> Result<Option<Taken>, EngineError> {
        let (name, (first, last)) = if let Some(selected) = self.selected_places()? {
            ("Selection", selected)
        } else if let Some(run) = self.last_run()?
            && let typed = printable(&run.text)
            && !typed.trim().is_empty()
        {
            return self.take_command(&typed, &run, most_bytes);
        } else {
            ("Screen", self.places_in_sight()?)
        };
        let taken = self.both_ends_of(first, last, most_bytes)?.taken(name);
        Ok(taken.filter(|taken| !taken.text.is_empty()))
    }

    fn take_command(
        &self,
        typed: &str,
        run: &KnownRun,
        most_bytes: usize,
    ) -> Result<Option<Taken>, EngineError> {
        let Some(line) = command_line(typed, most_bytes / 2) else {
            return Ok(None);
        };
        let room = most_bytes - line.len() - 1;
        let output = self.both_ends_between(run.output_start, run.output_end, room)?;
        Ok(output.taken(typed).map(|output| output.below(&line)))
    }

    fn places_in_sight(&self) -> Result<(RawPlace, RawPlace), EngineError> {
        let raw = self.raw.as_ptr();
        let first = Place { column: 0, row: 0 };
        let last = Place {
            column: GHOSTTY_TERMINAL_DATA_COLS.get(raw)? - 1,
            row: GHOSTTY_TERMINAL_DATA_ROWS.get(raw)? - 1,
        };
        Ok((self.place_in_sight(first)?, self.place_in_sight(last)?))
    }

    fn find(
        &self,
        find: impl FnOnce(Option<&RawTerminal>, &mut RawSelection) -> c_int,
    ) -> Result<Option<(RawPlace, RawPlace)>, EngineError> {
        let mut found = RawSelection::default();
        match find(self.raw.as_ref(), &mut found) {
            GHOSTTY_NO_VALUE => Ok(None),
            result => {
                check(result)?;
                let (first, last) = (self.place_of(&found.start)?, self.place_of(&found.end)?);
                Ok(Some((first, last)))
            }
        }
    }

    fn select_found(&mut self, found: Option<(RawPlace, RawPlace)>) -> Result<(), EngineError> {
        self.selection = match found {
            Some((first, last)) => self.selection_of_text(first, last)?,
            None => None,
        };
        Ok(())
    }

    fn selection_of_text(
        &self,
        mut first: RawPlace,
        mut last: RawPlace,
    ) -> Result<Option<Selection>, EngineError> {
        let columns = GHOSTTY_TERMINAL_DATA_COLS.get(self.raw.as_ptr())?;
        if self.width(first)? == GHOSTTY_CELL_WIDE_SPACER_TAIL {
            first.x -= 1;
        }
        while self.is_blank(last)? {
            last = match last {
                _ if last == first => return Ok(None),
                RawPlace { x: 0, y } => RawPlace {
                    x: columns - 1,
                    y: y - 1,
                },
                RawPlace { x, y } => RawPlace { x: x - 1, y },
            };
        }
        if self.width(last)? == GHOSTTY_CELL_WIDE_WIDE {
            last.x += 1;
        }
        while self.is_blank_from(first, columns)? {
            first = RawPlace {
                x: 0,
                y: first.y + 1,
            };
        }
        Ok(Some(Selection {
            first: self.track(GHOSTTY_POINT_TAG_SCREEN, first)?,
            last: self.track(GHOSTTY_POINT_TAG_SCREEN, last)?,
        }))
    }

    fn selected_places(&self) -> Result<Option<(RawPlace, RawPlace)>, EngineError> {
        let Some(Selection { first, last }) = &self.selection else {
            return Ok(None);
        };
        Ok(first.place()?.zip(last.place()?))
    }

    fn watching_the_selection<T>(
        &mut self,
        changeable: c_int,
        change: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if self.selection.is_none() {
            return change(self);
        }
        let top = self.track(changeable, RawPlace::default());
        let seen = |terminal: &Self| terminal.selected_from(top.as_ref().ok()?).ok()?;
        let before = seen(self);
        let changed = change(self);
        if seen(self) != before {
            self.selection = None;
        }
        changed
    }

    fn selected_from(
        &self,
        top: &Owned<RawTrackedPlace>,
    ) -> Result<Option<(c_int, String)>, EngineError> {
        let Some((first, last)) = self.selected_places()? else {
            return Ok(None);
        };
        let first = match top.place()? {
            Some(top) if first < top => top,
            _ => first,
        };
        let text = if last < first {
            String::new()
        } else {
            self.text_of(first, last)?
        };
        Ok(Some((self.active_screen()?, text)))
    }

    pub fn last_command(&self) -> Result<Option<Command>, EngineError> {
        let Some(run) = self.last_run()? else {
            return Ok(None);
        };
        let output = self.both_ends_between(run.output_start, run.output_end, usize::MAX)?;
        Ok(Some(Command {
            text: run.text,
            output: output.whole(),
        }))
    }

    fn last_run(&self) -> Result<Option<KnownRun>, EngineError> {
        let Some(command) = &self.last_command else {
            return Ok(None);
        };
        if self.is_on_alternate_screen()? {
            return Ok(None);
        }
        let end = match &command.output_end {
            Some(end) => end.place()?,
            None => self.edge_at_cursor()?.place()?,
        };
        let (prompt, start) = (command.prompt.place()?, command.output_start.place()?);
        let (Some(prompt), Some(start), Some(end)) = (prompt, start, end) else {
            return Ok(None);
        };
        if end < start || !self.is_prompt(prompt.y)? {
            return Ok(None);
        }
        let text = match command.told_text.as_str() {
            "" => self.typed_between(prompt, start)?,
            told => told.into(),
        };
        if text.is_empty() {
            return Ok(None);
        }
        Ok(Some(KnownRun {
            text,
            output_start: start,
            output_end: end,
        }))
    }

    fn remember(&mut self, mark: ShellMark) -> Result<(), EngineError> {
        if self.is_on_alternate_screen()? {
            (self.prompt, self.last_command) = (None, None);
            return Ok(());
        }
        let here = self.edge_at_cursor()?;
        match mark {
            ShellMark::Prompt => {
                self.prompt = Some(self.edge_at_cursor()?);
                self.end_command(here);
                if self.is_prompt_above_the_last_end()? {
                    self.last_command = None;
                }
            }
            ShellMark::CommandEnds => self.end_command(here),
            ShellMark::CommandStarts { told_text } => {
                if let Some(prompt) = self.prompt.take() {
                    self.last_command = Some(MarkedCommand {
                        told_text,
                        prompt,
                        output_start: here,
                        output_end: None,
                    });
                } else if self.running_command().is_none() {
                    self.last_command = None;
                }
            }
        }
        Ok(())
    }

    fn running_command(&mut self) -> Option<&mut MarkedCommand> {
        self.last_command
            .as_mut()
            .filter(|command| command.output_end.is_none())
    }

    fn end_command(&mut self, here: Edge) {
        if let Some(command) = self.running_command() {
            command.output_end = Some(here);
        }
    }

    fn is_prompt_above_the_last_end(&self) -> Result<bool, EngineError> {
        let end = self
            .last_command
            .as_ref()
            .and_then(|c| c.output_end.as_ref());
        let (Some(prompt), Some(end)) = (&self.prompt, end) else {
            return Ok(false);
        };
        Ok(prompt.place()? < end.place()?)
    }

    pub fn is_on_alternate_screen(&self) -> Result<bool, EngineError> {
        Ok(self.active_screen()? != GHOSTTY_TERMINAL_SCREEN_PRIMARY)
    }

    fn active_screen(&self) -> Result<c_int, EngineError> {
        GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN.get(self.raw.as_ptr())
    }

    fn edge_at_cursor(&self) -> Result<Edge, EngineError> {
        let raw = self.raw.as_ptr();
        let cursor = RawPlace {
            x: GHOSTTY_TERMINAL_DATA_CURSOR_X.get(raw)?,
            y: GHOSTTY_TERMINAL_DATA_CURSOR_Y.get(raw)?.into(),
        };
        Ok(Edge {
            cell: self.track(GHOSTTY_POINT_TAG_ACTIVE, cursor)?,
            is_behind_cell: GHOSTTY_TERMINAL_DATA_CURSOR_PENDING_WRAP.get(raw)? != 0,
        })
    }

    fn track(&self, tag: c_int, place: RawPlace) -> Result<Owned<RawTrackedPlace>, EngineError> {
        let point = RawPoint::new(tag, place);
        Owned::new(ghostty_tracked_grid_ref_free, |cell| {
            ghostty_terminal_grid_ref_track(self.raw.as_ref(), point, cell)
        })
    }

    fn grid_ref(&self, tag: c_int, place: RawPlace) -> Result<RawGridRef, EngineError> {
        let mut found = RawGridRef::default();
        let point = RawPoint::new(tag, place);
        check(ghostty_terminal_grid_ref(
            self.raw.as_ref(),
            point,
            &mut found,
        ))?;
        Ok(found)
    }

    fn place_of(&self, cell: &RawGridRef) -> Result<RawPlace, EngineError> {
        let mut place = RawPlace::default();
        let raw = self.raw.as_ref();
        let tag = GHOSTTY_POINT_TAG_SCREEN;
        check(ghostty_terminal_point_from_grid_ref(
            raw, cell, tag, &mut place,
        ))?;
        Ok(place)
    }

    fn place_in_sight(&self, place: Place) -> Result<RawPlace, EngineError> {
        self.place_of(&self.grid_ref(GHOSTTY_POINT_TAG_VIEWPORT, place.into())?)
    }

    fn cell(&self, place: RawPlace) -> Result<RawCell, EngineError> {
        let mut cell = 0;
        let grid_ref = self.grid_ref(GHOSTTY_POINT_TAG_SCREEN, place)?;
        check(ghostty_grid_ref_cell(&grid_ref, &mut cell)).map(|()| cell)
    }

    fn width(&self, place: RawPlace) -> Result<c_int, EngineError> {
        GHOSTTY_CELL_DATA_WIDE.get(self.cell(place)?)
    }

    fn is_blank_from(&self, first: RawPlace, columns: u16) -> Result<bool, EngineError> {
        for x in first.x..columns {
            if !self.is_blank(RawPlace { x, ..first })? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn is_blank(&self, place: RawPlace) -> Result<bool, EngineError> {
        let sign = GHOSTTY_CELL_DATA_CODEPOINT.get(self.cell(place)?)?;
        Ok(sign == 0 || sign == u32::from(' '))
    }

    fn is_prompt(&self, y: u32) -> Result<bool, EngineError> {
        let mut row = 0;
        let first_cell = self.grid_ref(GHOSTTY_POINT_TAG_SCREEN, RawPlace { x: 0, y })?;
        check(ghostty_grid_ref_row(&first_cell, &mut row))?;
        Ok(GHOSTTY_ROW_DATA_SEMANTIC_PROMPT.get(row)? != GHOSTTY_ROW_SEMANTIC_NONE)
    }

    fn typed_between(&self, start: RawPlace, end: RawPlace) -> Result<String, EngineError> {
        let columns = GHOSTTY_TERMINAL_DATA_COLS.get(self.raw.as_ptr())?;
        let rows = start.y..=end.y;
        let places = rows.flat_map(|y| (0..columns).map(move |x| RawPlace { x, y }));
        let mut lines: Vec<(RawPlace, RawPlace)> = vec![];
        let mut is_after_prompt = true;
        for place in places.filter(|place| (start..end).contains(place)) {
            match GHOSTTY_CELL_DATA_SEMANTIC_CONTENT.get(self.cell(place)?)? {
                GHOSTTY_CELL_SEMANTIC_PROMPT => is_after_prompt = true,
                GHOSTTY_CELL_SEMANTIC_INPUT => match lines.last_mut() {
                    Some((_, last)) if !is_after_prompt => *last = place,
                    _ => {
                        lines.push((place, place));
                        is_after_prompt = false;
                    }
                },
                _ => {}
            }
        }
        let lines = lines.into_iter();
        let texts: Result<Vec<_>, _> = lines.map(|(from, to)| self.text_of(from, to)).collect();
        Ok(texts?.join("\n").trim_end().into())
    }

    fn both_ends_between(
        &self,
        start: RawPlace,
        end: RawPlace,
        most_bytes: usize,
    ) -> Result<BothEnds, EngineError> {
        let columns = GHOSTTY_TERMINAL_DATA_COLS.get(self.raw.as_ptr())?;
        let first = if start.x < columns {
            start
        } else {
            RawPlace {
                x: 0,
                y: start.y + 1,
            }
        };
        let last = match (end.x.checked_sub(1), end.y.checked_sub(1)) {
            (Some(x), _) => RawPlace { x, y: end.y },
            (None, Some(y)) => RawPlace { x: columns - 1, y },
            (None, None) => return Ok(BothEnds::default()),
        };
        if last < first {
            return Ok(BothEnds::default());
        }
        self.both_ends_of(first, last, most_bytes)
    }

    fn text_of(&self, first: RawPlace, last: RawPlace) -> Result<String, EngineError> {
        Ok(self.both_ends_of(first, last, usize::MAX)?.whole())
    }

    fn both_ends_of(
        &self,
        first: RawPlace,
        last: RawPlace,
        most_bytes: usize,
    ) -> Result<BothEnds, EngineError> {
        let mut formatter = Owned::new(ghostty_formatter_free, |raw| {
            ghostty_formatter_terminal_new(None, raw, self.raw.as_ref())
        })?;
        let selection = RawSelection {
            start: self.grid_ref(GHOSTTY_POINT_TAG_SCREEN, first)?,
            end: self.grid_ref(GHOSTTY_POINT_TAG_SCREEN, last)?,
            rectangle: 0,
        };
        GHOSTTY_FORMATTER_OPT_UNWRAP.set(formatter.as_ptr(), 1)?;
        GHOSTTY_FORMATTER_OPT_SELECTION.set(formatter.as_ptr(), selection)?;
        let text = Cell::new(BothEnds::within(most_bytes));
        let writer = RawWriter {
            write: collect,
            userdata: &raw const text,
        };
        check(ghostty_formatter_format(formatter.as_mut(), writer))?;
        Ok(text.take())
    }
}

impl Edge {
    fn place(&self) -> Result<Option<RawPlace>, EngineError> {
        let mut place = self.cell.place()?;
        if let Some(place) = &mut place {
            place.x += u16::from(self.is_behind_cell);
        }
        Ok(place)
    }
}

impl Owned<RawTrackedPlace> {
    fn place(&self) -> Result<Option<RawPlace>, EngineError> {
        let mut place = RawPlace::default();
        let tag = GHOSTTY_POINT_TAG_SCREEN;
        match ghostty_tracked_grid_ref_point(self.as_ref(), tag, &mut place) {
            GHOSTTY_NO_VALUE => Ok(None),
            result => check(result).map(|()| Some(place)),
        }
    }
}

fn drawn_cell(cells: *const RawCells) -> Result<screen::Cell, EngineError> {
    let cell = GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW.get(cells)?;
    let style = GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE.get(cells)?;
    let has = |flag| style.flags & flag != 0;
    Ok(screen::Cell {
        text: drawn_text(cells)?,
        width: match GHOSTTY_CELL_DATA_WIDE.get(cell)? {
            GHOSTTY_CELL_WIDE_WIDE => Width::Two,
            GHOSTTY_CELL_WIDE_SPACER_TAIL => Width::CoveredByTheCellBefore,
            _ => Width::One,
        },
        style: Style {
            text: style.fg_color.into(),
            background: match GHOSTTY_CELL_DATA_CONTENT_TAG.get(cell)? {
                GHOSTTY_CELL_CONTENT_BG_COLOR_PALETTE => {
                    Color::Palette(GHOSTTY_CELL_DATA_COLOR_PALETTE.get(cell)?)
                }
                GHOSTTY_CELL_CONTENT_BG_COLOR_RGB => {
                    Color::Rgb(GHOSTTY_CELL_DATA_COLOR_RGB.get(cell)?)
                }
                _ => style.bg_color.into(),
            },
            bold: has(GHOSTTY_STYLE_FLAG_BOLD),
            italic: has(GHOSTTY_STYLE_FLAG_ITALIC),
            underline: has(GHOSTTY_STYLE_UNDERLINE_MASK),
            inverse: has(GHOSTTY_STYLE_FLAG_INVERSE),
            strikethrough: has(GHOSTTY_STYLE_FLAG_STRIKETHROUGH),
        },
    })
}

fn drawn_text(cells: *const RawCells) -> Result<String, EngineError> {
    let mut text = vec![];
    let mut buffer = RawBuffer::over(&mut text);
    let key = GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8;
    if key.call(cells, &mut buffer) == Err(EngineError(GHOSTTY_OUT_OF_SPACE)) {
        text.resize(buffer.len, 0);
        key.call(cells, &mut RawBuffer::over(&mut text))?;
    }
    Ok(lossy(text))
}

impl From<RawStyleColor> for Color {
    fn from(color: RawStyleColor) -> Self {
        match color.tag {
            GHOSTTY_STYLE_COLOR_PALETTE => Self::Palette(color.value[0]),
            GHOSTTY_STYLE_COLOR_RGB => Self::Rgb(color.value),
            _ => Self::Default,
        }
    }
}

extern "C" fn on_answer(_: *const RawTerminal, told: Option<&Told>, ptr: *const u8, len: usize) {
    if let Some(told) = told {
        let mut answers = told.answers.take();
        if answers.len() + len <= MOST_BYTES_OF_ANSWERS {
            answers.extend(RawString { ptr, len }.to_vec());
        }
        told.answers.set(answers);
    }
}

extern "C" fn on_shell_mark(
    _: *const RawTerminal,
    told: Option<&Told>,
    mark: Option<&RawShellMark>,
) {
    let (Some(told), Some(mark)) = (told, mark) else {
        return;
    };
    let is_primary = mark.prompt_kind == GHOSTTY_SEMANTIC_PROMPT_PROMPT_PRIMARY;
    told.shell_mark.set(match mark.kind {
        GHOSTTY_SEMANTIC_PROMPT_PROMPT_START if is_primary => Some(ShellMark::Prompt),
        GHOSTTY_SEMANTIC_PROMPT_OUTPUT_START => Some(ShellMark::CommandStarts {
            told_text: lossy(mark.command.to_vec()),
        }),
        GHOSTTY_SEMANTIC_PROMPT_COMMAND_END => Some(ShellMark::CommandEnds),
        _ => None,
    });
}

extern "C" fn collect(text: Option<&Cell<BothEnds>>, ptr: *const u8, len: usize) -> bool {
    text.is_some_and(|text| {
        let mut both_ends = text.take();
        both_ends.add(&RawString { ptr, len }.to_vec());
        text.set(both_ends);
        true
    })
}

fn check(result: c_int) -> Result<(), EngineError> {
    match result {
        GHOSTTY_SUCCESS => Ok(()),
        error => Err(EngineError(error)),
    }
}

type Handle<Raw> = Option<&'static mut Raw>;

struct Owned<Raw: 'static> {
    handle: Handle<Raw>,
    free: extern "C" fn(Handle<Raw>),
}

impl<Raw> Owned<Raw> {
    fn new(
        free: extern "C" fn(Handle<Raw>),
        make: impl FnOnce(&mut Handle<Raw>) -> c_int,
    ) -> Result<Self, EngineError> {
        let mut made = Self { handle: None, free };
        check(make(&mut made.handle)).map(|()| made)
    }

    fn as_ref(&self) -> Option<&Raw> {
        self.handle.as_deref()
    }

    fn as_mut(&mut self) -> Option<&mut Raw> {
        self.handle.as_deref_mut()
    }

    fn as_ptr(&self) -> *const Raw {
        self.as_ref().map_or(ptr::null(), ptr::from_ref)
    }
}

impl<Raw> Drop for Owned<Raw> {
    fn drop(&mut self) {
        (self.free)(self.handle.take());
    }
}

type KeyFunction<Of> = unsafe extern "C" fn(Of, c_int, *mut c_void) -> c_int;

struct Key<Of, Value>(KeyFunction<Of>, c_int, PhantomData<Value>);

const fn key<Of, Value>(function: KeyFunction<Of>, number: c_int) -> Key<Of, Value> {
    Key(function, number, PhantomData)
}

impl<Of, Value> Key<Of, Value> {
    fn call(&self, of: Of, value: *mut Value) -> Result<(), EngineError> {
        // SAFETY: a key names the function, number and type that belong together in the header.
        check(unsafe { (self.0)(of, self.1, value.cast()) })
    }

    fn set(&self, of: Of, mut value: Value) -> Result<(), EngineError> {
        self.call(of, &mut value)
    }

    fn get(&self, of: Of) -> Result<Value, EngineError>
    where
        Value: Default,
    {
        let mut value = Value::default();
        self.call(of, &mut value).map(|()| value)
    }
}

type OfTerminal<Value> = Key<*const RawTerminal, Value>;
type OfFormatter<Value> = Key<*const RawFormatter, Value>;
type OfDrawn<Value> = Key<*const RawRenderState, Value>;
type OfDrawnRow<Value> = Key<*const RawRows, Value>;
type OfDrawnCell<Value> = Key<*const RawCells, Value>;
type OfKeyEncoder<Value> = Key<*const RawKeyEncoder, Value>;
type OfMouseEncoder<Value> = Key<*const RawMouseEncoder, Value>;

const GHOSTTY_TERMINAL_OPT_USERDATA: OfTerminal<Told> = key(ghostty_terminal_set, 1);
const GHOSTTY_TERMINAL_OPT_WRITE_PTY: OfTerminal<OnAnswer> = key(ghostty_terminal_set, 2);
const GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT: OfTerminal<u64> =
    key(ghostty_terminal_set, 16);
const GHOSTTY_TERMINAL_OPT_APC_MAX_BYTES: OfTerminal<usize> = key(ghostty_terminal_set, 20);
const GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES: OfTerminal<usize> = key(ghostty_terminal_set, 28);
const GHOSTTY_TERMINAL_OPT_MODE_DEFAULT: OfTerminal<RawMode> = key(ghostty_terminal_set, 34);
const GHOSTTY_TERMINAL_OPT_SEMANTIC_PROMPT: OfTerminal<OnShellMark> = key(ghostty_terminal_set, 43);

const GHOSTTY_TERMINAL_DATA_COLS: OfTerminal<u16> = key(ghostty_terminal_get, 1);
const GHOSTTY_TERMINAL_DATA_ROWS: OfTerminal<u16> = key(ghostty_terminal_get, 2);
const GHOSTTY_TERMINAL_DATA_CURSOR_X: OfTerminal<u16> = key(ghostty_terminal_get, 3);
const GHOSTTY_TERMINAL_DATA_CURSOR_Y: OfTerminal<u16> = key(ghostty_terminal_get, 4);
const GHOSTTY_TERMINAL_DATA_CURSOR_PENDING_WRAP: OfTerminal<RawBool> = key(ghostty_terminal_get, 5);
const GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN: OfTerminal<c_int> = key(ghostty_terminal_get, 6);
const GHOSTTY_TERMINAL_DATA_MODE: OfTerminal<RawMode> = key(ghostty_terminal_get, 37);

const GHOSTTY_FORMATTER_OPT_UNWRAP: OfFormatter<RawBool> = key(ghostty_formatter_set, 2);
const GHOSTTY_FORMATTER_OPT_SELECTION: OfFormatter<RawSelection> = key(ghostty_formatter_set, 4);

const GHOSTTY_RENDER_STATE_DATA_ROWS: OfDrawn<u16> = key(ghostty_render_state_get, 2);
const GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR: OfDrawn<*const RawRows> =
    key(ghostty_render_state_get, 4);
const GHOSTTY_RENDER_STATE_DATA_CURSOR_VISUAL_STYLE: OfDrawn<c_int> =
    key(ghostty_render_state_get, 10);
const GHOSTTY_RENDER_STATE_DATA_CURSOR_VISIBLE: OfDrawn<RawBool> =
    key(ghostty_render_state_get, 11);
const GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_HAS_VALUE: OfDrawn<RawBool> =
    key(ghostty_render_state_get, 14);
const GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_X: OfDrawn<u16> = key(ghostty_render_state_get, 15);
const GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_Y: OfDrawn<u16> = key(ghostty_render_state_get, 16);
const GHOSTTY_RENDER_STATE_ROW_DATA_CELLS: OfDrawnRow<*const RawCells> =
    key(ghostty_render_state_row_get, 3);
const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW: OfDrawnCell<RawCell> =
    key(ghostty_render_state_row_cells_get, 1);
const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE: OfDrawnCell<RawStyle> =
    key(ghostty_render_state_row_cells_get, 2);
const GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8: OfDrawnCell<RawBuffer> =
    key(ghostty_render_state_row_cells_get, 9);

const GHOSTTY_CELL_DATA_CODEPOINT: Key<RawCell, u32> = key(ghostty_cell_get, 1);
const GHOSTTY_CELL_DATA_CONTENT_TAG: Key<RawCell, c_int> = key(ghostty_cell_get, 2);
const GHOSTTY_CELL_DATA_WIDE: Key<RawCell, c_int> = key(ghostty_cell_get, 3);
const GHOSTTY_CELL_DATA_SEMANTIC_CONTENT: Key<RawCell, c_int> = key(ghostty_cell_get, 9);
const GHOSTTY_CELL_DATA_COLOR_PALETTE: Key<RawCell, u8> = key(ghostty_cell_get, 10);
const GHOSTTY_CELL_DATA_COLOR_RGB: Key<RawCell, RawRgb> = key(ghostty_cell_get, 11);
const GHOSTTY_ROW_DATA_SEMANTIC_PROMPT: Key<RawRow, c_int> = key(ghostty_row_get, 6);

const GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT: OfKeyEncoder<c_int> =
    key(ghostty_key_encoder_set, 7);
const GHOSTTY_MOUSE_ENCODER_OPT_SIZE: OfMouseEncoder<RawMouseSize> =
    key(ghostty_mouse_encoder_set, 3);
const GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED: OfMouseEncoder<RawBool> =
    key(ghostty_mouse_encoder_set, 4);
const GHOSTTY_MOUSE_ENCODER_OPT_TRACK_LAST_CELL: OfMouseEncoder<RawBool> =
    key(ghostty_mouse_encoder_set, 5);

const GHOSTTY_SUCCESS: c_int = 0;
const GHOSTTY_OUT_OF_SPACE: c_int = -3;
const GHOSTTY_NO_VALUE: c_int = -4;
const GHOSTTY_TERMINAL_BOUNDARY_OSC_END: u32 = 64;
const GHOSTTY_TERMINAL_SCREEN_PRIMARY: c_int = 0;
const GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM: c_int = 1;
const GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA: c_int = 2;
const GHOSTTY_POINT_TAG_ACTIVE: c_int = 0;
const GHOSTTY_POINT_TAG_VIEWPORT: c_int = 1;
const GHOSTTY_POINT_TAG_SCREEN: c_int = 2;
const GHOSTTY_SEMANTIC_PROMPT_PROMPT_START: c_int = 1;
const GHOSTTY_SEMANTIC_PROMPT_OUTPUT_START: c_int = 3;
const GHOSTTY_SEMANTIC_PROMPT_COMMAND_END: c_int = 4;
const GHOSTTY_SEMANTIC_PROMPT_PROMPT_PRIMARY: c_int = 0;
const GHOSTTY_CELL_CONTENT_BG_COLOR_PALETTE: c_int = 2;
const GHOSTTY_CELL_CONTENT_BG_COLOR_RGB: c_int = 3;
const GHOSTTY_CELL_WIDE_WIDE: c_int = 1;
const GHOSTTY_CELL_WIDE_SPACER_TAIL: c_int = 2;
const GHOSTTY_CELL_SEMANTIC_INPUT: c_int = 1;
const GHOSTTY_CELL_SEMANTIC_PROMPT: c_int = 2;
const GHOSTTY_ROW_SEMANTIC_NONE: c_int = 0;
const GHOSTTY_CURSOR_STYLE_BAR: c_int = 0;
const GHOSTTY_CURSOR_STYLE_UNDERLINE: c_int = 2;
const GHOSTTY_STYLE_COLOR_PALETTE: u8 = 1;
const GHOSTTY_STYLE_COLOR_RGB: u8 = 2;
const GHOSTTY_STYLE_FLAG_BOLD: u16 = 1;
const GHOSTTY_STYLE_FLAG_ITALIC: u16 = 2;
const GHOSTTY_STYLE_FLAG_INVERSE: u16 = 16;
const GHOSTTY_STYLE_FLAG_STRIKETHROUGH: u16 = 64;
const GHOSTTY_STYLE_UNDERLINE_MASK: u16 = 1792;
const GHOSTTY_MODE_GRAPHEME_CLUSTER: u16 = 2027;
const GHOSTTY_MODE_FOCUS_EVENT: u16 = 1004;
const GHOSTTY_MODE_MOUSE_ALTERNATE_SCROLL: u16 = 1007;
const GHOSTTY_MODE_BRACKETED_PASTE: u16 = 2004;
const GHOSTTY_FOCUS_GAINED: c_int = 0;
const GHOSTTY_FOCUS_LOST: c_int = 1;
const GHOSTTY_MODS_SHIFT: u16 = 1;
const GHOSTTY_MODS_CTRL: u16 = 2;
const GHOSTTY_MODS_ALT: u16 = 4;
const GHOSTTY_MODS_SUPER: u16 = 8;
const GHOSTTY_OPTION_AS_ALT_TRUE: c_int = 1;
const GHOSTTY_KEY_ACTION_RELEASE: c_int = 0;
const GHOSTTY_KEY_ACTION_PRESS: c_int = 1;
const GHOSTTY_KEY_ACTION_REPEAT: c_int = 2;
const GHOSTTY_KEY_UNIDENTIFIED: c_int = 0;
const GHOSTTY_KEY_BACKSPACE: c_int = 53;
const GHOSTTY_KEY_ENTER: c_int = 58;
const GHOSTTY_KEY_TAB: c_int = 64;
const GHOSTTY_KEY_DELETE: c_int = 68;
const GHOSTTY_KEY_END: c_int = 69;
const GHOSTTY_KEY_HOME: c_int = 71;
const GHOSTTY_KEY_INSERT: c_int = 72;
const GHOSTTY_KEY_PAGE_DOWN: c_int = 73;
const GHOSTTY_KEY_PAGE_UP: c_int = 74;
const GHOSTTY_KEY_ARROW_DOWN: c_int = 75;
const GHOSTTY_KEY_ARROW_LEFT: c_int = 76;
const GHOSTTY_KEY_ARROW_RIGHT: c_int = 77;
const GHOSTTY_KEY_ARROW_UP: c_int = 78;
const GHOSTTY_KEY_ESCAPE: c_int = 120;
const GHOSTTY_KEY_F1: c_int = 121;
const GHOSTTY_KEY_F2: c_int = 122;
const GHOSTTY_KEY_F3: c_int = 123;
const GHOSTTY_KEY_F4: c_int = 124;
const GHOSTTY_KEY_F5: c_int = 125;
const GHOSTTY_KEY_F6: c_int = 126;
const GHOSTTY_KEY_F7: c_int = 127;
const GHOSTTY_KEY_F8: c_int = 128;
const GHOSTTY_KEY_F9: c_int = 129;
const GHOSTTY_KEY_F10: c_int = 130;
const GHOSTTY_KEY_F11: c_int = 131;
const GHOSTTY_KEY_F12: c_int = 132;
const GHOSTTY_MOUSE_ACTION_PRESS: c_int = 0;
const GHOSTTY_MOUSE_ACTION_RELEASE: c_int = 1;
const GHOSTTY_MOUSE_ACTION_MOTION: c_int = 2;
const GHOSTTY_MOUSE_BUTTON_LEFT: c_int = 1;
const GHOSTTY_MOUSE_BUTTON_RIGHT: c_int = 2;
const GHOSTTY_MOUSE_BUTTON_MIDDLE: c_int = 3;
const GHOSTTY_MOUSE_BUTTON_FOUR: c_int = 4;
const GHOSTTY_MOUSE_BUTTON_FIVE: c_int = 5;
const GHOSTTY_MOUSE_BUTTON_SIX: c_int = 6;
const GHOSTTY_MOUSE_BUTTON_SEVEN: c_int = 7;

macro_rules! opaque {
    ($($name:ident)*) => {
        $(#[repr(C)]
        struct $name(UnsafeCell<[u8; 0]>, PhantomData<*mut u8>);)*
    };
}

opaque! {
    RawTerminal RawFormatter RawRenderState RawRows RawCells RawTrackedPlace RawAllocator
    RawKeyEncoder RawKeyEvent RawMouseEncoder RawMouseEvent
}

type OnAnswer = extern "C" fn(*const RawTerminal, Option<&Told>, *const u8, usize);
type OnShellMark = extern "C" fn(*const RawTerminal, Option<&Told>, Option<&RawShellMark>);
type Collect = extern "C" fn(Option<&Cell<BothEnds>>, *const u8, usize) -> bool;

type RawCell = u64;
type RawRow = u64;
type RawBool = u8;
type RawRgb = [u8; 3];

macro_rules! structs_of_the_header {
    ($($(#[$with:meta])* struct $ours:ident as $theirs:ident = $bytes:literal {
        $($field:ident: $type:ty = $offset:literal,)*
    })*) => {
        $(#[repr(C)]
        $(#[$with])*
        struct $ours {
            $($field: $type,)*
        }
        const _: () = {
            assert!(size_of::<$ours>() == $bytes);
            $(assert!(offset_of!($ours, $field) == $offset);)*
        };)*
    };
}

structs_of_the_header! {
    #[derive(Default)]
    struct RawStyle as GhosttyStyle = 16 {
        fg_color: RawStyleColor = 0,
        bg_color: RawStyleColor = 4,
        underline_color: RawStyleColor = 8,
        flags: u16 = 12,
        reserved: u16 = 14,
    }
    #[derive(Default)]
    struct RawStyleColor as GhosttyStyleColor = 4 {
        tag: u8 = 0,
        value: RawRgb = 1,
    }
    struct RawBuffer as GhosttyBuffer = 24 {
        ptr: *mut u8 = 0,
        cap: usize = 8,
        len: usize = 16,
    }
    struct RawString as GhosttyString = 16 {
        ptr: *const u8 = 0,
        len: usize = 8,
    }
    #[derive(Clone, Copy, Default, PartialEq)]
    struct RawPlace as GhosttyPointCoordinate = 8 {
        x: u16 = 0,
        y: u32 = 4,
    }
    struct RawPoint as GhosttyPoint = 24 {
        tag: c_int = 0,
        value: RawPointValue = 8,
    }
    #[derive(Default)]
    struct RawGridRef as GhosttyGridRef = 16 {
        node: usize = 0,
        x: u16 = 8,
        y: u16 = 10,
    }
    #[derive(Default)]
    struct RawSelection as GhosttySelection = 40 {
        start: RawGridRef = 0,
        end: RawGridRef = 16,
        rectangle: RawBool = 32,
    }
    struct RawWordOptions as GhosttyTerminalSelectWordOptions = 40 {
        size: usize = 0,
        r#ref: RawGridRef = 8,
        boundary_codepoints: *const u32 = 24,
        boundary_codepoints_len: usize = 32,
    }
    struct RawLineOptions as GhosttyTerminalSelectLineOptions = 48 {
        size: usize = 0,
        r#ref: RawGridRef = 8,
        whitespace: *const u32 = 24,
        whitespace_len: usize = 32,
        semantic_prompt_boundary: RawBool = 40,
    }
    struct RawScroll as GhosttyTerminalScrollViewport = 24 {
        tag: c_int = 0,
        value: RawScrollValue = 8,
    }
    struct RawMode as GhosttyTerminalModeConfig = 4 {
        mode: u16 = 0,
        value: RawBool = 2,
    }
    #[derive(Default)]
    struct RawStop as GhosttyTerminalWriteStop = 40 {
        size: usize = 0,
        consumed: usize = 8,
        reached: u32 = 16,
        kind: c_int = 20,
        introducer: c_int = 24,
        end: c_int = 28,
        byte: u8 = 32,
    }
    struct RawShellMark as GhosttyTerminalSemanticPrompt = 48 {
        kind: c_int = 0,
        prompt_kind: c_int = 4,
        has_exit_code: RawBool = 8,
        exit_code: i32 = 12,
        command: RawString = 16,
        error: RawString = 32,
    }
    struct RawWriter as GhosttyWriter = 16 {
        write: Collect = 0,
        userdata: *const Cell<BothEnds> = 8,
    }
    struct RawMousePosition as GhosttyMousePosition = 8 {
        x: f32 = 0,
        y: f32 = 4,
    }
    #[derive(Default)]
    struct RawMouseSize as GhosttyMouseEncoderSize = 40 {
        size: usize = 0,
        screen_width: u32 = 8,
        screen_height: u32 = 12,
        cell_width: u32 = 16,
        cell_height: u32 = 20,
        padding_top: u32 = 24,
        padding_bottom: u32 = 28,
        padding_right: u32 = 32,
        padding_left: u32 = 36,
    }
}

#[repr(C)]
struct RawPointValue {
    coordinate: RawPlace,
    padding: u64,
}

#[repr(C)]
struct RawScrollValue {
    delta: isize,
    padding: u64,
}

impl RawPoint {
    fn new(tag: c_int, coordinate: RawPlace) -> Self {
        let value = RawPointValue {
            coordinate,
            padding: 0,
        };
        Self { tag, value }
    }
}

impl From<Place> for RawPlace {
    fn from(place: Place) -> Self {
        Self {
            x: place.column,
            y: place.row.into(),
        }
    }
}

impl PartialOrd for RawPlace {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        (self.y, self.x).partial_cmp(&(other.y, other.x))
    }
}

impl RawBuffer {
    fn over(bytes: &mut [u8]) -> Self {
        Self {
            ptr: bytes.as_mut_ptr(),
            cap: bytes.len(),
            len: 0,
        }
    }
}

impl RawString {
    fn to_vec(&self) -> Vec<u8> {
        if self.len == 0 {
            return vec![];
        }
        // SAFETY: only callbacks read one, and the library lends them its bytes until they return.
        unsafe { slice::from_raw_parts(self.ptr, self.len) }.to_vec()
    }
}

enum CallWithBytes<'a, 'text> {
    Print {
        terminal: Option<&'a mut RawTerminal>,
        printed: &'a [u8],
        stop: &'a mut RawStop,
    },
    Encode {
        input: &'a mut RawInput<'text>,
        bytes: &'a mut [u8],
        len: &'a mut usize,
    },
}

enum RawInput<'a> {
    Key {
        encoder: Owned<RawKeyEncoder>,
        event: Owned<RawKeyEvent>,
        text: &'a str,
    },
    Mouse {
        encoder: &'a mut Owned<RawMouseEncoder>,
        event: Owned<RawMouseEvent>,
    },
    Paste {
        data: Vec<u8>,
        is_marked: bool,
    },
    Focus(c_int),
}

impl CallWithBytes<'_, '_> {
    fn call(self) -> c_int {
        // SAFETY: each pointer goes with the length of its slice, and is used only in this block.
        unsafe {
            match self {
                Self::Print {
                    terminal,
                    printed,
                    stop,
                } => {
                    let (start, len) = (printed.as_ptr(), printed.len());
                    let boundary = GHOSTTY_TERMINAL_BOUNDARY_OSC_END;
                    ghostty_terminal_vt_write_until(terminal, start, len, boundary, stop)
                }
                Self::Encode { input, bytes, len } => {
                    let (start, cap) = (bytes.as_mut_ptr(), bytes.len());
                    match input {
                        RawInput::Key {
                            encoder,
                            event,
                            text,
                        } => {
                            let (ptr, text_len) = (text.as_ptr(), text.len());
                            let text = RawString { ptr, len: text_len };
                            match ghostty_key_event_set_utf8(event.as_mut(), text) {
                                GHOSTTY_SUCCESS => ghostty_key_encoder_encode(
                                    encoder.as_mut(),
                                    event.as_ref(),
                                    start,
                                    cap,
                                    len,
                                ),
                                error => error,
                            }
                        }
                        RawInput::Mouse { encoder, event } => ghostty_mouse_encoder_encode(
                            encoder.as_mut(),
                            event.as_ref(),
                            start,
                            cap,
                            len,
                        ),
                        RawInput::Paste { data, is_marked } => {
                            let (data, data_len) = (data.as_mut_ptr(), data.len());
                            ghostty_paste_encode(data, data_len, *is_marked, start, cap, len)
                        }
                        RawInput::Focus(event) => ghostty_focus_encode(*event, start, cap, len),
                    }
                }
            }
        }
    }
}

unsafe extern "C" {
    safe fn ghostty_terminal_new(
        allocator: Option<&'static RawAllocator>,
        terminal: &mut Handle<RawTerminal>,
        columns: u16,
        rows: u16,
    ) -> c_int;
    safe fn ghostty_terminal_free(terminal: Handle<RawTerminal>);
    fn ghostty_terminal_set(of: *const RawTerminal, key: c_int, value: *mut c_void) -> c_int;
    fn ghostty_terminal_get(of: *const RawTerminal, key: c_int, value: *mut c_void) -> c_int;
    fn ghostty_terminal_vt_write_until(
        terminal: Option<&mut RawTerminal>,
        data: *const u8,
        len: usize,
        boundaries: u32,
        stop: &mut RawStop,
    ) -> c_int;
    safe fn ghostty_terminal_resize(
        terminal: Option<&mut RawTerminal>,
        columns: u16,
        rows: u16,
        cell_width: u32,
        cell_height: u32,
    ) -> c_int;
    safe fn ghostty_terminal_scroll_viewport(
        terminal: Option<&mut RawTerminal>,
        scroll: RawScroll,
    ) -> c_int;
    safe fn ghostty_terminal_grid_ref(
        terminal: Option<&RawTerminal>,
        point: RawPoint,
        found: &mut RawGridRef,
    ) -> c_int;
    safe fn ghostty_terminal_grid_ref_track(
        terminal: Option<&RawTerminal>,
        point: RawPoint,
        tracked: &mut Handle<RawTrackedPlace>,
    ) -> c_int;
    safe fn ghostty_terminal_point_from_grid_ref(
        terminal: Option<&RawTerminal>,
        grid_ref: &RawGridRef,
        tag: c_int,
        place: &mut RawPlace,
    ) -> c_int;
    safe fn ghostty_terminal_select_word(
        terminal: Option<&RawTerminal>,
        options: &RawWordOptions,
        found: &mut RawSelection,
    ) -> c_int;
    safe fn ghostty_terminal_select_line(
        terminal: Option<&RawTerminal>,
        options: &RawLineOptions,
        found: &mut RawSelection,
    ) -> c_int;
    safe fn ghostty_tracked_grid_ref_free(tracked: Handle<RawTrackedPlace>);
    safe fn ghostty_tracked_grid_ref_point(
        tracked: Option<&RawTrackedPlace>,
        tag: c_int,
        place: &mut RawPlace,
    ) -> c_int;
    safe fn ghostty_grid_ref_cell(grid_ref: &RawGridRef, cell: &mut RawCell) -> c_int;
    safe fn ghostty_grid_ref_row(grid_ref: &RawGridRef, row: &mut RawRow) -> c_int;
    fn ghostty_cell_get(of: RawCell, key: c_int, value: *mut c_void) -> c_int;
    fn ghostty_row_get(of: RawRow, key: c_int, value: *mut c_void) -> c_int;
    safe fn ghostty_formatter_terminal_new(
        allocator: Option<&'static RawAllocator>,
        formatter: &mut Handle<RawFormatter>,
        terminal: Option<&RawTerminal>,
    ) -> c_int;
    safe fn ghostty_formatter_free(formatter: Handle<RawFormatter>);
    fn ghostty_formatter_set(of: *const RawFormatter, key: c_int, value: *mut c_void) -> c_int;
    safe fn ghostty_formatter_format(
        formatter: Option<&mut RawFormatter>,
        writer: RawWriter,
    ) -> c_int;
    safe fn ghostty_render_state_new(
        allocator: Option<&'static RawAllocator>,
        state: &mut Handle<RawRenderState>,
    ) -> c_int;
    safe fn ghostty_render_state_free(state: Handle<RawRenderState>);
    safe fn ghostty_render_state_update(
        state: Option<&mut RawRenderState>,
        terminal: Option<&mut RawTerminal>,
    ) -> c_int;
    safe fn ghostty_render_state_clean(state: Option<&mut RawRenderState>) -> c_int;
    fn ghostty_render_state_get(of: *const RawRenderState, key: c_int, value: *mut c_void)
    -> c_int;
    safe fn ghostty_render_state_row_iterator_new(
        allocator: Option<&'static RawAllocator>,
        rows: &mut Handle<RawRows>,
    ) -> c_int;
    safe fn ghostty_render_state_row_iterator_free(rows: Handle<RawRows>);
    safe fn ghostty_render_state_row_iterator_next_dirty(
        rows: Option<&mut RawRows>,
        y: &mut u16,
    ) -> bool;
    fn ghostty_render_state_row_get(of: *const RawRows, key: c_int, value: *mut c_void) -> c_int;
    safe fn ghostty_render_state_row_cells_new(
        allocator: Option<&'static RawAllocator>,
        cells: &mut Handle<RawCells>,
    ) -> c_int;
    safe fn ghostty_render_state_row_cells_free(cells: Handle<RawCells>);
    safe fn ghostty_render_state_row_cells_next(cells: Option<&mut RawCells>) -> bool;
    fn ghostty_render_state_row_cells_get(
        of: *const RawCells,
        key: c_int,
        value: *mut c_void,
    ) -> c_int;
    safe fn ghostty_key_event_new(
        allocator: Option<&'static RawAllocator>,
        event: &mut Handle<RawKeyEvent>,
    ) -> c_int;
    safe fn ghostty_key_event_free(event: Handle<RawKeyEvent>);
    safe fn ghostty_key_event_set_action(event: Option<&mut RawKeyEvent>, action: c_int) -> c_int;
    safe fn ghostty_key_event_set_key(event: Option<&mut RawKeyEvent>, key: c_int) -> c_int;
    safe fn ghostty_key_event_set_mods(event: Option<&mut RawKeyEvent>, mods: u16) -> c_int;
    safe fn ghostty_key_event_set_consumed_mods(
        event: Option<&mut RawKeyEvent>,
        consumed_mods: u16,
    ) -> c_int;
    safe fn ghostty_key_event_set_unshifted_codepoint(
        event: Option<&mut RawKeyEvent>,
        unshifted_codepoint: u32,
    ) -> c_int;
    fn ghostty_key_event_set_utf8(event: Option<&mut RawKeyEvent>, text: RawString) -> c_int;
    safe fn ghostty_key_encoder_new(
        allocator: Option<&'static RawAllocator>,
        encoder: &mut Handle<RawKeyEncoder>,
    ) -> c_int;
    safe fn ghostty_key_encoder_free(encoder: Handle<RawKeyEncoder>);
    fn ghostty_key_encoder_set(of: *const RawKeyEncoder, key: c_int, value: *mut c_void) -> c_int;
    safe fn ghostty_key_encoder_set_from_terminal(
        encoder: Option<&mut RawKeyEncoder>,
        terminal: Option<&RawTerminal>,
    ) -> c_int;
    fn ghostty_key_encoder_encode(
        encoder: Option<&mut RawKeyEncoder>,
        event: Option<&RawKeyEvent>,
        bytes: *mut u8,
        cap: usize,
        len: &mut usize,
    ) -> c_int;
    safe fn ghostty_mouse_event_new(
        allocator: Option<&'static RawAllocator>,
        event: &mut Handle<RawMouseEvent>,
    ) -> c_int;
    safe fn ghostty_mouse_event_free(event: Handle<RawMouseEvent>);
    safe fn ghostty_mouse_event_set_action(
        event: Option<&mut RawMouseEvent>,
        action: c_int,
    ) -> c_int;
    safe fn ghostty_mouse_event_set_button(
        event: Option<&mut RawMouseEvent>,
        button: c_int,
    ) -> c_int;
    safe fn ghostty_mouse_event_set_mods(event: Option<&mut RawMouseEvent>, mods: u16) -> c_int;
    safe fn ghostty_mouse_event_set_position(
        event: Option<&mut RawMouseEvent>,
        position: RawMousePosition,
    ) -> c_int;
    safe fn ghostty_mouse_encoder_new(
        allocator: Option<&'static RawAllocator>,
        encoder: &mut Handle<RawMouseEncoder>,
    ) -> c_int;
    safe fn ghostty_mouse_encoder_free(encoder: Handle<RawMouseEncoder>);
    fn ghostty_mouse_encoder_set(
        of: *const RawMouseEncoder,
        key: c_int,
        value: *mut c_void,
    ) -> c_int;
    safe fn ghostty_mouse_encoder_set_from_terminal(
        encoder: Option<&mut RawMouseEncoder>,
        terminal: Option<&RawTerminal>,
    ) -> c_int;
    fn ghostty_mouse_encoder_encode(
        encoder: Option<&mut RawMouseEncoder>,
        event: Option<&RawMouseEvent>,
        bytes: *mut u8,
        cap: usize,
        len: &mut usize,
    ) -> c_int;
    fn ghostty_paste_encode(
        data: *mut u8,
        data_len: usize,
        is_marked: bool,
        bytes: *mut u8,
        cap: usize,
        len: &mut usize,
    ) -> c_int;
    fn ghostty_focus_encode(event: c_int, bytes: *mut u8, cap: usize, len: &mut usize) -> c_int;
}
