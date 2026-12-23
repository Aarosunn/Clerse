pub const LAG: f32 = 0.28;
const LAG_END: f32 = 0.09;
const LEAST: f32 = 50.;
const LEAST_END: f32 = 500.;
const TICK: f32 = 4.;

#[derive(Debug, Clone, Default)]
pub struct Pace {
    text: String,
    out: usize,
    waiting: usize,
    due: f32,
    speed: f32,
    now: f32,
    ended: bool,
}

impl Pace {
    pub fn push(&mut self, s: &str) {
        self.text.push_str(s);
        self.waiting += s.chars().count();
    }

    pub fn end(&mut self) {
        self.ended = true;
    }

    pub fn text(&self) -> &str {
        &self.text[..self.out]
    }

    pub fn done(&self) -> bool {
        self.ended && self.waiting == 0
    }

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
            self.speed -= self.speed * (dt * 4. / LAG).min(1.);
            self.due = 0.;
            return;
        }
        let (lag, least) = if self.ended {
            (LAG_END, LEAST_END)
        } else {
            (LAG, LEAST)
        };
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
