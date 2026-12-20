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
- `src/taffy.rs`: two float literals typed `f32` (rustc's `float_literal_f32_fallback` warning, which
  a path dependency no longer has capped).
- `src/elements/text.rs`: a measurement with a truncation width never reuses the cached layout
  (upstream gpui's condition). In 0.2.2 no-wrap text kept its first, unconstrained layout, so
  `text_ellipsis` in a flex row clipped the text without the "…". Drop with a release that has it.

Why (pinch): gpui 0.2.2 ignores Wayland pointer gestures, so a two-finger touchpad pinch reached the
app as nothing (Hyprland does not turn pinches into ctrl + wheel). Drop the patch once a gpui
release delivers pinch on Wayland.
