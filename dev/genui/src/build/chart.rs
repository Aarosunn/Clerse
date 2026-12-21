//! `Bar(title?, [labels], [values] | [Series(name, [values]), …], unit?)`, `Line(…)` with the same
//! arguments, and `Plot(title?, ["n^2", …], [x0, x1], x label?, y label?)`.

use clerse_theme::tokens::*;

use super::{Args, SERIES, SMALL, number, text::paragraph};
use crate::lang::{Value, num};
use crate::node::{Enter, Font, Kind, Measure, Node, P, centered};

const AXIS: Font = Font::ui(12.);
const PLOT_H: f32 = 190.;

struct Series {
    name: String,
    values: Vec<f64>,
}

fn series(v: Option<&Value>) -> Vec<Series> {
    let Some(v) = v else { return Vec::new() };
    let nums = |v: &[Value]| v.iter().map(|v| v.num().unwrap_or(0.)).collect::<Vec<_>>();
    // A cell cut mid-string is not a number yet.
    let items: Vec<Value> = v
        .list()
        .iter()
        .filter(|v| !matches!(v, Value::Str { done: false, .. }))
        .cloned()
        .collect();
    let nested = items
        .iter()
        .any(|v| matches!(v, Value::Call { .. } | Value::List { .. }));
    if !nested {
        return vec![Series {
            name: String::new(),
            values: nums(&items),
        }];
    }
    let mut out = Vec::new();
    for v in &items {
        let (name, values) = match v {
            Value::Call { args, .. } => (
                args.first().map(Value::text).unwrap_or_default(),
                args.get(1).map_or(&[][..], Value::list),
            ),
            v => (String::new(), v.list()),
        };
        out.push(Series {
            name,
            values: nums(values),
        });
    }
    // More would repeat a colour, and a repeated colour lies.
    out.truncate(SERIES.len());
    out
}

/// Round axis steps covering `lo..hi`.
fn scale(lo: f64, hi: f64) -> (f64, f64, f64) {
    let span = if hi - lo <= 0. {
        hi.abs().max(1.)
    } else {
        hi - lo
    };
    let raw = span / 4.;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .iter()
        .map(|k| k * mag)
        .find(|s| *s >= raw * 0.999)
        .unwrap_or(raw);
    (
        (lo / step).floor() * step,
        ((hi / step).ceil() * step).max(step),
        step,
    )
}

fn legend(m: &dyn Measure, names: &[&str], w: f32, line: bool) -> Node {
    let mut g = Node::group("legend");
    let (mut x, mut y) = (0., 0.);
    for (i, n) in names.iter().enumerate() {
        let tw = m.width(n, SMALL);
        if x > 0. && x + tw + 18. > w {
            (x, y) = (0., y + 20.);
        }
        let mark = if line { (12., 2.) } else { (10., 10.) };
        g.push(
            Node::rect(format!("m{i}"), SERIES[i], if line { 1. } else { 3. })
                .at(x, y + 9. - mark.1 / 2.)
                .size(mark.0, mark.1),
        );
        g.push(Node::text(format!("n{i}"), *n, SMALL, TEXT_SECONDARY).at(x + 17., y));
        x += tw + 35.;
    }
    g.size(w, y + 28.)
}

