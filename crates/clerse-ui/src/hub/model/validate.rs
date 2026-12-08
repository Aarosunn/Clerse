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
        if self.columns.is_empty() || self.sorted >= self.columns.len() {
            return Err(format!("{what}: bad columns"));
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
            Main::Organize(o) => {
                out.extend(o.table.rows().filter(|r| r.cursor).map(|r| r.name.clone()))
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
                head_is("All workspaces", &h.table_head, h.table.rows().count())?;
                for p in &h.pickups {
                    filled("pickup title", &p.title)?;
                    filled("pickup workspace", &p.workspace)?;
                }
                h.table.validate("home table")
            }
            Main::Organize(o) => {
                let marked = o.table.rows().filter(|r| r.marked).count();
                same("selection bar", o.selection.count, marked)?;
                head_is("All workspaces", &o.head, o.table.rows().count())?;
                btns("selection actions", &o.selection.actions)?;
                o.table.validate("organize table")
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
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Side::Move(m) => out.extend(
                m.collections
                    .iter()
                    .filter(|c| c.cursor)
                    .map(|c| c.name.clone()),
            ),
            Side::Workspace(w) => {
                out.extend(w.recent.iter().filter(|t| t.cursor).map(|t| t.name.clone()))
            }
            Side::Request(_) => {}
        }
    }

    fn validate(&self, main: &Main) -> Result<(), String> {
        match self {
            Side::Workspace(w) => {
                filled("workspace title", &w.title)?;
                btns("workspace footer", &w.footer)?;
                if w.tabs.selected >= w.tabs.items.len() {
                    return Err("workspace tabs: selected out of range".into());
                }
                Ok(())
            }
            Side::Move(m) => {
                same("Move N workspaces", digits(&m.title), m.items.len())?;
                // "School after the move 4": the whole list is shown.
                head_is("after the move", &m.after_head, m.after.len())?;
                btns("move footer", &m.footer)?;
                // The moved workspaces are the marked rows of the table behind.
                if let Main::Organize(o) = main {
                    let marked: Vec<&str> = o
                        .table
                        .rows()
                        .filter(|r| r.marked)
                        .map(|r| r.name.as_str())
                        .collect();
                    let items: Vec<&str> = m.items.iter().map(|i| i.0.as_str()).collect();
                    if marked != items {
                        return Err("move items differ from the marked rows".into());
                    }
                }
                Ok(())
            }
            Side::Request(r) => {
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
    }
}

impl Overlay {
    fn cursors(&self, out: &mut Vec<String>) {
        match self {
            Overlay::Palette(p) => out.extend(
                p.groups
                    .iter()
                    .flat_map(|g| &g.rows)
                    .filter(|r| r.cursor)
                    .map(|r| r.label.clone()),
            ),
            Overlay::Settings(s) => {
                if s.timeout.focused {
                    out.push(s.timeout.label.clone());
                }
                if let Some(m) = s.model.as_ref().filter(|m| m.focused) {
                    out.push(m.label.clone());
                }
            }
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            Overlay::Palette(p) => {
                let rows: Vec<&PaletteRow> = p.groups.iter().flat_map(|g| &g.rows).collect();
                same("palette matches", p.matches, rows.len())?;
                for r in rows {
                    filled("palette label", &r.label)?;
                    if let Some((a, b)) = r.matched {
                        let m = r.label.get(a..b).unwrap_or("");
                        if !m.eq_ignore_ascii_case(&p.typed) {
                            return Err(format!("{}: matched range is {m:?}", r.label));
                        }
                    }
                }
                Ok(())
            }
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
        }
    }
}

impl MenuScene {
    /// Labels of every cursor element (solid accent; the settings card's outline counts).
    pub fn cursors(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(s) = &self.screen {
            s.main.cursors(&mut out);
            if let Some(side) = &s.side {
                side.cursors(&mut out);
            }
        }
        if let Some(o) = &self.overlay {
            o.cursors(&mut out);
        }
        out
    }

    pub fn validate(&self) -> Result<(), String> {
        match (&self.screen, &self.overlay, self.backdrop) {
            (Some(_), None, Backdrop::None)
            | (None, Some(_), Backdrop::Canvas1 | Backdrop::Menu1 | Backdrop::Live)
            | (Some(_), Some(_), Backdrop::Live) => {}
            _ => return Err("a scene is a screen, or an overlay over a backdrop".into()),
        }
        // The sidebar's "New" button is solid brick on every screen by the owner's request (run 5,
        // Q2): it is chrome, not a cursor, so `cursors()` does not count it.
        let c = self.cursors();
        if c.len() != 1 {
            return Err(format!("expected one cursor, found {}: {c:?}", c.len()));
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
            let current = rows().filter(|n| n.current).count();
            if current != 1 {
                return Err(format!("sidebar needs one current row, found {current}"));
            }
            filled("status location", &sh.status.location)?;
            s.main.validate()?;
            if let Some(side) = &s.side {
                side.validate(&s.main)?;
            }
        }
        if let Some(o) = &self.overlay {
            o.validate()?;
        }
        Ok(())
    }
}
