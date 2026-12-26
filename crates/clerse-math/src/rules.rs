use std::ops::Range;

use crate::node::{DEEPEST, Kind, Node, SYMS, Slot, Sym, char_of, pair, typed_sym};
use crate::typed::MATH_SIGNS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Ch(char),
    Solid,
    Stop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Near {
    pub is_there: bool,
    pub takes_next: bool,
    pub integral: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Growth {
    pub from_left: usize,
    pub from_right: usize,
    pub joined: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guess {
    Math,
    Unsure,
    Text,
}

const LONGEST_INDEX: usize = 2;
const COMMON_WORDS: &str = " ad ah al am an as at be by do eg eh em er ex go ha he hi hm id ie if is \
it jr la lo me mr ms my nd no of oh ok on or ox ph pm pp ps qa rd re so st th to tv ug uh um up us ve \
vs we ya ye yo js ts py rs go db os pc ui ux ai ml io ip pr ci cd vm ";
const LETTER_PAIRS: &str = " a/c b/w c/o d/c i/o m/s n/a p/e q/a r/w s/o w/e w/o y/n ";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Sign,
    In,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kinds {
    Space,
    Num,
    Word {
        good: bool,
        sym: Option<&'static Sym>,
    },
    Op(Op),
    Group {
        good: bool,
    },
    Solid,
    Slash,
    Under,
    Punct(char),
    Bad(char),
}

#[derive(Clone, Copy, Debug)]
struct Token {
    kind: Kinds,
    start: usize,
    end: usize,
}

impl Token {
    fn len(&self) -> usize {
        self.end - self.start
    }
    fn is_chained(&self) -> bool {
        matches!(
            self.kind,
            Kinds::Num
                | Kinds::Word { .. }
                | Kinds::Group { .. }
                | Kinds::Solid
                | Kinds::Slash
                | Kinds::Under
        )
    }
    fn sym(&self) -> Option<&'static Sym> {
        match self.kind {
            Kinds::Word { sym, .. } => sym,
            _ => None,
        }
    }
    fn takes_next(&self) -> bool {
        self.sym().is_some_and(Sym::takes_next)
    }
    fn is_big(&self) -> bool {
        self.sym().is_some_and(|s| s.kind == Kind::Big)
    }
}

fn char_at(signs: &[Sign], at: usize) -> Option<char> {
    match signs.get(at) {
        Some(Sign::Ch(c)) => Some(*c),
        _ => None,
    }
}

fn run(signs: &[Sign], from: usize, fits: impl Fn(char) -> bool) -> usize {
    let signs = signs[from..].iter();
    signs
        .take_while(|s| matches!(s, Sign::Ch(c) if fits(*c)))
        .count()
}

fn text_of(signs: &[Sign]) -> String {
    let char_of = |s: &Sign| match s {
        Sign::Ch(c) => *c,
        _ => '\u{fffc}',
    };
    signs.iter().map(char_of).collect()
}

fn word(typed: &str) -> Kinds {
    let sym = typed_sym(typed);
    if sym.is_some_and(|s| s.kind == Kind::Operator) {
        return Kinds::Op(Op::In);
    }
    let short = match typed.chars().count() {
        1 => true,
        2 => {
            let small = typed.to_lowercase();
            let is_acronym = typed.chars().all(char::is_uppercase);
            typed.is_ascii() && !is_acronym && !COMMON_WORDS.contains(&format!(" {small} "))
        }
        _ => false,
    };
    Kinds::Word {
        good: sym.is_some() || short,
        sym,
    }
}

fn group_lengths(signs: &[Sign]) -> Vec<usize> {
    let (mut opened, mut lengths) = (vec![], vec![0; signs.len()]);
    for (at, sign) in signs.iter().enumerate() {
        match sign {
            Sign::Ch('(' | '[') => opened.push(at),
            Sign::Ch(')' | ']') => {
                if let Some(open) = opened.pop() {
                    lengths[open] = at + 1 - open;
                }
            }
            _ => {}
        }
    }
    lengths
}

fn tokens(signs: &[Sign]) -> Vec<Token> {
    tokens_inside(signs, &group_lengths(signs), 0)
}

fn tokens_inside(signs: &[Sign], groups: &[usize], depth: usize) -> Vec<Token> {
    let mut out = vec![];
    let mut at = 0;
    while at < signs.len() {
        let (kind, len) = match signs[at] {
            Sign::Solid => (Kinds::Solid, 1),
            Sign::Stop => (Kinds::Bad(' '), 1),
            Sign::Ch(c) => match groups[at] {
                0 => token(signs, at, c),
                len => {
                    let inner = at + 1..at + len - 1;
                    let good = depth < DEEPEST && {
                        let (signs, groups) = (&signs[inner.clone()], &groups[inner]);
                        let tokens = tokens_inside(signs, groups, depth + 1);
                        reads_as_math(&tokens, signs, Care::Loose)
                    };
                    (Kinds::Group { good }, len)
                }
            },
        };
        out.push(Token {
            kind,
            start: at,
            end: at + len,
        });
        at += len;
    }
    out
}

fn token(signs: &[Sign], at: usize, c: char) -> (Kinds, usize) {
    if c.is_ascii_digit() {
        let mut len = run(signs, at, |c| c.is_ascii_digit());
        while matches!(char_at(signs, at + len), Some('.' | ','))
            && char_at(signs, at + len + 1).is_some_and(|c| c.is_ascii_digit())
        {
            len += 1 + run(signs, at + len + 1, |c| c.is_ascii_digit());
        }
        return (Kinds::Num, len);
    }
    if c.is_alphabetic() {
        let len = run(signs, at, char::is_alphabetic);
        return (word(&text_of(&signs[at..at + len])), len);
    }
    if let Some(sym) = char_at(signs, at + 1).and_then(|next| pair(c, next)) {
        let op = if sym.typed == "+-" {
            Op::Sign
        } else {
            Op::Other
        };
        return (Kinds::Op(op), 2);
    }
    let kind = match c {
        ' ' => Kinds::Space,
        '+' | '-' => Kinds::Op(Op::Sign),
        '*' | '=' | '<' | '>' => Kinds::Op(Op::Other),
        c if MATH_SIGNS.contains(c) => Kinds::Op(Op::Other),
        '/' => Kinds::Slash,
        '_' => Kinds::Under,
        '.' | ',' | ';' | ':' | '?' | '!' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''
        | '|' => Kinds::Punct(c),
        c => Kinds::Bad(c),
    };
    (kind, 1)
}

fn chain_after(tokens: &[Token], from: usize) -> usize {
    let mut end = from;
    while tokens.get(end).is_some_and(Token::is_chained) {
        end += 1;
    }
    if end > from && tokens[end - 1].kind == Kinds::Under {
        end -= 1;
    }
    end
}

fn chain_before(tokens: &[Token], end: usize) -> usize {
    let chained = tokens[..end].iter().rev().take_while(|t| t.is_chained());
    end - chained.count()
}

fn may_be_date(a: &str, b: &str) -> bool {
    let (Ok(a_is), Ok(b_is)) = (a.parse::<u32>(), b.parse::<u32>()) else {
        return false;
    };
    let is_day_and_month = |day: u32, month: u32| day <= 31 && month <= 12;
    let is_year = |n: u32| (1900..=2100).contains(&n);
    a.len() > 1 && a.starts_with('0')
        || b.len() > 1 && b.starts_with('0')
        || a_is == b_is
        || is_year(a_is)
        || is_year(b_is)
        || (is_day_and_month(a_is, b_is) || is_day_and_month(b_is, a_is))
            && (a_is >= 10 || b_is >= 10)
}

#[derive(Clone, Copy, PartialEq)]
enum Care {
    Strict,
    Loose,
}

fn chain_is_good(chain: &[Token], signs: &[Sign], care: Care) -> bool {
    let slashes = chain.iter().filter(|t| t.kind == Kinds::Slash).count();
    if chain.is_empty() || slashes > 1 {
        return false;
    }
    let strict = care == Care::Strict;
    let typed = |t: &Token| text_of(&signs[t.start..t.end]);
    let is_short = |t: &Token| {
        !strict || t.len() == 1 || t.sym().is_some() || typed(t).starts_with('d') || !is_word(t)
    };
    chain.iter().enumerate().all(|(i, token)| {
        let (before, after) = (i.checked_sub(1).map(|b| &chain[b]), chain.get(i + 1));
        match token.kind {
            Kinds::Word { good, .. } => good,
            Kinds::Group { good } => good,
            Kinds::Num => !matches!(
                before.map(|b| b.kind),
                Some(Kinds::Word { .. } | Kinds::Group { .. }) if strict
            ),
            Kinds::Slash => match (before, after) {
                (Some(a), Some(b)) if a.kind == Kinds::Num && b.kind == Kinds::Num => {
                    !strict || !may_be_date(&typed(a), &typed(b))
                }
                (Some(a), Some(b)) if strict && is_word(a) && is_word(b) => {
                    let both = format!("{}/{}", typed(a), typed(b));
                    is_short(a) && is_short(b) && !is_letter_pair(&both)
                }
                (Some(a), Some(b)) => is_short(a) && is_short(b),
                _ => false,
            },
            Kinds::Under => {
                before.is_some_and(|b| b.is_big() || (is_word(b) && b.len() == 1))
                    && after.is_some_and(|a| a.kind != Kinds::Slash)
            }
            _ => true,
        }
    })
}

fn is_word(token: &Token) -> bool {
    matches!(token.kind, Kinds::Word { .. })
}

fn is_letter_pair(typed: &str) -> bool {
    let is_acronym = typed.chars().filter(|c| *c != '/').all(char::is_uppercase);
    is_acronym || LETTER_PAIRS.contains(&format!(" {} ", typed.to_lowercase()))
}

fn good_chain(tokens: &[Token], signs: &[Sign], from: usize, end: usize) -> bool {
    let starts_free = match from.checked_sub(1).map(|b| tokens[b].kind) {
        Some(Kinds::Punct('.' | '\'')) => false,
        Some(Kinds::Bad('$')) => tokens[from].kind != Kinds::Num,
        Some(Kinds::Bad(_)) => false,
        _ => true,
    };
    let ends_free = !matches!(tokens.get(end).map(|t| t.kind), Some(Kinds::Bad(_)));
    starts_free && ends_free && chain_is_good(&tokens[from..end], signs, Care::Strict)
}

fn is_unary(tokens: &[Token], at: usize) -> bool {
    let is_attached = tokens.get(at + 1).is_some_and(Token::is_chained);
    let before = at.checked_sub(1).map(|b| tokens[b].kind);
    let is_free = match before {
        None | Some(Kinds::Space | Kinds::Op(_) | Kinds::Punct(_)) => true,
        Some(_) => false,
    };
    tokens[at].kind == Kinds::Op(Op::Sign) && is_attached && is_free
}

fn can_hold_things(token: &Token, signs: &[Sign]) -> bool {
    match token.kind {
        Kinds::Group { .. } | Kinds::Solid => true,
        Kinds::Word { sym, .. } => {
            sym.is_some_and(|s| s.kind == Kind::Letter)
                || matches!(char_at(signs, token.start), Some(c) if c.is_uppercase())
        }
        _ => false,
    }
}

fn skip_space(tokens: &[Token], from: usize) -> usize {
    let spaces = tokens[from..].iter().take_while(|t| t.kind == Kinds::Space);
    from + spaces.count()
}

fn reads_as_math(tokens: &[Token], signs: &[Sign], care: Care) -> bool {
    let (mut at, mut wants_operand, mut takes_next, mut integral) = (0, true, false, false);
    loop {
        at = skip_space(tokens, at);
        let Some(token) = tokens.get(at) else {
            return !wants_operand;
        };
        match token.kind {
            Kinds::Op(_) if wants_operand => {
                if token.kind != Kinds::Op(Op::Sign) {
                    return false;
                }
                at += 1;
            }
            Kinds::Op(_) | Kinds::Punct(',') if !wants_operand => {
                let next = tokens.get(skip_space(tokens, at + 1));
                let is_in = token.kind == Kinds::Op(Op::In);
                if is_in && !next.is_some_and(|n| can_hold_things(n, signs)) {
                    return false;
                }
                wants_operand = true;
                at += 1;
            }
            _ if token.is_chained() => {
                let end = chain_after(tokens, at);
                let is_differential = integral && is_word(token) && token.len() == 2;
                let follows = wants_operand || takes_next || is_differential;
                let is_good = match care {
                    Care::Strict => good_chain(tokens, signs, at, end),
                    Care::Loose => chain_reads(&tokens[at..end]),
                };
                if !follows || !is_good {
                    return false;
                }
                integral |= tokens[at..end].iter().any(is_integral);
                takes_next =
                    tokens[at..end].iter().any(Token::is_big) || tokens[end - 1].takes_next();
                wants_operand = false;
                at = end;
            }
            _ => return false,
        }
    }
}

fn is_integral(token: &Token) -> bool {
    token.sym().is_some_and(|s| s.typed == "int")
}

fn chain_reads(chain: &[Token]) -> bool {
    !chain.is_empty()
        && chain[0].kind != Kinds::Slash
        && chain.iter().all(|t| {
            !matches!(
                t.kind,
                Kinds::Word { good: false, .. } | Kinds::Group { good: false }
            )
        })
}

pub fn is_name(index: &str, goes_on: bool) -> bool {
    let is_number = index.chars().all(|c| c.is_ascii_digit());
    let is_known = SYMS
        .iter()
        .any(|s| s.is_word() && s.typed.starts_with(index));
    goes_on || !is_number && index.chars().count() > LONGEST_INDEX && !is_known
}

pub fn has_words(row: &[Node]) -> bool {
    let is_part = |n: &Node| n.is_letter() || matches!(n, Node::Sym(s) if s.is_word());
    let mut runs = row.chunk_by(|a, b| is_part(a) == is_part(b));
    let inner = |n: &Node| {
        let slots = n.slots().iter();
        let mut rows = slots
            .filter(|s| !matches!(s, Slot::Sub | Slot::Sup))
            .filter_map(|&s| n.slot(s));
        rows.any(|row| has_words(row))
    };
    runs.any(|run| is_part(&run[0]) && is_normal_word(run)) || row.iter().any(inner)
}

pub fn has_phrase(row: &[Node]) -> bool {
    let is_part = |n: &Node| n.is_letter() || matches!(n, Node::Sym(s) if s.is_word());
    let words: Vec<_> = row.chunk_by(|a, b| is_part(a) == is_part(b)).collect();
    words.windows(3).any(|near| {
        let [a, gap, b] = near else { return false };
        let is_word = |word: &[Node]| word.len() > 1 && word.iter().all(is_part);
        gap.iter().all(Node::is_space)
            && is_word(a)
            && is_word(b)
            && (is_normal_word(a) || is_normal_word(b))
    })
}

fn is_normal_word(run: &[Node]) -> bool {
    let letters: String = run.iter().filter_map(char_of).collect();
    if letters.chars().count() == run.len() {
        return matches!(word(&letters), Kinds::Word { good: false, .. });
    }
    let stands_alone =
        |n: &Node| matches!(n, Node::Sym(s) if matches!(s.kind, Kind::Operator | Kind::Big));
    letters.chars().count() > 1 || (run.len() > 1 && run.iter().any(stands_alone))
}

pub fn guess(signs: &[Sign]) -> Guess {
    let tokens = tokens(signs);
    let typed = text_of(signs);
    let has = |kind: Kinds| tokens.iter().any(|t| t.kind == kind);
    let binary = |t: usize| matches!(tokens[t].kind, Kinds::Op(_)) && !is_unary(&tokens, t);
    let is_named = |t: &Token| {
        t.sym()
            .is_some_and(|s| s.kind == Kind::Letter && !s.typed.starts_with(char::is_uppercase))
    };
    let is_limit_word = |t: &Token| t.sym().is_some_and(|s| matches!(s.typed, "min" | "max"));
    let is_applied = |t: usize| {
        let next = tokens.get(t + 1).map(|n| n.kind);
        tokens[t].takes_next()
            && next.is_some_and(|n| n != Kinds::Space || !is_limit_word(&tokens[t]))
    };
    let is_evident = typed.contains("+-")
        || has(Kinds::Slash)
        || has(Kinds::Under)
        || tokens.iter().any(is_named)
        || (0..tokens.len()).any(|t| binary(t) || is_applied(t));
    let is_coefficient = tokens.len() == 2 && tokens[0].kind == Kinds::Num && is_word(&tokens[1]);
    if !reads_as_math(&tokens, signs, Care::Loose) || !(is_evident || is_coefficient) {
        return Guess::Text;
    }
    let is_range = !has(Kinds::Space)
        && tokens.iter().any(|t| t.kind == Kinds::Op(Op::Sign))
        && !typed.contains('+')
        && (tokens.iter()).all(|t| t.kind == Kinds::Num || t.kind == Kinds::Op(Op::Sign));
    let is_date_or_version = typed.split([' ', ',']).any(|part| {
        let parts_by = |sign: char| {
            let is_number = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
            part.split(sign).count() == 3 && part.split(sign).all(is_number)
        };
        parts_by('-') || parts_by('.')
    });
    let is_label = matches!(typed.split_once('-'), Some((a, b))
        if a.chars().count() == 1 && a.chars().all(char::is_uppercase)
            && !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()));
    let is_letter_range = matches!(tokens[..], [a, op, b]
        if is_word(&a) && op.kind == Kinds::Op(Op::Sign) && is_word(&b)
            && typed.contains('-') && a.sym().is_none() && b.sym().is_none());
    if is_date_or_version {
        return Guess::Text;
    }
    let is_sure = is_evident
        && !is_range
        && !is_letter_range
        && !is_label
        && reads_as_math(&joined_slashes(&tokens), signs, Care::Strict);
    if is_sure { Guess::Math } else { Guess::Unsure }
}

