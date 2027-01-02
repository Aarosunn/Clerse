use super::*;
use crate::data::store::{Kind, Thing};
use crate::features::missed::{Asked, as_it_is, since};
use clerse_protocol::{Aside, CatchUp, Place, ReadUpTo, Resumed};
use proptest::prelude::*;
use std::collections::BTreeMap;

const MORE_THAN_IS_KEPT: usize = 20;
const ALL: usize = 2 * EVENTS_KEPT;

#[derive(Clone, Debug)]
enum Step {
    Says(usize, usize),
    Ends(usize),
    IsNoText(usize),
    Asks { canvas: usize, opens: bool },
    Answered { is_readable: bool },
    Reads { lines: usize, is_readable: bool },
}

use Step::*;

const ANSWERED: Step = Answered { is_readable: true };

fn opens(canvas: usize) -> Step {
    Asks {
        canvas,
        opens: true,
    }
}

enum Speaker {
    Reply(Reply),
    Aside(Aside),
}

impl Speaker {
    fn thing(&self) -> Thing {
        match self {
            Self::Reply(reply) => Thing::of(Kind::Node, reply.node.id),
            Self::Aside(aside) => Thing::of(Kind::Aside, aside.id),
        }
    }

    fn says(&mut self, app: &App, piece: &str) {
        let aside = match self {
            Self::Reply(reply) => return reply.says(piece),
            Self::Aside(aside) => aside,
        };
        let offset = Some(aside.content.text.len() as u32);
        aside.content.text += piece;
        (app.store).append_live_aside(aside.id, piece, &aside.content.text);
        let event = Event::AsideDelta {
            aside_id: aside.id,
            text: piece.into(),
            offset,
        };
        app.emit(aside.project_id, event);
    }

    fn ends(mut self, app: &App) {
        match &mut self {
            Self::Reply(reply) => reply.ends(),
            Self::Aside(aside) => {
                aside.status = NodeStatus::Done;
                app.store.save_aside(aside).unwrap();
                let aside = aside.clone();
                app.emit(aside.project_id, Event::AsideUpdated { aside });
            }
        }
    }
}

type Texts = BTreeMap<Thing, (String, NodeStatus)>;

fn take(texts: &mut Texts, event: &Event) {
    let (thing, text, offset) = match event {
        Event::NodeCreated { node } | Event::NodeUpdated { node } => {
            let now = (node.content.text.clone(), node.status);
            texts.insert(Thing::of(Kind::Node, node.id), now);
            return;
        }
        Event::AsideUpdated { aside } => {
            let now = (aside.content.text.clone(), aside.status);
            texts.insert(Thing::of(Kind::Aside, aside.id), now);
            return;
        }
        Event::AssistantDelta {
            node_id,
            text,
            offset,
        } => (Thing::of(Kind::Node, *node_id), text, offset),
        Event::AsideDelta {
            aside_id,
            text,
            offset,
        } => (Thing::of(Kind::Aside, *aside_id), text, offset),
        Event::NodeDeleted { .. } | Event::ProjectActivity { .. } => return,
        other => panic!("{other:?}"),
    };
    if let Some((have, _)) = texts.get_mut(&thing)
        && let Some(had) = have.len().checked_sub(offset.unwrap() as usize)
    {
        have.push_str(text.get(had..).unwrap_or_default());
    }
}

struct Answer {
    canvas: usize,
    opens: bool,
    is_first: bool,
    resumed: Resumed,
    missed: Vec<EventMsg>,
}

struct Talk {
    dir: tempfile::TempDir,
    app: Arc<App>,
    canvases: [(ProjectId, NodeId); 2],
    speakers: [Option<Speaker>; 4],
    told: [Vec<Thing>; 2],
    rx: Option<Events>,
    slow: Slow,
    asked: Option<Answer>,
    open: Option<usize>,
    common: Place,
    places: [Place; 2],
    last: u64,
    has: Texts,
    cuts: usize,
}

