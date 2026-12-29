use super::*;
use crate::app::client::Incoming;
use crate::chat::live::Live;
use crate::hub::live::Click;
use crate::hub::model::{Overlay, Page, RulesPage, RulesRow, Section};
use clerse_protocol::{ChatRepos, Event, ItemState, Repo, RpcError, RulesGo};
use std::time::Duration;

const CLERSE: usize = 0;
const LINKED: usize = 1;
const REPO: usize = 2;
const CLOCK_STANDS: Duration = Duration::from_secs(3_600);

fn of(id: ProjectId, name: &str, rules_go: RulesGo) -> Project {
    Project {
        rules_go,
        ..project(id, name)
    }
}

fn hub(projects: &[Project]) -> Live {
    let mut l = Live::new("/home/me");
    l.started += CLOCK_STANDS;
    l.model.on_connected();
    l.model
        .on_response(&Call::ProjectList {}, Ok(json!(projects)));
    l.model.key("tab");
    l
}

fn asks(l: &mut Live) -> Vec<Call> {
    l.look(true);
    std::mem::take(&mut l.outbox)
}

fn open_rules(l: &mut Live) -> Vec<Call> {
    assert_eq!(l.model.menu_click(Click::Settings), []);
    assert_eq!(l.model.menu_click(Click::Section(Section::Rules)), []);
    asks(l)
}

fn page(l: &Live) -> RulesPage {
    let m = &l.model;
    let scene = crate::hub::live::scene(&m.menu_live(0), &m.menu);
    match scene.overlay {
        Some(Overlay::Settings(s)) => match s.page {
            Page::Rules(p) => p,
            p => panic!("{p:?}"),
        },
        o => panic!("{o:?}"),
    }
}

fn from(l: &Live) -> RulesRow {
    page(l).from.expect("a project")
}

fn row(id: ProjectId, name: &str, choice: usize) -> RulesRow {
    RulesRow {
        project_id: id,
        name: name.into(),
        choice: Some(choice),
        busy: false,
        open: false,
        lines: vec![],
        refused: false,
    }
}

fn set(project_id: ProjectId, rules_go: RulesGo) -> Call {
    Call::ProjectUpdate {
        project_id,
        collection_id: None,
        state: None,
        rules_go: Some(rules_go),
    }
}

fn repos(chat_id: NodeId, repos: &[(&str, Option<&str>)]) -> ChatRepos {
    let repo = |(path, why): &(&str, Option<&str>)| Repo {
        path: (*path).into(),
        there: true,
        not_linked: why.map(str::to_string),
    };
    ChatRepos {
        chat_id,
        repos: repos.iter().map(repo).collect(),
    }
}

#[test]
fn each_choice_of_where_rules_go_sends_one_update_and_shows_what_is_stored() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
    assert_eq!(open_rules(&mut m), []);
    assert_eq!(from(&m), row(1, "a", REPO));
    let picks = [
        (RulesGo::Clerse, CLERSE),
        (RulesGo::Linked, LINKED),
        (RulesGo::Repo, REPO),
    ];
    for (go, at) in picks {
        assert_eq!(m.model.menu_click(Click::RulesOpen(Some(1))), []);
        assert!(from(&m).open);
        assert_eq!(m.model.menu_click(Click::RulesPick(1, go)), [set(1, go)]);
        let busy = RulesRow {
            busy: true,
            ..row(1, "a", at)
        };
        assert_eq!(from(&m), busy, "{go:?}");
        assert_eq!(m.model.menu_click(Click::RulesOpen(Some(1))), []);
        assert!(!from(&m).open, "no menu while one is on its way");
        assert_eq!(m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse)), []);
        assert_eq!(from(&m), busy, "no second pick either");
        assert_eq!(asks(&mut m), [], "not stored yet");
        let next = m.model.on_response(&set(1, go), Ok(json!(of(1, "a", go))));
        assert_eq!(next, [], "{go:?}");
        let links = (go == RulesGo::Linked).then_some(Call::RepoList { project_id: 1 });
        assert_eq!(asks(&mut m), Vec::from_iter(links), "{go:?}");
        assert_eq!(asks(&mut m), [], "once");
        assert_eq!(from(&m), row(1, "a", at), "{go:?}");
        assert_eq!(m.model.menu_click(Click::RulesPick(1, go)), [], "it is so");
    }

    let mut again = hub(&[of(1, "a", RulesGo::Linked)]);
    assert_eq!(open_rules(&mut again), [Call::RepoList { project_id: 1 }]);
    assert_eq!(from(&again), row(1, "a", LINKED), "after a restart");
}

