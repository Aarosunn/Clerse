//! Model to scene: refresh, derive, follow the selection and sync the window entities.

use super::*;

impl Workbench {
    /// Camera, wheel, drag and the canvas toggles act only while the canvas is shown, so its
    /// pan, zoom and parked windows are as they were after a round trip through the Reader.
    pub(super) fn on_canvas(&self) -> bool {
        self.view() == View::Canvas
    }

    /// Re-derive what the current view shows from the model if anything changed (at most once
    /// per frame). Reader: returns whether there is a thread to show.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.view() == View::Reader && self.refresh_reader(cx) {
            return;
        }
        self.refresh_canvas(cx);
    }

    pub(super) fn refresh_reader(&mut self, cx: &mut Context<Self>) -> bool {
        let input = self.input.clone();
        let Source::Live(l) = &mut self.source else {
            return false;
        };
        if !l.dirty {
            return self.reader.is_some();
        }
        l.dirty = false;
        let t = std::time::Instant::now();
        l.ui.fork_heads = l.model.window_heads();
        let wide = self.reader.as_ref().is_some_and(|r| r.read(cx).wide);
        let Some(lr) = crate::reader::reader_scene(&l.model, &l.ui, unix_ms(), wide) else {
            // Nothing to read (no project, parked thread): back to the canvas, which works.
            l.model.view = View::Canvas;
            l.model.status = "nothing to read: no thread selected".into();
            l.dirty = true;
            self.reader = None;
            return false;
        };
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        l.node_of_item = lr.node_of_item;
        l.win_of_node = lr.win_of_node;
        l.request_of_item.clear(); // canvas cards only: the Reader's card is keys-only
        let offline = !l.model.connected;
        let this = cx.entity().downgrade();
        let reader = self
            .reader
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut r = ReaderView::live(lr.scene.clone(), input, cx);
                    r.on_event = Some(std::rc::Rc::new(move |e, w, cx| {
                        this.update(cx, |t, cx| match e {
                            super::reader::ReaderEvent::Rail(a) => t.rail(a, w, cx),
                            super::reader::ReaderEvent::Composer(h) => t.composer_hit(h, w, cx),
                            super::reader::ReaderEvent::Ui(a) => {
                                if let UiAction::Toggle(Menu::Context, win, _) = a {
                                    t.fetch_context(win);
                                }
                                t.ui_action(a, w, cx)
                            }
                            super::reader::ReaderEvent::Copy(win, i) => t.copy_message(win, i, cx),
                            super::reader::ReaderEvent::Edit(win, i) => {
                                t.edit_message(win, i, w, cx)
                            }
                            super::reader::ReaderEvent::Tool(win, i, c) => {
                                t.tool_click(win, i, c, cx)
                            }
                            e => t.reader_event(e, w, cx),
                        })
                        .ok();
                    }));
                    r
                })
            })
            .clone();
        let controls = self.controls.clone();
        let turn_times = l.turn_times(lr.win);
        let node = |i: usize| l.node_of_item.get(&(lr.win, i)).copied();
        let target = match (lr.card.and_then(node), lr.cursor.and_then(node)) {
            (Some(n), _) => Some((n as u64, true)),
            (None, c) => c.map(|n| (n as u64, false)),
        };
        let queue = self.queue.paragraphs(lr.win).to_vec();
        reader.update(cx, |r, cx| {
            r.target = target;
            r.set_live(lr.scene, lr.win, lr.cursor, lr.card, offline);
            r.controls = controls;
            r.turn_times = turn_times;
            r.queue = queue;
            cx.notify();
        });
        // The composer follows the selected thread here too; drafts stay per thread.
        self.move_draft(Some(lr.win), cx);
        true
    }

    pub(super) fn refresh_canvas(&mut self, cx: &mut Context<Self>) {
        self.place_torn_off();
        self.return_refused_ask(cx);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if !l.dirty {
            return;
        }
        l.dirty = false;
        let t = std::time::Instant::now();
        // Fork heads live in the Model (persisted per project); UiState gets a copy per derive.
        l.ui.fork_heads = l.model.window_heads();
        let d = derive(&l.model, &l.ui, unix_ms());
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        let mut scene = d.scene;
        scene.inbox = l.model.permissions.len() as u32;
        // "Moved" is a different message, not a different item index: folding tool lines
        // shifts the indices under a cursor that has not moved.
        let at = |m: &HashMap<(WinId, usize), NodeId>, c: Option<(WinId, usize)>| {
            c.map(|c| (c.0, m.get(&c).copied()))
        };
        let was = at(&l.node_of_item, self.cursor);
        l.node_of_item = d.node_of_item;
        l.win_of_node = d.win_of_node;
        l.request_of_item = d.request_of_item;
        l.title_key = d.title_key;
        let moved = at(&l.node_of_item, d.cursor) != was;
        self.cursor = d.cursor;
        self.cursor_shown = true;
        self.scene = scene;
        // The btw panel goes with its window (a closed chat, a deleted branch).
        if (self.btw.panel.as_ref())
            .is_some_and(|p| !self.scene.windows.iter().any(|w| w.id == p.win))
        {
            self.btw.panel = None;
        }
        self.add_link_preview();
        self.sync(cx);
        if moved && let Some((w, i)) = self.cursor {
            self.scroll_to(w, i, cx);
        }
    }

    /// Live: keep the selected window in view and centre a fresh project (`camera::Follow`).
    pub(super) fn follow(&mut self, c: Rect) {
        self.home_win(c);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(sel) = self.scene.selected else {
            return;
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == sel)
            .map(|w| w.rect)
        else {
            return;
        };
        let t = Target {
            project: l.model.project,
            node: l.model.selected,
            win: sel,
            fresh: sel == EMPTY_WIN,
            rect: r,
            requests: l.model.permissions.len(),
        };
        // Follow acts on where the camera is going, not where a glide has got to.
        let cam = self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        });
        let (minimap, focus) = (self.scene.minimap, self.scene.focus);
        let stepped = l
            .follow
            .step(t, (cam.pan.x, cam.pan.y), cam.zoom, c, minimap, focus);
        // Fitted on opening: resizes keep fitting until the camera moves for another reason.
        let fitted = stepped.is_some() && l.follow.fitted;
        let ((mut pan, zoom), mut moved) = (
            stepped.unwrap_or(((cam.pan.x, cam.pan.y), cam.zoom)),
            stepped.is_some(),
        );
        if let Some((a, b, alone)) = self.pair_to_show(sel, r) {
            let (dx, dy) = reveal_pair(a, b, alone, pan, zoom, c, minimap, focus);
            pan = (pan.0 + dx, pan.1 + dy);
            moved |= (dx, dy) != (0., 0.);
        }
        if moved {
            self.camera_auto = fitted;
            let ms = if fitted {
                motion::SLOW_MS
            } else {
                motion::BASE_MS
            };
            self.glide_to(pan, zoom, ms);
        }
    }

    /// Two windows the camera shows together once (placement unchanged): a branch this client
    /// just made with the window it forks from, or a View it just asked for with the selected
    /// window `sel` at `r`. (a, b, the one shown alone when both do not fit.)
    pub(super) fn pair_to_show(&mut self, sel: WinId, r: Rect) -> Option<(Rect, Rect, Rect)> {
        let Source::Live(l) = &mut self.source else {
            return None;
        };
        let rect = |id: WinId| {
            self.scene
                .windows
                .iter()
                .find(|w| w.id == id)
                .map(|w| w.rect)
        };
        if let Some(b) = l.model.new_branch.take() {
            let parent = (l.model.selected == Some(b))
                .then(|| l.model.index_of(b))
                .flatten()
                .and_then(|i| l.model.nodes[i].parent_id)
                .and_then(|p| l.win_of_node.get(&p).copied())
                .filter(|&w| w != sel)
                .and_then(rect);
            if let Some(p) = parent {
                return Some((p, r, r));
            }
        }
        let newest = l.view_wanted?;
        let v = l.model.views.iter().map(|v| v.id).find(|&v| v > newest)?;
        l.view_wanted = None;
        let vr = rect(crate::viewer::view_win(v))?;
        Some((r, vr, vr))
    }

    /// The empty project's home chat, sized to the canvas (`camera::home_size`); its "Main
    /// thread" section grows with it. None when the selection is anything else. Idempotent.
    pub(super) fn home_win(&mut self, c: Rect) -> Option<Rect> {
        if self.scene.selected != Some(EMPTY_WIN) {
            return None;
        }
        let w = self.scene.windows.iter_mut().find(|w| w.id == EMPTY_WIN)?;
        let (hw, hh) = home_size(c);
        let (dw, dh) = (hw - w.rect.w, hh - w.rect.h);
        w.rect.w = hw;
        w.rect.h = hh;
        let r = w.rect;
        if let Some(s) = self
            .scene
            .sections
            .iter_mut()
            .find(|s| s.id == crate::layout::MAIN)
        {
            s.rect.w += dw;
            s.rect.h += dh;
        }
        Some(r)
    }

    /// Push scene state into the window entities (creating missing ones, dropping stale ones);
    /// only windows whose view changed are notified. Then move the drafts with the composer.
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        let ids: HashSet<WinId> = self.scene.windows.iter().map(|w| w.id).collect();
        self.windows.retain(|id, _| ids.contains(id));
        self.hidden.retain(|id| ids.contains(id));
        self.last.borrow_mut().retain(|a, _| match a {
            Anchor::Msg(w, _) | Anchor::Icon(w, _, _) | Anchor::Body(w) => ids.contains(w),
        });
        let mut composer_win = None;
        let mut placeholder = None;
        for w in &self.scene.windows {
            if let Body::Thread {
                composer: Composer::Full { placeholder: p, .. },
                ..
            } = &w.body
            {
                composer_win = Some(w.id);
                placeholder = Some(p.clone());
            }
        }
        if let Some(p) = placeholder {
            self.input.update(cx, |i, _| i.placeholder = p.into());
        }
        // A status pinned to a node (its turn) shows only in that node's window.
        let (status, status_win) = match &self.source {
            Source::Live(l) => (
                Some((l.model.status.clone(), l.model.status_is_error())),
                l.model
                    .status_scope()
                    .map(|n| l.win_of_node.get(&n).copied()),
            ),
            Source::Fixture { .. } => (None, None),
        };
        let shown = self.cursor_shown;
        if let Source::Live(l) = &self.source {
            self.controls.chips = l.model.attachments.iter().map(|a| a.name.clone()).collect();
        }
        let this = cx.entity().downgrade();
        let on_event: EventHandler = Rc::new(move |ev, w, cx| {
            this.update(cx, |t, cx| t.win_event(ev, w, cx)).ok();
        });
        for v in window_views(&self.scene, &self.hidden) {
            let id = v.win.id;
            let selected = self.scene.selected == Some(id);
            let full = composer_win == Some(id);
            let cursor = self
                .cursor
                .filter(|(cw, _)| shown && *cw == id)
                .map(|(_, i)| i);
            let input = full.then(|| self.input.clone());
            let rename = self
                .renaming
                .as_ref()
                .filter(|f| f.r.win == id)
                .map(|f| f.input.clone());
            let status = if full && status_win.is_none_or(|w| w == Some(id)) {
                status.clone()
            } else {
                None
            };
            let composer_ui = match &v.win.body {
                Body::Thread {
                    composer: Composer::Full { model, .. },
                    ..
                } if full => {
                    if let Source::Live(l) = &self.source {
                        self.controls.seed(
                            id,
                            &l.model.inherited_options(id as clerse_protocol::NodeId),
                        );
                    }
                    Some(self.controls.composer(id, model))
                }
                _ => None,
            };
            let turn_times = match &self.source {
                Source::Live(l) => l.turn_times(id),
                Source::Fixture { .. } => vec![],
            };
            let queue = self.queue.paragraphs(id).to_vec();
            let anchors = self.anchors.clone();
            let on = on_event.clone();
            let entity = self
                .windows
                .entry(id)
                .or_insert_with(|| cx.new(|_| ThreadWindow::new(v.win.clone(), anchors, on)))
                .clone();
            let nodes: Vec<_> = match (&self.source, &v.win.body) {
                (Source::Live(l), Body::Thread { items, .. }) => (0..items.len())
                    .map(|i| l.node_of_item.get(&(id, i)).copied())
                    .collect(),
                _ => vec![],
            };
            entity.update(cx, |t, cx| {
                let mut changed = t.apply(v, selected, cursor);
                if t.nodes != nodes {
                    t.nodes = nodes;
                    changed = true;
                }
                if t.input.as_ref().map(Entity::entity_id) != input.as_ref().map(Entity::entity_id)
                {
                    t.input = input;
                    changed = true;
                }
                if t.rename.as_ref().map(Entity::entity_id)
                    != rename.as_ref().map(Entity::entity_id)
                {
                    t.rename = rename;
                    changed = true;
                }
                if t.status != status {
                    t.status = status;
                    changed = true;
                }
                if t.composer_ui != composer_ui {
                    t.composer_ui = composer_ui;
                    changed = true;
                }
                if t.turn_times != turn_times {
                    t.turn_times = turn_times;
                    changed = true;
                }
                if t.queue != queue {
                    t.queue = queue;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            });
        }
        self.move_draft(composer_win, cx);
        cx.notify();
    }
}
