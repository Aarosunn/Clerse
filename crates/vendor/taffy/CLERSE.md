# taffy 0.9.0, patched for Clerse

Copy of the crates.io release `taffy 0.9.0` (MIT, as its `Cargo.toml` says; the release has no licence text, the repository
has it as `LICENSE.md` at the tag `v0.9.0`), the layout engine of gpui 0.2.2, used through
`[patch.crates-io]` in the workspace `Cargo.toml`. The `examples/` directory and the `[[example]]` entries of `Cargo.toml`
were left out; nothing else differs except what is listed here. gpui 0.2.2 asks for exactly this version: a gpui on taffy
0.15.1 or later has the first two changes; see that it has the third before this copy goes.

`src/compute/flexbox.rs`: two things are not measured whose result was then not used. Each measurement laid out all that is
inside the item once more, and again at every such item on the way down.

- `determine_flex_base_size`: how small the content of an item can get, where the item's style has a minimum size (or it
  scrolls or cuts what does not fit, which makes it 0). So `min_w_0` on an item in a row, `min_h_0` in a column, saves a
  layout of all that is in it.
- `determine_hypothetical_cross_size`: the size across of an item that is stretched to a container of known size.

A frame of a long chat laid out 826 times what is 136 elements, now 275.

`src/tree/cache.rs` (`Cache::store`): a node that is measured forgets how it was laid out. Measuring lays out what is inside it
for another size. 0.9.0 then answered the next layout of the node from its cache, and what is inside kept the places of the
measurement: in a small chat window the messages of the user stood at the left, and long lines ran out of the window.

The cache also keeps a measured size without what it was measured for (`SizingMode`, the parent's size), and 0.9.0 could answer
one question with the size of another. Without the two measurements that happens less, so a layout can differ from 0.9.0's:
an item 77.7 px wide with a minimum width became 16.3 px in a row as wide as its content.