impl Talk {
    fn begins() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (app, project, message, _) = with_chat(&dir);
        let other = app.store.add_project("/p/other", "other").unwrap().id;
        let (role, done) = (clerse_protocol::Role::User, NodeStatus::Done);
        let asks = (app.store).insert_node(other, None, role, done, Default::default());
        let its_message = asks.unwrap().id;
        let here = app.stands_at();
        Self {
            dir,
            canvases: [(project, message), (other, its_message)],
            speakers: Default::default(),
            told: Default::default(),
            rx: Some(app.events.subscribe()),
            slow: Slow::default(),
            asked: None,
            open: None,
            common: here.clone(),
            places: [here.clone(), here],
            last: 0,
            has: Texts::new(),
            cuts: 0,
            app,
        }
    }

    fn is_cut(&mut self) {
        self.cuts += 1;
        self.rx = Some(self.app.events.subscribe());
        self.slow = Slow::default();
        (self.asked, self.open, self.last) = (None, None, 0);
    }

    async fn takes_in(&mut self) {
        let is_cut = tokio::select! {
            biased;
            _ = self.slow.while_nobody_reads(&mut self.rx) => true,
            () = all_taken_in(&self.app) => false,
        };
        if is_cut {
            self.is_cut();
        }
    }

    fn speaker(&mut self, slot: usize) -> Speaker {
        if let Some(speaks) = self.speakers[slot].take() {
            return speaks;
        }
        let canvas = slot % 2;
        let (project, message) = self.canvases[canvas];
        let speaker = match slot < 2 {
            true => {
                let reply = Reply::begins(&self.app, project, message);
                let node = reply.node.clone();
                self.app.emit(project, Event::NodeCreated { node });
                Speaker::Reply(reply)
            }
            false => {
                let store = &self.app.store;
                let aside = store.insert_aside(project, Some(message), None, "why");
                let aside = aside.unwrap();
                let told = aside.clone();
                self.app.emit(project, Event::AsideUpdated { aside: told });
                Speaker::Aside(aside)
            }
        };
        self.told[canvas].push(speaker.thing());
        speaker
    }

    fn asks(&mut self, canvas: usize, opens: bool) {
        let is_first = self.open.is_none();
        let opens = opens || is_first;
        let project_id = self.canvases[canvas].0;
        let asked = Asked {
            project_id: opens.then_some(project_id),
            common: is_first.then(|| self.common.clone()),
            projects: vec![ReadUpTo {
                project_id,
                after: self.places[canvas].clone(),
            }],
        };
        let (resumed, missed) = since(&self.app, asked).unwrap();
        assert_eq!(resumed.projects[0].is, CatchUp::Missed);
        self.asked = Some(Answer {
            canvas,
            opens,
            is_first,
            resumed,
            missed,
        });
    }

    fn answered(&mut self) {
        let Some(answer) = self.asked.take() else {
            return;
        };
        let at = answer.resumed.at;
        let open = self.open.map(|canvas| self.canvases[canvas].0);
        let before = self.slow.before(self.rx.as_mut(), &self.app, at.n, open);
        let Ok(before) = before else {
            return self.is_cut();
        };
        for event in before {
            assert!(event.n.unwrap() <= at.n, "it waits for the answer");
            self.hears(&event);
        }
        for event in &answer.missed {
            take(&mut self.has, &event.event);
        }
        self.last = at.n;
        if answer.is_first {
            self.common = at.clone();
        }
        self.places[answer.canvas] = at;
        if answer.opens {
            self.open = Some(answer.canvas);
        }
    }

    fn hears(&mut self, event: &EventMsg) {
        let n = event.n.unwrap();
        assert!(n > self.last, "{n} after {}", self.last);
        self.last = n;
        self.common.n = n;
        if let Some(open) = self.open {
            self.places[open].n = n;
        }
        take(&mut self.has, &event.event);
    }

    async fn reads(&mut self, lines: usize) {
        if self.asked.is_some() {
            return;
        }
        for _ in 0..lines {
            let Some(open) = self.open else {
                return;
            };
            let to = Some(self.canvases[open].0);
            let next = tokio::select! {
                biased;
                next = self.slow.next(&mut self.rx, &self.app, to) => next,
                () = std::future::ready(()) => return,
            };
            match next {
                Next::Event(event) => self.hears(&event),
                Next::Missed(_) => self.is_cut(),
                Next::Closed => panic!("the daemon runs"),
            }
        }
    }

    fn is_readable(&self, is: bool) {
        let db = rusqlite::Connection::open(self.dir.path().join("clerse.db")).unwrap();
        for table in ["nodes", "asides"] {
            let (from, to) = match is {
                true => (format!("{table}_away"), table.to_owned()),
                false => (table.to_owned(), format!("{table}_away")),
            };
            let sql = format!("ALTER TABLE {from} RENAME TO {to}");
            db.execute_batch(&sql).unwrap();
        }
    }

    async fn goes_on(&mut self, step: Step) {
        match step {
            Says(slot, pieces) => {
                let mut speaker = self.speaker(slot);
                for at in 0..pieces {
                    speaker.says(&self.app, &format!("{at} "));
                    self.takes_in().await;
                }
                self.speakers[slot] = Some(speaker);
            }
            Ends(slot) => self.speaker(slot).ends(&self.app),
            IsNoText(canvas) => {
                let event = Event::NodeDeleted { node_id: -1 };
                self.app.emit(self.canvases[canvas].0, event);
            }
            Asks { canvas, opens } => {
                self.answered();
                self.asks(canvas, opens);
            }
            Answered { is_readable: true } => self.answered(),
            Answered { .. } => {
                self.is_readable(false);
                self.answered();
                self.is_readable(true);
            }
            Reads {
                lines,
                is_readable: true,
            } => self.reads(lines).await,
            Reads { lines, .. } => {
                self.is_readable(false);
                self.reads(lines).await;
                self.is_readable(true);
            }
        }
        self.takes_in().await;
    }

    async fn has_all_of(&mut self, canvas: usize) {
        while self.open != Some(canvas) {
            self.asks(canvas, true);
            self.answered();
            self.reads(ALL).await;
        }
        for thing in &self.told[canvas] {
            let mut stored = Texts::new();
            for event in as_it_is(&self.app, *thing).unwrap() {
                take(&mut stored, &event.event);
            }
            assert_eq!(self.has.get(thing), stored.get(thing), "{thing:?}");
        }
    }

    async fn ends(&mut self) {
        self.answered();
        self.reads(ALL).await;
        let first = self.open.unwrap_or(0);
        for canvas in [first, 1 - first] {
            self.has_all_of(canvas).await;
        }
    }
}