#[test]
fn a_refused_choice_of_where_rules_go_puts_the_old_one_back_and_says_why() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
    open_rules(&mut m);
    let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
    let why = RpcError::new(ErrorCode::Internal, "/home/me/.clerse/a: Permission denied");
    assert_eq!(m.model.on_response(&sent[0], Err(why)), []);
    let refused = RulesRow {
        lines: vec!["/home/me/.clerse/a: Permission denied".into()],
        refused: true,
        ..row(1, "a", REPO)
    };
    assert_eq!(from(&m), refused);
    assert_eq!(m.model.menu.toast_text(), None, "the row says it");
    m.model.apply(Event::ProjectUpdated {
        project: of(1, "a", RulesGo::Repo),
    });
    assert_eq!(from(&m), row(1, "a", REPO), "the reason was of the old row");
    let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
    let why = RpcError::new(ErrorCode::Internal, "/home/me/.clerse/a: Permission denied");
    m.model.on_response(&sent[0], Err(why));
    m.model.menu_click(Click::Dismiss);
    open_rules(&mut m);
    assert_eq!(from(&m), row(1, "a", REPO), "a reason is not kept");
    let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
    let why = RpcError::new(ErrorCode::Internal, "/home/me/.clerse/a: Permission denied");
    m.model.on_response(&sent[0], Err(why));

    let again = m.model.menu_click(Click::RulesPick(1, RulesGo::Repo));
    assert_eq!(again, [set(1, RulesGo::Repo)], "picking clears the reason");
    assert!(from(&m).lines.is_empty());
}

#[test]
fn where_rules_go_as_another_window_set_it_shows() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
    open_rules(&mut m);
    m.model.apply(Event::ProjectUpdated {
        project: of(1, "a", RulesGo::Clerse),
    });
    assert_eq!(from(&m), row(1, "a", CLERSE));
}

#[test]
fn a_lost_connection_ends_the_wait_for_where_rules_go() {
    type Lost = fn(&mut Model, &Call);
    let in_flight: [(&str, Lost); 2] = [
        ("written", |m, call| m.on_lost(1, call)),
        ("not written", |m, call| m.on_never_written(1, call)),
    ];
    for (how, lost) in in_flight {
        for is_back_at_once in [true, false] {
            let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
            open_rules(&mut m);
            let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
            assert!(from(&m).busy);
            lost(&mut m.model, &sent[0]);
            m.on_incoming(Incoming::Closed("gone".into()));
            if is_back_at_once {
                m.model.on_connected();
            }
            m.model.on_late();
            assert_eq!(from(&m), row(1, "a", REPO), "{how}, {is_back_at_once}");
            assert_eq!(m.model.menu_click(Click::RulesOpen(Some(1))), []);
            assert!(from(&m).open, "{how}, {is_back_at_once}");
        }
    }
}

#[test]
fn a_pick_of_where_rules_go_without_a_connection_does_not_wait() {
    for is_late in [false, true] {
        let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
        open_rules(&mut m);
        m.on_incoming(Incoming::Closed("gone".into()));
        if is_late {
            m.model.on_late();
        }
        let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
        assert_eq!(sent, [set(1, RulesGo::Clerse)]);
        m.ask(sent);
        m.model.on_connected();
        assert_eq!(from(&m), row(1, "a", REPO), "late: {is_late}");
        let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
        assert_eq!(sent, [set(1, RulesGo::Clerse)], "late: {is_late}");
    }
}

#[test]
fn why_a_repo_has_no_link_shows_also_when_another_window_links_it() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
    assert_eq!(open_rules(&mut m), []);
    m.model.apply(Event::ProjectUpdated {
        project: of(1, "a", RulesGo::Linked),
    });
    let list = Call::RepoList { project_id: 1 };
    assert_eq!(asks(&mut m), std::slice::from_ref(&list));
    let not_tried_yet = json!([repos(5, &[("/w/docs", None)])]);
    m.model.on_response(&list, Ok(not_tried_yet));
    assert_eq!(from(&m), row(1, "a", LINKED));
    assert_eq!(asks(&mut m), []);

    m.started -= CLOCK_STANDS + Duration::from_secs(5);
    m.look(false);
    assert_eq!(std::mem::take(&mut m.outbox), std::slice::from_ref(&list));
    let own = "it has its own CLAUDE.local.md";
    let tried = json!([repos(5, &[("/w/docs", Some(own))])]);
    m.model.on_response(&list, Ok(tried));
    let with = RulesRow {
        lines: vec![format!("No link in docs: {own}.")],
        ..row(1, "a", LINKED)
    };
    assert_eq!(from(&m), with);
}

