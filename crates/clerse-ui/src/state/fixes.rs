use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clerse_protocol::{Aside, AsideId, Call, FormulaAsk, Node, NodeId, NodeStatus, ProjectId};
use clerse_theme::components::{
    Block, BrokenFormula, FormulaFix, fix_of, formula_is_drawn, formulas_in,
};
use gpui::SharedString;

use super::{IdMap, Model};
use crate::derive::Lack;
use crate::undo::{Entry, Surface};

const PROMPT: &str = "Correct this formula.";
const LABEL: &str = "fix formula";
const LOST: &str = "formula not fixed: the connection was lost";

type Corrected = Rc<[SharedString]>;

#[derive(Debug, Default)]
pub(super) struct Fixes {
    listed: Option<ProjectId>,
    asked: Vec<Asked>,
    own: HashSet<AsideId>,
    read: HashMap<AsideId, Option<Corrected>>,
    of: IdMap<NodeId, Vec<(SharedString, FormulaFix)>>,
}

#[derive(Debug)]
struct Asked {
    project: ProjectId,
    node: NodeId,
    source: String,
    newest: AsideId,
    lost: bool,
}

impl Asked {
    fn made(&self, a: &Aside) -> bool {
        a.id > self.newest
            && a.node_id == Some(self.node)
            && a.content.formula.as_ref() == Some(&self.source)
    }
}

pub(super) fn formula_asked(call: &Call) -> Option<(NodeId, &str)> {
    match call {
        Call::AsideAsk {
            node_id,
            formula: Some(formula),
            ..
        } => Some((*node_id, &formula.source)),
        _ => None,
    }
}

fn corrected(answer: &str) -> Option<Corrected> {
    let blocks: Vec<Block> = crate::markdown::parse(answer, false);
    let all = formulas_in(&blocks).into_iter();
    let all: Vec<SharedString> = all.map(|s| s.to_owned().into()).collect();
    (!all.is_empty() && all.iter().all(|s| formula_is_drawn(s))).then(|| all.into())
}

fn rank(fix: &FormulaFix) -> u8 {
    match fix {
        FormulaFix::Fixed { .. } => 3,
        FormulaFix::Fixing => 2,
        FormulaFix::Failed => 1,
        FormulaFix::Offer => 0,
    }
}

impl Fixes {
    pub(super) fn leave_canvas(&mut self) {
        self.listed = None;
        self.of.clear();
    }

    fn put(&mut self, node: NodeId, source: &str, fix: FormulaFix) {
        let all = self.of.entry(node).or_default();
        match all.iter_mut().find(|(of, _)| of == source) {
            Some((_, was)) if rank(was) >= rank(&fix) => {}
            Some((_, was)) => *was = fix,
            None => all.push((source.to_owned().into(), fix)),
        }
    }

    fn out(&self, call: &Call) -> Option<usize> {
        let (node, source) = formula_asked(call)?;
        let mut all = self.asked.iter();
        all.position(|a| !a.lost && a.node == node && a.source == source)
    }
}

impl Model {
    pub(crate) fn formula_fixes(&self, n: &Node) -> Option<&[(SharedString, FormulaFix)]> {
        let offers = n.status != NodeStatus::Streaming
            && n.content.agent_id.is_none()
            && self.fixes.listed == Some(n.project_id)
            && self.lacks(n.id, Lack::Asides).is_none();
        offers.then(|| self.fixes.of.get(&n.id).map_or(&[][..], Vec::as_slice))
    }

    pub(crate) fn formula_fix(&self, node: NodeId, source: &str) -> Option<FormulaFix> {
        let fixes = self.formula_fixes(self.any_node(node)?)?;
        Some(fix_of(fixes, source))
    }

    pub(crate) fn ask_formula_fix(&mut self, node: NodeId, broken: &BrokenFormula) -> Vec<Call> {
        let fix = self.formula_fix(node, &broken.source);
        let (Some(FormulaFix::Offer | FormulaFix::Failed), Some(project)) = (fix, self.project)
        else {
            return vec![];
        };
        self.status.clear();
        let formula = FormulaAsk {
            source: broken.source.to_string(),
            why: Some(broken.why.to_string()),
        };
        self.fixes.asked.push(Asked {
            project,
            node,
            source: formula.source.clone(),
            newest: self.asides.iter().map(|a| a.id).max().unwrap_or(0),
            lost: false,
        });
        self.read_formula_fixes();
        vec![Call::AsideAsk {
            node_id: node,
            prompt: PROMPT.into(),
            view_id: None,
            formula: Some(formula),
        }]
    }