async fn talk(steps: impl IntoIterator<Item = Step>) -> usize {
    let mut talk = Talk::begins();
    for step in steps {
        talk.goes_on(step).await;
    }
    talk.ends().await;
    talk.cuts
}

#[tokio::test]
async fn what_a_reply_says_during_an_answer_comes_on_the_canvas_the_client_goes_to() {
    let steps = [
        opens(1),
        ANSWERED,
        Says(0, MORE_THAN_IS_KEPT),
        opens(0),
        Says(0, 5),
        ANSWERED,
    ];
    assert_eq!(talk(steps).await, 0, "nobody is cut");
}

#[tokio::test]
async fn what_a_reply_says_during_the_first_answer_comes_after_it() {
    let steps = [Says(0, MORE_THAN_IS_KEPT), opens(0), Says(0, 5), ANSWERED];
    assert_eq!(talk(steps).await, 0, "nobody is cut");
}

#[tokio::test]
async fn an_older_answer_on_the_same_canvas_does_not_win() {
    let steps = [
        opens(0),
        ANSWERED,
        Says(0, MORE_THAN_IS_KEPT),
        opens(0),
        Says(0, 5),
        ANSWERED,
    ];
    assert_eq!(talk(steps).await, 0, "nobody is cut");
}

#[tokio::test]
async fn a_reply_that_ends_during_an_answer_comes_ended() {
    for from in [0, 1] {
        let steps = [
            opens(from),
            ANSWERED,
            Says(0, MORE_THAN_IS_KEPT),
            opens(0),
            Ends(0),
            ANSWERED,
        ];
        assert_eq!(talk(steps).await, 0, "nobody is cut");
    }
}

#[tokio::test]
async fn a_side_question_that_goes_on_and_ends_during_an_answer_comes_ended() {
    for from in [0, 1] {
        let steps = [
            opens(from),
            ANSWERED,
            Says(2, MORE_THAN_IS_KEPT),
            opens(0),
            Says(2, 5),
            Ends(2),
            ANSWERED,
        ];
        assert_eq!(talk(steps).await, 0, "nobody is cut");
    }
}

#[tokio::test]
async fn a_client_is_cut_when_left_out_text_cannot_be_read_and_has_it_after_it_comes_back() {
    let (lines, is_readable) = (ALL, false);
    for slot in [0, 2] {
        let steps = [
            opens(0),
            ANSWERED,
            Says(slot, MORE_THAN_IS_KEPT),
            Reads { lines, is_readable },
        ];
        assert_eq!(talk(steps).await, 1, "it is cut");
    }
}

#[tokio::test]
async fn a_client_is_cut_when_left_out_text_cannot_be_read_before_an_answer() {
    let steps = [
        opens(0),
        ANSWERED,
        Says(0, MORE_THAN_IS_KEPT),
        opens(1),
        Answered { is_readable: false },
    ];
    assert_eq!(talk(steps).await, 1, "it is cut");
}

fn step() -> impl Strategy<Value = Step> {
    let can_be = || prop::bool::weighted(0.9);
    prop_oneof![
        6 => (0..4usize, 1..24usize).prop_map(|(slot, pieces)| Says(slot, pieces)),
        2 => (0..4usize).prop_map(Ends),
        1 => (0..2usize).prop_map(IsNoText),
        3 => (0..2usize, any::<bool>()).prop_map(|(canvas, opens)| Asks { canvas, opens }),
        3 => can_be().prop_map(|is_readable| Answered { is_readable }),
        2 => (0..40usize, can_be())
            .prop_map(|(lines, is_readable)| Reads { lines, is_readable }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn a_client_has_what_the_store_has_whatever_comes_in_whatever_order(
        steps in prop::collection::vec(step(), 1..40),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        runtime.unwrap().block_on(talk(steps));
    }
}