#[test]
fn the_rules_page_shows_the_project_under_the_cursor_and_the_other_active_ones() {
    let archived = Project {
        state: ItemState::Archived,
        ..of(3, "old", RulesGo::Repo)
    };
    let mut m = hub(&[
        of(1, "a", RulesGo::Repo),
        of(2, "b", RulesGo::Clerse),
        archived,
    ]);
    m.model.menu.ws = Some(2);
    open_rules(&mut m);
    let want = RulesPage {
        from: Some(row(2, "b", CLERSE)),
        others: vec![row(1, "a", REPO)],
    };
    assert_eq!(page(&m), want);
}

#[test]
fn settings_opened_from_a_canvas_show_its_project_first() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo), of(2, "b", RulesGo::Repo)]);
    m.model.menu.ws = Some(2);
    m.model.menu.alone = true;
    open_rules(&mut m);
    assert_eq!(from(&m), row(1, "a", REPO));
}

#[test]
fn why_a_repo_has_no_link_stands_under_its_linked_project() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo), of(2, "b", RulesGo::Linked)]);
    let here = json!([node(5, None, Role::User)]);
    m.model
        .on_response(&Call::NodeList { project_id: 1 }, Ok(here));
    let of_a = Call::RepoList { project_id: 1 };
    let mine = json!([repos(5, &[("/w/a", None)])]);
    m.model.on_response(&of_a, Ok(mine));
    assert_eq!(asks(&mut m), [], "only while the page shows");
    assert_eq!(open_rules(&mut m), [Call::RepoList { project_id: 2 }]);
    let own = "it has its own CLAUDE.local.md";
    let listed = [
        repos(5, &[("/w/docs", Some(own)), ("/w/api", None)]),
        repos(6, &[("/w/docs", Some(own))]),
        repos(7, &[("/x/docs", Some("git finds no repository here"))]),
    ];
    let of_b = Call::RepoList { project_id: 2 };
    m.model.on_response(&of_b, Ok(json!(listed)));
    let lines = vec![
        format!("No link in w/docs: {own}."),
        "No link in x/docs: git finds no repository here.".into(),
    ];
    let with = RulesRow {
        lines,
        ..row(2, "b", LINKED)
    };
    assert_eq!(page(&m).others, [with]);
    let kept = m.model.repos_of(5).map(|r| r[0].path.as_str());
    assert_eq!(kept, Some("/w/a"), "the open project's list stays");
    assert_eq!(from(&m), row(1, "a", REPO));

    m.model.apply(Event::ProjectUpdated {
        project: of(2, "b", RulesGo::Clerse),
    });
    assert_eq!(page(&m).others, [row(2, "b", CLERSE)], "no link is wanted");
}

#[test]
fn a_where_rules_go_refusal_after_the_page_closed_is_still_told() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
    open_rules(&mut m);
    let sent = m.model.menu_click(Click::RulesPick(1, RulesGo::Clerse));
    m.model.menu_click(Click::Dismiss);
    let why = RpcError::new(ErrorCode::Internal, "no room");
    m.model.on_response(&sent[0], Err(why));
    assert_eq!(m.model.menu.toast_text(), Some("No room"));
    assert_eq!(open_rules(&mut m), []);
    assert_eq!(from(&m), row(1, "a", REPO), "not waiting any more");
}

#[test]
fn escape_shuts_the_choice_of_where_rules_go_before_the_settings() {
    let mut m = hub(&[of(1, "a", RulesGo::Repo)]);
    open_rules(&mut m);
    for shut in [Click::Dismiss, Click::RulesOpen(None)] {
        m.model.menu_click(Click::RulesOpen(Some(1)));
        m.model.menu_click(shut);
        assert_eq!(from(&m), row(1, "a", REPO));
    }
    m.model.menu_click(Click::RulesOpen(Some(1)));
    m.model.key("escape");
    assert_eq!(from(&m), row(1, "a", REPO));
}