fn joined_slashes(tokens: &[Token]) -> Vec<Token> {
    let near_slash = |t: usize| {
        tokens.get(t + 1).is_some_and(|n| n.kind == Kinds::Slash)
            || t.checked_sub(1)
                .is_some_and(|p| tokens[p].kind == Kinds::Slash)
    };
    (0..tokens.len())
        .filter(|&t| tokens[t].kind != Kinds::Space || !near_slash(t))
        .map(|t| tokens[t])
        .collect()
}

pub fn grow(signs: &[Sign], left: Near, right: Near) -> Growth {
    let tokens = tokens(signs);
    let chars =
        |tokens_from_left: usize| tokens_from_left.checked_sub(1).map_or(0, |t| tokens[t].end);
    if left.is_there {
        let (end, joined) = grow_right(&tokens, signs, left, right.is_there);
        if joined {
            return Growth {
                from_left: signs.len(),
                from_right: 0,
                joined,
            };
        }
        let from_right = if right.is_there {
            grow_left(&tokens[end..], signs, chars(end))
        } else {
            0
        };
        return Growth {
            from_left: chars(end),
            from_right,
            joined,
        };
    }
    Growth {
        from_right: if right.is_there {
            grow_left(&tokens, signs, 0)
        } else {
            0
        },
        ..Growth::default()
    }
}