pub fn build(m: &dyn Measure, a: &Args, w: f32, line: bool) -> Option<Node> {
    let labels: Vec<String> = a.list(0).iter().map(Value::text).collect();
    // The labels decide the shape of the chart, so wait for all of them.
    if labels.is_empty() || !a.get(0)?.done() {
        return None;
    }
    let ss = series(a.get(1));
    let unit = a
        .get(2)
        .filter(|v| v.done())
        .map(Value::text)
        .unwrap_or_default();
    let mut g = Node::group("chart");
    let mut top = 0.;
    if ss.iter().any(|s| !s.name.is_empty()) {
        let names: Vec<&str> = ss.iter().map(|s| s.name.as_str()).collect();
        let l = legend(m, &names, w, line);
        top = l.h;
        g.push(l);
    }
    let body = if line {
        // The value at the end belongs to a line that is alone, known once the list is closed.
        let alone = ss.len() == 1 && a.get(1).is_some_and(Value::done);
        lines(m, &labels, &ss, alone, &unit, w)
    } else {
        let slot = (w - 44.) / labels.len() as f32;
        let upright = labels.iter().all(|l| m.width(l, AXIS) <= slot - 8.)
            && ss.iter().flat_map(|s| &s.values).all(|v| *v >= 0.)
            && labels.len() > 2;
        if upright {
            columns(m, &labels, &ss, &unit, w)
        } else {
            bars(m, &labels, &ss, &unit, w)
        }
    };
    let h = top + body.h;
    g.push(body.at(0., top));
    Some(g.size(w, h))
}

fn with_unit(v: String, unit: &str) -> String {
    let (before, after) = super::around(unit);
    format!("{before}{v}{after}")
}

/// Horizontal bars: room for real labels, and the value at the tip.
fn bars(m: &dyn Measure, labels: &[String], ss: &[Series], unit: &str, w: f32) -> Node {
    let mut g = Node::group("bars");
    let lw = labels
        .iter()
        .map(|l| m.width(l, SMALL))
        .fold(0., f32::max)
        .min(w * 0.34)
        + 12.;
    let all = || ss.iter().flat_map(|s| s.values.iter().copied());
    let max = all().fold(0., f64::max).max(1e-9);
    let min = all().fold(0., f64::min);
    let vw = all()
        .map(|v| m.width(&with_unit(num(v), unit), SMALL))
        .fold(24., f32::max)
        + 12.;
    let room = w - lw - vw;
    let k = room / (max - min) as f32;
    let zero = lw - min as f32 * k;
    let n = ss.len().max(1);
    let bh = if n == 1 { 18. } else { 12. };
    let mut y = 0.;
    for (i, l) in labels.iter().enumerate() {
        let t = paragraph(m, &format!("n{i}"), l, lw - 10., SMALL, TEXT_PROSE);
        let h = (n as f32 * (bh + 2.)).max(t.h);
        let ty = y + (h - t.h) / 2.;
        g.push(t.at(0., ty));
        let by = y + (h - n as f32 * (bh + 2.) + 2.) / 2.;
        for (s, se) in ss.iter().enumerate() {
            let Some(v) = se.values.get(i) else { continue };
            let y = by + s as f32 * (bh + 2.);
            let len = (v.abs() as f32 * k).max(2.);
            let x = if *v < 0. { zero - len } else { zero };
            g.push(
                Node::rect(format!("b{i}-{s}"), SERIES[s], 4.)
                    .at(x, y)
                    .size(len, bh)
                    .enter(Enter::GrowX),
            );
            // Square where it stands on the baseline.
            g.push(
                Node::rect(format!("q{i}-{s}"), SERIES[s], 0.)
                    .at(if *v < 0. { zero - len.min(4.) } else { zero }, y)
                    .size(len.min(4.), bh)
                    .enter(Enter::GrowX),
            );
            let label = number(&format!("v{i}-{s}"), *v, unit, SMALL, TEXT_SECONDARY);
            let (lh, reach) = (label.h, if *v < 0. { 0. } else { len });
            g.push(
                label
                    .at(zero + 8., y + bh / 2. - 9.)
                    .size(reach, lh)
                    .enter(Enter::GrowX),
            );
        }
        y += h + 10.;
    }
    g.size(w, y - 10.)
}

