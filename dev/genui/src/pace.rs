//! Evens out the text: it arrives in bursts, and is let out at a steady speed a few tenths of a
//! second behind. The speed is what is waiting over [`LAG`], itself followed smoothly, so neither
//! a burst nor a pause shows as a jump; once the reply has ended the rest follows quickly.
//!
//! Time comes from the caller and moves in fixed ticks, so the same arrivals give the same output
//! at any frame rate.

/// How far behind the text runs while it streams, s.
pub const LAG: f32 = 0.28;
/// The same once the reply has ended.
const LAG_END: f32 = 0.09;
/// Never slower than this while something waits, characters a second.
const LEAST: f32 = 50.;
const LEAST_END: f32 = 500.;
const TICK: f32 = 4.;

#[derive(Debug, Clone, Default)]
pub struct Pace {
    text: String,
    /// Bytes let out: always a character boundary.
    out: usize,
    /// Characters waiting, and what part of the next one is due.
    waiting: usize,
    due: f32,
    speed: f32,
    now: f32,
    ended: bool,
}

impl Pace {
    /// Text that arrived now.
    pub fn push(&mut self, s: &str) {
        self.text.push_str(s);
        self.waiting += s.chars().count();
    }

    /// No more will come.
    pub fn end(&mut self) {
        self.ended = true;
    }

    /// What is out.
    pub fn text(&self) -> &str {
        &self.text[..self.out]
    }

    /// The reply has ended and all of it is out.
    pub fn done(&self) -> bool {
        self.ended && self.waiting == 0
    }

    /// Let time pass until `ms` (since the start); `true` when more came out.
    pub fn until(&mut self, ms: f32) -> bool {
        let before = self.out;
        while self.now + TICK <= ms {
            self.now += TICK;
            self.tick(TICK / 1000.);
        }
        self.out > before
    }

    fn tick(&mut self, dt: f32) {
        if self.waiting == 0 {
            // It starts gently again after a pause.
            self.speed -= self.speed * (dt * 4. / LAG).min(1.);
            self.due = 0.;
            return;
        }
        let (lag, least) = if self.ended {
            (LAG_END, LEAST_END)
        } else {
            (LAG, LEAST)
        };
        // Critically damped: the speed follows four times as fast as the backlog empties.
        self.speed += (self.waiting as f32 / lag - self.speed) * (dt * 4. / lag).min(1.);
        self.due += self.speed.max(least) * dt;
        let n = (self.due as usize).min(self.waiting);
        self.due -= n as f32;
        self.waiting -= n;
        let rest = &self.text[self.out..];
        self.out += rest.char_indices().nth(n).map_or(rest.len(), |(i, _)| i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays arrivals at a frame time; returns (ms, characters out) for each frame.
    fn play(arrive: &[(f32, &str)], frame: f32) -> (Vec<(f32, usize)>, String) {
        let (mut p, mut i, mut t, mut out) = (Pace::default(), 0, 0., Vec::new());
        while !p.done() {
            t += frame;
            assert!(t < 60_000., "never finishes");
            while let Some((at, s)) = arrive.get(i).filter(|a| a.0 <= t) {
                p.until(*at);
                p.push(s);
                i += 1;
                if i == arrive.len() {
                    p.end();
                }
            }
            let was = p.text().to_string();
            p.until(t);
            assert!(p.text().starts_with(&was));
            out.push((t, p.text().chars().count()));
        }
        (out, p.text().to_string())
    }

    #[test]
    fn a_burst_comes_out_evenly_and_whole() {
        let burst = "grün → ok ".repeat(30);
        let all = [(100., burst.as_str()), (1400., "and the end")];
        let (out, text) = play(&all, 1000. / 60.);
        assert_eq!(text, format!("{burst}and the end"));
        // 300 characters at once: no frame shows more than a tenth of them.
        let most = out.windows(2).map(|w| w[1].1 - w[0].1).max().unwrap();
        assert!(most < 30, "{most}");
    }

    #[test]
    fn the_frame_rate_does_not_change_it() {
        let all = [
            (100., "one burst of text "),
            (180., "then another"),
            (900., "x"),
        ];
        let (a, _) = play(&all, 8.);
        let (b, _) = play(&all, 40.);
        for (t, n) in &b {
            if let Some(x) = a.iter().find(|x| (x.0 - t).abs() < 0.01) {
                assert_eq!(x.1, *n, "at {t}");
            }
        }
    }
}