fn grow_right(tokens: &[Token], signs: &[Sign], left: Near, meets_right: bool) -> (usize, bool) {
    let mut done = 0;
    let (mut takes_next, mut integral) = (left.takes_next, left.integral);
    let attached = chain_after(tokens, 0);
    if attached > 0 {
        if !good_chain(tokens, signs, 0, attached) {
            return (0, false);
        }
        done = attached;
        takes_next = tokens[attached - 1].takes_next();
    }
    if done == tokens.len() {
        return (done, meets_right);
    }
    loop {
        let at = skip_space(tokens, done);
        let Some(token) = tokens.get(at) else {
            return if meets_right && takes_next {
                (tokens.len(), true)
            } else {
                (done, false)
            };
        };
        let (from, is_wanted) = if let Kinds::Op(op) = token.kind {
            let mut next = skip_space(tokens, at + 1);
            if next < tokens.len() && op != Op::Sign && is_unary(tokens, next) {
                next += 1;
            }
            if next == tokens.len() {
                return match (meets_right, op) {
                    (true, _) => (next, true),
                    (false, Op::In) => (done, false),
                    (false, _) => (at + 1, false),
                };
            }
            let fits = op != Op::In || can_hold_things(&tokens[next], signs);
            (next, fits)
        } else {
            let end = chain_after(tokens, at);
            let calls = token.takes_next()
                && end > at + 1
                && matches!(tokens[at + 1].kind, Kinds::Group { .. } | Kinds::Solid);
            let is_differential = integral
                && token.len() == 2
                && char_at(signs, token.start) == Some('d')
                && is_word(token);
            (at, takes_next || calls || is_differential)
        };
        let end = chain_after(tokens, from);
        if !is_wanted || end == from || !good_chain(tokens, signs, from, end) {
            return (done, false);
        }
        done = end;
        integral |= tokens[from..end].iter().any(is_integral);
        takes_next = tokens[end - 1].takes_next();
        if done == tokens.len() && meets_right {
            return (done, true);
        }
    }
}

