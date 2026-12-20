# 0022: No placeholder bodies at low zoom

Replaces the low-zoom part of ADR 0002 ("Perf"). Owner's decision, 2026-12-20: a chat or branch
window never draws its messages as grey placeholder bars. The old body below 0.6 (canvas zoom
times the window's scale) drew each message as bars of its line count instead of text; the owner
never agreed to it and the design page has no such state. Text is real text at every zoom.

Why: the bars read as broken text (owner's screenshot, run 3), and the speed they bought is kept
another way: windows off the screen are culled, a thread builds only the messages near its view
and stands the rest as blanks of their measured height outside the view (`chat/window/heights.rs`),
and the rem is quantised so zoom steps reuse gpui's line and glyph caches.

What changes: `ThreadWindow::lod`, `LOD_ZOOM` and the bar body are gone; a restored camera is
clamped into the zoom range (0.2..2) instead of being raised to 0.6. Checked with a 400-message
thread: scroll jumps and zoom from 72% to 20% and back show text in every frame, no bars or blanks.
