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

impl Main {
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Main::Home(h) => {
                out.extend(h.table.rows().filter(|r| r.cursor).map(|r| r.name.clone()))
            }
            Main::Inbox(i) => out.extend(
                i.pending
                    .iter()
                    .filter(|r| r.cursor)
                    .map(|r| r.command.clone()),
            ),
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Main::Home(h) => {
                filled("home title", &h.title)?;
                head_is("home list", &h.table_head, h.table.rows().count())?;
                // An empty list says why, and only an empty one does.
                if h.empty.is_some() != (h.table.rows().count() == 0) {
                    return Err(format!(
                        "home list: {} rows with empty state {:?}",
                        h.table.rows().count(),
                        h.empty
                    ));
                }
                if let Some(e) = &h.empty {
                    filled("empty message", &e.message)?;
                }
                h.table.validate("home table")
            }
            Main::Inbox(i) => {
                head_is("Waiting on you", &i.head, i.pending.len())?;
                head_is("Decided today", &i.decided_head, i.decided.len())?;
                let all = i.filters.first().and_then(|k| k.count).unwrap_or(0);
                let rest: u32 = i.filters.iter().skip(1).filter_map(|k| k.count).sum();
                if all != rest {
                    return Err(format!(
                        "inbox filters: All {all}, the others sum to {rest}"
                    ));
                }
                // All lists every pending request; a kind chip lists only its own.
                if i.filters.first().is_some_and(|c| c.selected) {
                    same("All filter", all, i.pending.len())?;
                }
                for p in &i.pending {
                    filled("pending command", &p.command)?;
                    filled("pending time", &p.left)?;
                }
                for d in &i.decided {
                    filled("decided command", &d.command)?;
                }
                Ok(())
            }
        }
    }
}

impl Side {
    fn validate(&self) -> Result<(), String> {
        let Side::Request(r) = self;
        filled("request title", &r.title)?;
        filled("request command", &r.command)?;
        if !(0.0..=1.0).contains(&r.fraction) {
            return Err("countdown fraction outside 0..1".into());
        }
        head_is("Changes in this chat", &r.changes_head, r.changes.len())?;
        head_is("Earlier in this chat", &r.earlier_head, r.earlier.len())?;
        for row in &r.buttons {
            btns("decision buttons", row)?;
        }
        Ok(())
    }
}

impl Overlay {
    /// The focused setting row, or else the current section: the sheet always holds one cursor.
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Overlay::Settings(s) => {
                let mut row = vec![];
                if let Page::Permissions(p) = &s.page {
                    if p.timeout.focused {
                        row.push(p.timeout.label.clone());
                    }
                    if p.when_passes.focused {
                        row.push(p.when_passes.label.clone());
                    }
                    if let Some(m) = p.model.as_ref().filter(|m| m.focused) {
                        row.push(m.label.clone());
                    }
                    row.extend(p.rules.iter().filter(|r| r.focused).map(|r| r.tool.clone()));
                } else if let Page::Usage(u) = &s.page
                    && u.focused
                {
                    row.push(u.provider.clone());
                }
                if row.is_empty() {
                    row.extend(
                        s.nav
                            .iter()
                            .map(|(_, n)| n)
                            .filter(|n| n.current)
                            .map(|n| n.label.clone()),
                    );
                }
                out.extend(row);
            }
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Overlay::Settings(s) => {
                if let Page::Permissions(p) = &s.page {
                    let t = &p.timeout;
                    if t.min >= t.max || !(t.min..=t.max).contains(&t.value) {
                        return Err("slider value outside its range".into());
                    }
                    let w = &p.when_passes;
                    if w.selected >= w.options.len() || w.open.is_some_and(|c| c >= w.options.len())
                    {
                        return Err("dropdown option out of its list".into());
                    }
                    if p.rules.iter().any(|r| r.leaving && r.focused) {
                        return Err("a removed rule cannot hold the cursor".into());
                    }
                    for r in &p.rules {
                        filled("rule tool", &r.tool)?;
                    }
                } else if let Page::Usage(u) = &s.page {
                    filled("usage provider", &u.provider)?;
                    for r in &u.rows {
                        filled("usage label", &r.label)?;
                        if r.percent > 100 {
                            return Err("usage percent over 100".into());
                        }
                    }
                } else if let Page::Cost(c) = &s.page
                    && !c.empty
                {
                    filled("cost total", &c.total)?;
                    if c.days.is_empty() {
                        return Err("non-empty cost page needs daily bars".into());
                    }
                    for cell in &c.token_cells {
                        filled("cost token label", &cell.label)?;
                        filled("cost token value", &cell.value)?;
                    }
                    for r in &c.rows {
                        filled("cost row name", &r.name)?;
                        filled("cost row cost", &r.cost)?;
                        filled("cost row tokens", &r.tokens)?;
                    }
                }
                if s.nav.iter().filter(|(_, n)| n.current).count() != 1 {
                    return Err("settings nav needs one current page".into());
                }
                filled("settings title", &s.title)?;
                Ok(())
            }
        }
    }
}

impl MenuScene {
    /// Labels of every cursor element (solid accent; the settings card's outline counts).
    pub fn cursors(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(s) = &self.screen {
            // (The request pane has no cursor of its own: the pending list holds it.)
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
        // (its empty state) and no sheet over it has nothing to point at.
        let c = self.cursors();
        let nothing = self.overlay.is_none()
            && matches!(&self.screen, Some(Screen { main: Main::Home(h), .. }) if h.empty.is_some());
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
            // current (hub-spec 2), so over the inbox no row is.
            let current = rows().filter(|n| n.current).count();
            let want = match s.main {
                Main::Inbox(_) => 0,
                _ => 1,
            };
            if current != want || sh.sidebar.waiting.current {
                return Err(format!(
                    "sidebar needs {want} current row, found {current} (Waiting current: {})",
                    sh.sidebar.waiting.current
                ));
            }
            filled("status location", &sh.status.location)?;
            s.main.validate()?;
            if let Some(side) = &s.side {
                side.validate()?;
            }
        }
        if let Some(o) = &self.overlay {
            o.validate()?;
        }
        Ok(())
    }
}