fn grow_left(tokens: &[Token], signs: &[Sign], limit: usize) -> usize {
    let mut from = chain_before(tokens, tokens.len());
    if from < tokens.len() && !good_chain(tokens, signs, from, tokens.len()) {
        return 0;
    }
    loop {
        let mut at = from;
        while at > 0 && tokens[at - 1].kind == Kinds::Space {
            at -= 1;
        }
        let Some(before) = at.checked_sub(1) else {
            break;
        };
        if matches!(tokens[before].kind, Kinds::Op(_)) {
            let mut end = before;
            while end > 0 && tokens[end - 1].kind == Kinds::Space {
                end -= 1;
            }
            let start = chain_before(tokens, end);
            if start < end && good_chain(tokens, signs, start, end) {
                from = start;
                continue;
            }
            let follows = before
                .checked_sub(1)
                .is_none_or(|b| matches!(tokens[b].kind, Kinds::Space | Kinds::Punct(_)));
            if tokens[before].kind == Kinds::Op(Op::Sign) && at == from && follows {
                from = before;
            }
            break;
        }
        let start = chain_before(tokens, at);
        let is_wanted = start < at && at < from && tokens[at - 1].takes_next();
        if !is_wanted || !good_chain(tokens, signs, start, at) {
            break;
        }
        from = start;
    }
    let first = tokens.get(from).map_or(signs.len(), |t| t.start);
    signs.len() - first.max(limit)
}

