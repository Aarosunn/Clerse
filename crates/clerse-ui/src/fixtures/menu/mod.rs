use crate::hub::live::Live;
use crate::hub::model::*;
use clerse_protocol::ProjectId;

mod hub;

pub fn load(name: &str) -> Option<MenuScene> {
    if let Some(base) = name.strip_suffix("-collapsed") {
        let mut sc = load(base)?;
        sc.screen.as_mut()?.shell.sidebar.collapsed = true;
        return Some(sc);
    }
    hub::load(name)
}

pub(crate) fn open_canvas(l: &mut Live, project: ProjectId) {
    let nodes = (l.nodes.snapshots.to_mut())
        .remove(&project)
        .expect("a canvas to open");
    l.nodes.on_canvas = Some((project, nodes.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_a_second_cursor() {
        let mut sc = load("hub-list").unwrap();
        assert_eq!(sc.validate(), Ok(()));
        let table = &mut sc.screen.as_mut().unwrap().main.table;
        let mut rows = table.groups.iter_mut().flat_map(|g| &mut g.rows);
        rows.find(|r| !r.cursor).unwrap().cursor = true;
        assert!(sc.validate().is_err());
    }
}
