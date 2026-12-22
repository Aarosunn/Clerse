//! Reduced motion, in one place: `CLERSE_NO_MOTION=1` (screenshots, tests that compare pixels)
//! or the desktop's own setting. Everything in [`motion`](super) then gives its end state.

use gpui::App;
use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Duration;

thread_local! {
    /// What the desktop last said. The UI thread's own, so it never changes inside a frame.
    static DESKTOP: Cell<bool> = const { Cell::new(false) };
    static FORCED_ON: Cell<bool> = const { Cell::new(false) };
}

/// Motion plays on this thread whatever `CLERSE_NO_MOTION` says, for tests of what only motion does.
#[doc(hidden)]
pub fn force_on() {
    FORCED_ON.set(true);
}

/// The desktop asks for less motion, or no longer does. It can say so at any moment, so what plays
/// must also end when motion goes off halfway. ([`follow_desktop`] calls this, and tests do.)
#[doc(hidden)]
pub fn desktop_asks(less: bool) {
    DESKTOP.set(less);
}

/// Nothing should move.
pub fn disabled() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    let env = *ENV.get_or_init(|| std::env::var("CLERSE_NO_MOTION").is_ok_and(|v| v == "1"));
    env && !FORCED_ON.get() || DESKTOP.get()
}

/// `ms` as a duration, or zero when motion is off.
pub fn dur(ms: u64) -> Duration {
    if disabled() {
        Duration::ZERO
    } else {
        Duration::from_millis(ms)
    }
}

/// Follow the desktop's reduced-motion setting from now on (the settings portal; without one,
/// motion stays on). Call once at startup.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn follow_desktop(cx: &mut App) {
    cx.spawn(async move |cx| {
        // An error is a desktop without the portal: it has no preference to follow.
        let _ = portal::follow(cx).await;
    })
    .detach();
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
pub fn follow_desktop(_: &mut App) {}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod portal {
    use super::desktop_asks;
    use ashpd::desktop::settings::Settings;
    use ashpd::zvariant::Value;
    use futures::StreamExt;
    use gpui::AsyncApp;

    /// The settings that can ask for less motion: the portal's own, GNOME's, and the GTK switch
    /// that browsers read for `prefers-reduced-motion`.
    const KEYS: [(&str, &str); 3] = [
        ("org.freedesktop.appearance", "reduced-motion"),
        ("org.gnome.desktop.a11y.interface", "reduced-motion"),
        ("org.gnome.desktop.interface", "enable-animations"),
    ];

    /// Whether a value of one of [`KEYS`] asks for less motion.
    pub(super) fn asks(v: &Value) -> bool {
        match v {
            Value::U32(n) => *n == 1,
            Value::Str(s) => s.as_str() == "reduce",
            Value::Bool(animations) => !animations,
            Value::Value(inner) => asks(inner),
            _ => false,
        }
    }

    pub(super) async fn follow(cx: &mut AsyncApp) -> ashpd::Result<()> {
        let settings = Settings::new().await?;
        // Listening starts before reading: a change in between is not lost.
        let mut changes = settings.receive_setting_changed().await?;
        let mut asked = [false; KEYS.len()];
        let now = settings.read_all(&KEYS.map(|(space, _)| space)).await?;
        for (asked, (space, key)) in asked.iter_mut().zip(KEYS) {
            *asked = (now.get(space).and_then(|s| s.get(key))).is_some_and(|v| asks(v));
        }
        if asked.contains(&true) {
            // The first frames were drawn before the answer: what they started is to end.
            desktop_asks(true);
            if cx.refresh().is_err() {
                return Ok(());
            }
        }
        while let Some(s) = changes.next().await {
            let hit = KEYS.iter().position(|k| *k == (s.namespace(), s.key()));
            if let Some(i) = hit {
                asked[i] = asks(s.value());
                desktop_asks(asked.contains(&true));
                if cx.refresh().is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn each_desktops_setting_is_understood() {
            assert!(asks(&Value::from(1_u32)) && !asks(&Value::from(0_u32)));
            assert!(asks(&Value::from("reduce")) && !asks(&Value::from("no-preference")));
            // "enable-animations" is the other way round.
            assert!(asks(&Value::from(false)) && !asks(&Value::from(true)));
            assert!(!asks(&Value::from(1.5_f64)));
        }
    }
}