pub fn base_before(signs: &[Sign]) -> Option<usize> {
    let tokens = tokens(signs);
    let from = chain_before(&tokens, tokens.len());
    (from < tokens.len() && good_chain(&tokens, signs, from, tokens.len()))
        .then(|| signs.len() - tokens[from].start)
}

pub fn letter_before(signs: &[Sign]) -> bool {
    let is_letter = matches!(signs.last(), Some(Sign::Ch(c)) if c.is_alphabetic());
    let before = signs.len().checked_sub(2).and_then(|at| signs.get(at));
    let is_alone = !matches!(before, Some(Sign::Ch(c)) if c.is_alphabetic() || *c == '_');
    let has_slash = |chars: usize| signs[signs.len() - chars..].contains(&Sign::Ch('/'));
    is_letter && is_alone && base_before(signs).is_some_and(|chars| !has_slash(chars))
}

pub fn root_before(signs: &[Sign]) -> bool {
    let Some(start) = signs.len().checked_sub(4) else {
        return false;
    };
    let before = &signs[..start];
    let is_free = match before.last() {
        Some(Sign::Ch(c)) if c.is_ascii_digit() => base_before(before).is_some(),
        Some(Sign::Ch(c)) => {
            !c.is_alphanumeric() && !matches!(c, '.' | '_' | '/' | '\\' | '@' | '#')
        }
        Some(Sign::Stop) => false,
        Some(Sign::Solid) | None => true,
    };
    is_free && text_of(&signs[start..]) == "sqrt"
}