/// Gridlines and their numbers; returns the plot's left edge and the value → y map's parts.
fn grid(m: &dyn Measure, g: &mut Node, lo: f64, hi: f64, step: f64, w: f32, unit: &str) -> f32 {
    let mut ticks = Vec::new();
    let mut v = lo;
    while v <= hi + step * 0.01 {
        ticks.push(v);
        v += step;
    }
    let short = |v: f64| match v.abs() {
        a if a >= 1e9 => format!("{}B", num(v / 1e9)),
        a if a >= 1e6 => format!("{}M", num(v / 1e6)),
        a if a >= 1e4 => format!("{}K", num(v / 1e3)),
        _ => num(v),
    };
    let brief = unit.chars().count() <= 3;
    let extra = if brief {
        m.width(&with_unit(String::new(), unit), AXIS)
    } else {
        0.
    };
    let left = extra
        + ticks
            .iter()
            .map(|v| m.width(&short(*v), AXIS))
            .fold(22., f32::max)
            .max(30.)
        + 10.;
    for (i, v) in ticks.iter().enumerate() {
        let y = PLOT_H * (1. - ((v - lo) / (hi - lo)) as f32) + 10.;
        let ink = if v.abs() < step * 1e-6 {
            CTX_HATCH
        } else {
            ROW_DIVIDER
        };
        g.push(Node::line(
            format!("g{i}"),
            vec![(left, y), (w, y)],
            ink,
            1.,
        ));
        // A short unit sits on the top number, a longer name above the axis.
        let last = i + 1 == ticks.len();
        let s = if last && brief {
            with_unit(short(*v), unit)
        } else {
            short(*v)
        };
        let tw = m.width(&s, AXIS);
        let mut t = Node::text(format!("t{i}"), s, AXIS, TEXT_HINT).at(left - 10. - tw, y - 8.5);
        t.w = tw;
        g.push(t);
    }
    if !brief {
        g.push(Node::text("unit", unit, AXIS, TEXT_HINT).at(left, -10.));
    }
    left
}

fn columns(m: &dyn Measure, labels: &[String], ss: &[Series], unit: &str, w: f32) -> Node {
    let mut g = Node::group("columns");
    let max = ss
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .fold(0., f64::max);
    let (lo, hi, step) = scale(0., if max > 0. { max * 1.02 } else { 1. });
    let left = grid(m, &mut g, lo, hi, step, w, unit);
    let base = PLOT_H + 10.;
    let slot = (w - left) / labels.len() as f32;
    let n = ss.len().max(1) as f32;
    let bw = ((slot * 0.7 - 2. * (n - 1.)) / n).clamp(3., 24.);
    for (i, l) in labels.iter().enumerate() {
        let cx = left + slot * (i as f32 + 0.5);
        g.push(centered(
            m,
            format!("n{i}"),
            l,
            AXIS,
            TEXT_SECONDARY,
            cx,
            base + 16.,
        ));
        let x0 = cx - (n * bw + (n - 1.) * 2.) / 2.;
        for (s, se) in ss.iter().enumerate() {
            let Some(v) = se.values.get(i) else { continue };
            let h = ((*v / hi) as f32 * PLOT_H).max(1.5);
            let x = x0 + s as f32 * (bw + 2.);
            let mut bar = Node::rect(format!("b{i}-{s}"), SERIES[s], 4f32.min(bw / 2.))
                .at(x, base - h)
                .size(bw, h)
                .enter(Enter::GrowUp);
            if ss.len() == 1 && labels.len() <= 10 {
                // Part of the bar, so it stands on top of it however high the bar is by now.
                let mut v = number("v", *v, "", SMALL, TEXT_SECONDARY).at(bw / 2., -20.);
                if let Kind::Num { center, .. } = &mut v.kind {
                    *center = true;
                }
                bar.push(v);
            }
            g.push(bar);
            g.push(
                Node::rect(format!("q{i}-{s}"), SERIES[s], 0.)
                    .at(x, base - h.min(4.))
                    .size(bw, h.min(4.))
                    .enter(Enter::GrowUp),
            );
        }
    }
    g.size(w, base + 28.)
}

