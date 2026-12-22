/// What drawing a window has cost so far: running totals since it opened. The difference between
/// two readings is what the frames between them cost, counted in work and not in time, so it is
/// the same on every machine and under any load.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCounters {
    /// Frames drawn.
    pub draws: u64,
    /// Cached views ([`AnyView::cached`](crate::AnyView::cached)) rendered, laid out and painted.
    pub views: u64,
    /// Cached views taken over from an earlier frame.
    pub reused_views: u64,
    /// Nodes added to the layout tree.
    pub layouts: u64,
    /// Lines of text shaped (the cache of shaped lines did not have them).
    pub shapes: u64,
    /// Pictures of glyphs made (no text had that glyph at that size before).
    pub glyphs: u64,
    /// Shapes, glyphs and images put into the scene.
    pub primitives: u64,
}