pub fn phrase_at(signs: &[Sign], at: usize) -> Option<Range<usize>> {
    phrase_inside(signs, at, 0)
}

fn phrase_inside(signs: &[Sign], at: usize, depth: usize) -> Option<Range<usize>> {
    let tokens = tokens(signs);
    let holds = |t: &Token| t.start < at && at <= t.end;
    let is_part = |t: &Token| !matches!(t.kind, Kinds::Space | Kinds::Punct(_));
    let found = (tokens.iter().position(|t| holds(t) && is_part(t)))
        .or_else(|| tokens.iter().position(|t| t.start == at && is_part(t)))
        .or_else(|| {
            let before = tokens.iter().filter(|t| t.end <= at);
            let spaces = before.rev().take_while(|t| t.kind == Kinds::Space);
            let end = at - spaces.map(Token::len).sum::<usize>();
            tokens.iter().position(|t| t.end == end && is_part(t))
        })?;
    let token = tokens[found];
    if depth < DEEPEST
        && matches!(token.kind, Kinds::Group { .. })
        && holds(&token)
        && at < token.end
    {
        let inner = &signs[token.start + 1..token.end - 1];
        if guess(inner) == Guess::Text {
            let from = token.start + 1;
            let range = phrase_inside(inner, at - from, depth + 1)?;
            return Some(range.start + from..range.end + from);
        }
    }
    if matches!(token.kind, Kinds::Op(_)) && found == 0 {
        return Some(token.start..token.end);
    }
    let core = if matches!(token.kind, Kinds::Op(_)) {
        found..found + 1
    } else {
        let from = chain_before(&tokens, found + 1).min(found);
        from..chain_after(&tokens, found).max(found + 1)
    };
    let (first, last) = (tokens[core.start].start, tokens[core.end - 1].end);
    let is_plain =
        !matches!(token.kind, Kinds::Op(_)) && !good_chain(&tokens, signs, core.start, core.end);
    if is_plain {
        return Some(first..last);
    }
    let near = Near {
        is_there: true,
        ..Near::default()
    };
    let before = grow(&signs[..first], Near::default(), near).from_right;
    let after = grow(&signs[last..], near, Near::default()).from_left;
    Some(first - before..last + after)
}