fn lines(
    m: &dyn Measure,
    labels: &[String],
    ss: &[Series],
    alone: bool,
    unit: &str,
    w: f32,
) -> Node {
    let all = || ss.iter().flat_map(|s| s.values.iter().copied());
    let (max, min) = (
        all().fold(f64::MIN, f64::max),
        all().fold(f64::MAX, f64::min),
    );
    // Zero belongs on the axis unless the values are all far from it.
    let from = if min.is_finite() && min > 0. && min > max * 0.6 && max < f64::MAX {
        min - (max - min) * 0.2
    } else {
        min.min(0.)
    };
    let (lo, hi, step) = if max < min {
        (0., 1., 0.25)
    } else {
        scale(from, max)
    };
    let mut g = Node::group("lines");
    let left = grid(m, &mut g, lo, hi, step, w, unit);
    let right = w - 14.;
    let dx = (right - left - 14.) / (labels.len().max(2) - 1) as f32;
    let at = |i: usize, v: f64| {
        (
            left + 14. + dx * i as f32,
            10. + PLOT_H * (1. - ((v - lo) / (hi - lo)) as f32),
        )
    };
    // As many labels as fit, evenly.
    let widest = labels.iter().map(|l| m.width(l, AXIS)).fold(0., f32::max) + 12.;
    let every = (widest / dx).ceil().max(1.) as usize;
    for (i, l) in labels.iter().enumerate().step_by(every) {
        let tw = m.width(l, AXIS);
        let x = at(i, 0.).0.min(w - tw / 2.);
        g.push(centered(
            m,
            format!("n{i}"),
            l,
            AXIS,
            TEXT_SECONDARY,
            x,
            PLOT_H + 26.,
        ));
    }
    for (s, se) in ss.iter().enumerate() {
        let pts: Vec<P> = se
            .values
            .iter()
            .take(labels.len())
            .enumerate()
            .map(|(i, v)| at(i, *v))
            .collect();
        let Some(end) = pts.last().copied() else {
            continue;
        };
        if pts.len() > 1 {
            g.push(Node::line(format!("s{s}"), pts, SERIES[s], 2.).enter(Enter::Trace));
        }
        let mut dot = Node::rect(format!("e{s}"), SERIES[s], 6.)
            .stroke(super::PANEL, 2.)
            .at(end.0 - 6., end.1 - 6.)
            .size(12., 12.);
        dot.enter = Enter::Tip;
        g.push(dot);
        if alone {
            let v = se.values[se.values.len().min(labels.len()) - 1];
            let mut v = number("v", v, unit, Font::medium(12.5), TEXT)
                .at((end.0).min(w - 24.), (end.1 - 28.).max(-10.));
            if let Kind::Num { center, .. } = &mut v.kind {
                *center = true;
            }
            g.push(v);
        }
    }
    g.size(w, PLOT_H + 38.)
}