    pub(super) fn formula_answered(&mut self, call: &Call) {
        if let Some(i) = self.fixes.out(call) {
            self.fixes.asked.remove(i);
        }
    }

    pub(super) fn formula_lost(&mut self, call: &Call) {
        if let Some(i) = self.fixes.out(call) {
            self.fixes.asked[i].lost = true;
        }
    }

    pub(super) fn formula_taken(&mut self, aside: Aside) {
        self.fixes.own.insert(aside.id);
        let over = |a: &Aside| a.id == aside.id && a.status != NodeStatus::Streaming;
        if Some(aside.project_id) == self.project && !self.asides.iter().any(over) {
            self.upsert_aside(aside);
        }
    }

    pub(super) fn formula_ended(&mut self, aside: &Aside) {
        if aside.status != NodeStatus::Error {
            return;
        }
        let why = aside.content.error.as_deref().unwrap_or("no answer came");
        self.set_error(format!("formula not fixed: {why}"));
        self.scope_status(aside.node_id);
    }

    pub(super) fn formula_fixes_listed(&mut self, project: ProjectId) {
        self.fixes.listed = Some(project);
        let lost = |a: &mut Asked| a.lost && a.project == project;
        let lost: Vec<Asked> = self.fixes.asked.extract_if(.., lost).collect();
        for asked in lost {
            match self.asides.iter().find(|a| asked.made(a)) {
                Some(there) => _ = self.fixes.own.insert(there.id),
                None => {
                    self.set_error(LOST.into());
                    self.scope_status(Some(asked.node));
                }
            }
        }
    }

    pub(crate) fn read_formula_fixes(&mut self) {
        let asides = std::mem::take(&mut self.asides);
        let fixes = &mut self.fixes;
        fixes.of.clear();
        fixes
            .read
            .retain(|id, _| asides.iter().any(|a| a.id == *id));
        let mut done = vec![];
        for a in &asides {
            let (Some(node), Some(source)) = (a.node_id, a.content.formula.as_deref()) else {
                continue;
            };
            let read = match a.status {
                NodeStatus::Streaming => None,
                NodeStatus::Done => {
                    let read = fixes.read.entry(a.id);
                    Some(read.or_insert_with(|| corrected(&a.content.text)).clone())
                }
                _ => Some(None),
            };
            let fix = match &read {
                None => FormulaFix::Fixing,
                Some(None) => FormulaFix::Failed,
                Some(Some(by)) => FormulaFix::Fixed {
                    by: by.clone(),
                    as_written: false,
                },
            };
            fixes.put(node, source, fix);
            if let Some(read) = read
                && fixes.own.remove(&a.id)
                && read.is_some()
            {
                done.push(a);
            }
        }
        let asked = std::mem::take(&mut fixes.asked);
        for a in asked.iter().filter(|a| Some(a.project) == self.project) {
            fixes.put(a.node, &a.source, FormulaFix::Fixing);
        }
        fixes.asked = asked;
        for fix in done.into_iter().rev() {
            self.undo_of_a_fix(&asides, fix);
        }
        self.asides = asides;
    }

    fn undo_of_a_fix(&mut self, asides: &[Aside], fix: &Aside) {
        let same = |a: &&Aside| {
            a.id < fix.id
                && a.status != NodeStatus::Streaming
                && a.node_id == fix.node_id
                && a.content.formula == fix.content.formula
        };
        let all = std::iter::once(fix).chain(asides.iter().filter(same));
        let ids: Vec<AsideId> = all.map(|a| a.id).collect();
        let undo = ids.iter().map(|&aside_id| Call::AsideDelete { aside_id });
        let redo = ids.iter().map(|&aside_id| Call::AsideRestore { aside_id });
        let entry = Entry::new(LABEL, undo.collect(), redo.collect());
        (self.undo).push_doing(Surface::Canvas(fix.project_id), entry, &[]);
    }
}
