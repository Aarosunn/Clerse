//! `validate`: the checks every menu scene passes (fixtures and live).

use super::*;

fn same(what: &str, shown: u32, rows: usize) -> Result<(), String> {
    if shown as usize == rows {
        Ok(())
    } else {
        Err(format!("{what}: label says {shown}, {rows} rows"))
    }
}

fn filled(what: &str, s: &str) -> Result<(), String> {
    if s.is_empty() {
        Err(format!("empty {what}"))
    } else {
        Ok(())
    }
}

fn head_is(what: &str, h: &Head, rows: usize) -> Result<(), String> {
    filled(what, &h.label)?;
    same(what, h.count.unwrap_or(0), rows)
}

fn btns(what: &str, bs: &[Btn]) -> Result<(), String> {
    if bs.is_empty() {
        return Err(format!("no {what}"));
    }
    for b in bs {
        filled(what, &b.label)?;
        filled(what, &b.key)?;
    }
    Ok(())
}

impl WsTable {
    fn validate(&self, what: &str) -> Result<(), String> {
        if self.columns.is_empty() {
            return Err(format!("{what}: no columns"));
        }
        for r in self.rows() {
            filled("workspace name", &r.name)?;
            filled("workspace collection", &r.collection)?;
        }
        for g in &self.groups {
            if let Some((l, n)) = &g.header {
                same(&format!("{what} group {l}"), *n, g.rows.len())?;
            }
        }
        Ok(())
    }
}

impl Home {
    fn cursors(&self, out: &mut Vec<String>) {
        out.extend(
            self.table
                .rows()
                .filter(|r| r.cursor)
                .map(|r| r.name.clone()),
        )
    }

    fn validate(&self) -> Result<(), String> {
        filled("home title", &self.title)?;
        head_is("home list", &self.table_head, self.table.rows().count())?;
        // An empty list says why, and only an empty one does.
        if self.empty.is_some() != (self.table.rows().count() == 0) {
            return Err(format!(
                "home list: {} rows with empty state {:?}",
                self.table.rows().count(),
                self.empty
            ));
        }
        if let Some(e) = &self.empty {
            filled("empty message", &e.message)?;
        }
        self.table.validate("home table")
    }
}

impl Waiting {
    fn validate(&self) -> Result<(), String> {
        filled("waiting title", &self.title)?;
        // The count beside the title is the rows', blank at zero.
        let n = self.rows.len();
        if self.count != (n > 0).then_some(n as u32) {
            return Err(format!("waiting: count {:?}, {n} rows", self.count));
        }
        // An empty list says so, and only an empty one does.
        if self.empty.is_some() != (n == 0) {
            return Err(format!(
                "waiting: {n} rows with empty state {:?}",
                self.empty
            ));
        }
        for r in &self.rows {
            filled("waiting row text", &r.text)?;
            filled("waiting row clock", &r.clock)?;
            if let Some(o) = &r.open {
                btns("waiting buttons", &o.buttons)?;
                if let Some(c) = &o.bar
                    && !(0.0..=1.0).contains(&c.fraction)
                {
                    return Err("countdown fraction outside 0..1".into());
                }
            }
        }
        if let Some(k) = &self.keys {
            filled("keys sheet title", &k.title)?;
        }
        Ok(())
    }
}

impl Overlay {
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Overlay::Settings(s) => {
                if s.timeout.focused {
                    out.push(s.timeout.label.clone());
                }
                if let Some(m) = s.model.as_ref().filter(|m| m.focused) {
                    out.push(m.label.clone());
                }
            }
            // The selected row is the open one (its header is the accent).
            Overlay::Waiting(w) => out.extend(
                w.rows
                    .iter()
                    .filter(|r| r.open.is_some())
                    .map(|r| r.text.clone()),
            ),
        }
    }

    /// The sheet has nothing to point at: an empty Waiting.
    fn nothing(&self) -> bool {
        matches!(self, Overlay::Waiting(w) if w.rows.is_empty())
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Overlay::Settings(s) => {
                let t = &s.timeout;
                if t.min >= t.max || !(t.min..=t.max).contains(&t.value) {
                    return Err("slider value outside its range".into());
                }
                if s.nav.iter().filter(|n| n.current).count() != 1 {
                    return Err("settings nav needs one current page".into());
                }
                filled("settings title", &s.title)?;
                for t in &s.toggles {
                    filled("toggle label", &t.label)?;
                }
                Ok(())
            }
            Overlay::Waiting(w) => w.validate(),
        }
    }
}

impl MenuScene {
    /// Labels of every cursor element (solid accent; the settings card's outline counts).
    pub fn cursors(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(s) = &self.screen {
            s.main.cursors(&mut out);
        }
        if let Some(o) = &self.overlay {
            o.cursors(&mut out);
        }
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        match (&self.screen, &self.overlay, self.backdrop) {
            (Some(_), None, Backdrop::None)
            | (None, Some(_), Backdrop::Menu1)
            | (Some(_), Some(_), Backdrop::Live) => {}
            _ => return Err("a scene is a screen, or an overlay over a backdrop".into()),
        }
        // The sidebar's "New" button is solid brick on every screen by the owner's request (run 5,
        // Q2): it is chrome, not a cursor, so `cursors()` does not count it. A list with no row
        // (its empty state) and no sheet over it has nothing to point at, nor has an empty
        // Waiting (the list behind a sheet never has the cursor).
        let c = self.cursors();
        let nothing = match &self.overlay {
            Some(o) => o.nothing(),
            None => matches!(&self.screen, Some(s) if s.main.empty.is_some()),
        };
        if c.len() != usize::from(!nothing) {
            return Err(format!(
                "expected {} cursor, found {}: {c:?}",
                usize::from(!nothing),
                c.len()
            ));
        }
        if let Some(s) = &self.screen {
            let sh = &s.shell;
            filled("search placeholder", &sh.top.search_placeholder)?;
            let rows = || {
                let sb = &sh.sidebar;
                sb.nav
                    .iter()
                    .chain(&sb.collections)
                    .chain(std::iter::once(&sb.waiting))
            };
            for n in rows() {
                filled("sidebar label", &n.label)?;
            }
            // Home's location is one row (Recent, Archive or a collection); Waiting is never
            // current (hub-spec 2), not even with its sheet open.
            let current = rows().filter(|n| n.current).count();
            if current != 1 || sh.sidebar.waiting.current {
                return Err(format!(
                    "sidebar needs 1 current row, found {current} (Waiting current: {})",
                    sh.sidebar.waiting.current
                ));
            }
            filled("status location", &sh.status.location)?;
            s.main.validate()?;
        }
        if let Some(o) = &self.overlay {
            o.validate()?;
        }
        Ok(())
    }
}