/// Functions of one variable.
pub fn plot(m: &dyn Measure, a: &Args, w: f32) -> Option<Node> {
    let fs = super::strings(a.list(0));
    let fs = &fs[..fs.len().min(SERIES.len())];
    let range = a.get(1).filter(|v| v.done());
    // Without its range a curve has no shape.
    if fs.is_empty() || (range.is_none() && !a.done) {
        return None;
    }
    let r: Vec<f64> = range
        .map_or(&[][..], Value::list)
        .iter()
        .filter_map(Value::num)
        .collect();
    let (x0, x1) = match r[..] {
        [a, b, ..] if b > a => (a, b),
        _ => (0., 10.),
    };
    const N: usize = 121;
    let curves: Vec<Vec<f64>> = fs
        .iter()
        .map(|f| {
            let body = f.split_once('=').map_or(f.as_str(), |x| x.1);
            (0..N)
                .map(|i| eval(body, x0 + (x1 - x0) * i as f64 / (N - 1) as f64).unwrap_or(f64::NAN))
                .collect()
        })
        .collect();
    // One curve that shoots up must not flatten the others: past 20x the second one it is cut.
    let mut tops: Vec<f64> = curves
        .iter()
        .map(|c| {
            c.iter()
                .copied()
                .filter(|v| v.is_finite())
                .fold(0., f64::max)
        })
        .collect();
    tops.sort_by(f64::total_cmp);
    let max = match tops[..] {
        [.., b, a] if b > 0. && a > b * 20. => b * 4.,
        [.., a] => a.min(1e12),
        _ => 1.,
    };
    let min = curves
        .iter()
        .flatten()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0., f64::min)
        .max(-max.max(1.) * 3.);
    // n·log n dips a hair under zero before 1: not worth an axis step.
    let min = if min > -0.15 * max { 0. } else { min };
    let (lo, hi, step) = scale(min, max.max(min + 1e-6));
    let mut g = Node::group("plot");
    let l = legend(
        m,
        &fs.iter().map(String::as_str).collect::<Vec<_>>(),
        w,
        true,
    );
    let top = l.h + 8.;
    g.push(l);
    let mut p = Node::group("area");
    let left = grid(m, &mut p, lo, hi, step, w, a.str(3));
    let px = |i: usize| left + (w - left - 6.) * i as f32 / (N - 1) as f32;
    let (a0, a1, astep) = scale(x0, x1);
    let mut v = a0;
    let mut i = 0;
    while v <= a1 {
        if v >= x0 && v <= x1 {
            let x = left + (w - left - 6.) * ((v - x0) / (x1 - x0)) as f32;
            p.push(centered(
                m,
                format!("x{i}"),
                &num(v),
                AXIS,
                TEXT_HINT,
                x,
                PLOT_H + 24.,
            ));
        }
        v += astep;
        i += 1;
    }
    let mut h = PLOT_H + 34.;
    if !a.str(2).is_empty() {
        p.push(centered(
            m,
            "xl",
            a.str(2),
            AXIS,
            TEXT_SECONDARY,
            (left + w) / 2.,
            PLOT_H + 42.,
        ));
        h += 18.;
    }
    for (s, c) in curves.iter().enumerate() {
        // Broken where it leaves the frame, so a pole is a gap and not a wall.
        let mut part: Vec<P> = Vec::new();
        let mut k = 0;
        let mut flush = |part: &mut Vec<P>, p: &mut Node| {
            if part.len() > 1 {
                p.push(Node::line(
                    format!("s{s}-{k}"),
                    std::mem::take(part),
                    SERIES[s],
                    2.,
                ));
                k += 1;
            }
            part.clear();
        };
        for (i, v) in c.iter().enumerate() {
            if v.is_finite() && *v <= hi && *v >= lo {
                part.push((px(i), 10. + PLOT_H * (1. - ((v - lo) / (hi - lo)) as f32)));
            } else {
                flush(&mut part, &mut p);
            }
        }
        flush(&mut part, &mut p);
    }
    g.push(p.at(0., top).size(w, h));
    Some(g.size(w, top + h))
}

/// A formula of one variable (any single letter): + − * / ^, implied products, common functions.
fn eval(s: &str, x: f64) -> Option<f64> {
    let mut e = Eval {
        c: s.trim().chars().collect(),
        i: 0,
        x,
        depth: 0,
    };
    if e.c.len() > 120 {
        return None;
    }
    let v = e.sum()?;
    (e.i == e.c.len()).then_some(v)
}

struct Eval {
    c: Vec<char>,
    i: usize,
    x: f64,
    depth: usize,
}

