use super::super::tests::node;
use super::*;

#[test]
fn closed_chats_are_listed_the_last_used_first() {
    let mut m = Model::new("/p");
    m.project = Some(1);
    let mut chat = |id, parent, off, title: Option<&str>| {
        let role = if parent == 0 {
            Role::User
        } else {
            Role::Assistant
        };
        let mut n = node(id, Some(parent).filter(|p| *p > 0), role);
        n.content.off_canvas = off;
        n.content.title = title.map(Into::into);
        m.nodes.push(n);
    };
    chat(1, 0, false, Some("open"));
    chat(2, 0, true, Some("older"));
    chat(3, 0, true, Some("used last"));
    chat(4, 0, true, None);
    chat(9, 3, false, None);
    chat(5, 0, true, Some("in the archive"));
    m.nodes.last_mut().unwrap().content.state = ItemState::Archived;
    let listed = m.away().closed;
    let says: Vec<_> = (listed.iter()).map(|c| (c.chat, &c.title[..])).collect();
    assert_eq!(says, [(3, "used last"), (4, "New chat"), (2, "older")]);
}
