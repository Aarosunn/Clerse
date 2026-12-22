# gpui 0.2.2, patched for Clerse

Copy of the crates.io release `gpui 0.2.2` (Apache-2.0, see LICENSE-APACHE) used through
`[patch.crates-io]` in the workspace `Cargo.toml`. The `examples/` directory and the
`[[example]]` entries of `Cargo.toml` were left out; nothing else differs except:

- `src/interactive.rs`: `PinchEvent` (position, `delta` = scale change since the last event,
  modifiers, phase) and `PlatformInput::Pinch`, after upstream gpui's API of the same name.
- `src/window.rs`: `dispatch_event` tracks the pointer and modifiers of a pinch like a wheel event.
- `src/platform/linux/wayland/client.rs`: binds `zwp_pointer_gestures_v1` when the compositor
  offers it, gets the seat pointer's pinch gesture, and turns its begin / update / end into
  `PinchEvent`s for the window under the pointer.
- `src/platform/linux/wayland/client.rs`: modifier and key events that come before a keymap are ignored
  (0.2.2 unwraps the missing keymap and panics; a headless seat without a keyboard sends modifiers only).
- `src/taffy.rs`: two float literals typed `f32` (rustc's `float_literal_f32_fallback` warning, which
  a path dependency no longer has capped).
- `src/elements/text.rs`: no-wrap `text_ellipsis` text is cut at prepaint, against its box's final
  width. In 0.2.2 it kept the layout of the first, unconstrained measure, so in a flex row it was
  clipped without the "…" (cutting inside the measure instead leaves whatever the last sizing probe
  asked for). Drop with a release that ellipsizes in flex rows.
- `src/marks.rs` (new), `src/elements/div.rs`, `src/window.rs`: `debug_selector` names elements in every
  build once `on_marks` has set a listener, which gets each drawn frame's names and boxes (0.2.2 keeps
  them in test builds only). `CLERSE_UI_MAP` uses it so scripts find buttons by name. Without a
  listener no name is made. Marks of a cached view are replayed with its paint.

Why (pinch): gpui 0.2.2 ignores Wayland pointer gestures, so a two-finger touchpad pinch reached the
app as nothing (Hyprland does not turn pinches into ctrl + wheel). Drop the patch once a gpui
release delivers pinch on Wayland.