impl Eval {
    fn ws(&mut self) {
        while self.c.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: char) -> bool {
        self.ws();
        let hit = self.c.get(self.i) == Some(&c);
        self.i += usize::from(hit);
        hit
    }
    fn sum(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 40 {
            return None;
        }
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?;
            } else if self.eat('-') || self.eat('−') {
                v -= self.product()?;
            } else {
                self.depth -= 1;
                return Some(v);
            }
        }
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            if self.eat('*') || self.eat('·') || self.eat('×') {
                if self.eat('*') {
                    v = v.powf(self.unary()?); // `**`
                } else {
                    v *= self.unary()?;
                }
            } else if self.eat('/') {
                v /= self.unary()?;
            } else if self
                .c
                .get(self.i)
                .is_some_and(|c| c.is_alphabetic() || *c == '(')
            {
                v *= self.power()?;
            } else {
                return Some(v);
            }
        }
    }
    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') || self.eat('−') {
            Some(-self.unary()?)
        } else {
            self.power()
        }
    }
    fn power(&mut self) -> Option<f64> {
        let v = self.atom()?;
        self.ws();
        match self.c.get(self.i) {
            Some('^') => {
                self.i += 1;
                self.depth += 1;
                if self.depth > 40 {
                    return None;
                }
                let e = self.unary();
                self.depth -= 1;
                Some(v.powf(e?))
            }
            Some('²') => {
                self.i += 1;
                Some(v * v)
            }
            Some('³') => {
                self.i += 1;
                Some(v * v * v)
            }
            _ => Some(v),
        }
    }
    fn atom(&mut self) -> Option<f64> {
        self.ws();
        let c = *self.c.get(self.i)?;
        if c == '(' {
            self.i += 1;
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        let start = self.i;
        if c.is_ascii_digit() || c == '.' {
            while self
                .c
                .get(self.i)
                .is_some_and(|c| c.is_ascii_digit() || *c == '.')
            {
                self.i += 1;
            }
            return self.c[start..self.i]
                .iter()
                .collect::<String>()
                .parse()
                .ok();
        }
        while self.c.get(self.i).is_some_and(|c| c.is_alphabetic()) {
            self.i += 1;
        }
        let w: String = self.c[start..self.i].iter().collect();
        // log2(n), log₂(n), log10(n)
        let base = if w == "log" {
            let at = self.i;
            while self
                .c
                .get(self.i)
                .is_some_and(|c| c.is_ascii_digit() || *c == '₂')
            {
                self.i += 1;
            }
            match self.c[at..self.i].iter().collect::<String>().as_str() {
                "10" => 10.,
                _ => 2.,
            }
        } else {
            2.
        };
        let f: fn(f64, f64) -> f64 = match w.as_str() {
            "log" => |v, b| v.ln() / b.ln(),
            "lg" => |v, _| v.log2(),
            "ln" => |v, _| v.ln(),
            "sqrt" => |v, _| v.sqrt(),
            "exp" => |v, _| v.exp(),
            "sin" => |v, _| v.sin(),
            "cos" => |v, _| v.cos(),
            "tan" => |v, _| v.tan(),
            "abs" => |v, _| v.abs(),
            "pi" | "π" => return Some(std::f64::consts::PI),
            "e" => return Some(std::f64::consts::E),
            w if w.chars().count() == 1 => return Some(self.x),
            _ => return None,
        };
        // `log n` as well as `log(n)`.
        let v = self.power()?;
        Some(f(v, base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas() {
        for (f, want) in [
            ("n^2", 16.),
            ("2n + 1", 9.),
            ("n log n", 8.),
            ("n*log2(n)", 8.),
            ("-x^2", -16.),
            ("2^n", 16.),
            ("n**2", 16.),
            ("sqrt(x)/2", 1.),
            ("3(x-1)", 9.),
        ] {
            assert_eq!(eval(f, 4.), Some(want), "{f}");
        }
        assert_eq!(eval("n +", 1.), None);
        assert_eq!(eval(&"(".repeat(500), 1.), None);
    }

    #[test]
    fn axis_steps_are_round() {
        assert_eq!(scale(0., 42.), (0., 60., 20.));
        assert_eq!(scale(0., 100.), (0., 100., 25.));
    }
}
