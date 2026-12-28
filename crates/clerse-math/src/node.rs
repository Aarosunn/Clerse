pub type Row = Vec<Node>;

pub const DEEPEST: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Char(char),
    Sym(&'static Sym),
    Script { sub: Option<Row>, sup: Option<Row> },
    Frac(Row, Row),
    Root(Row),
    Fence(Fence),
    Group(Row),
    Raw(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fence {
    pub open: char,
    pub close: Option<char>,
    pub body: Row,
    pub only_marks_math: bool,
    pub hidden: bool,
}

impl Fence {
    pub fn open(open: char, body: Row) -> Self {
        Self {
            open,
            close: None,
            body,
            only_marks_math: false,
            hidden: false,
        }
    }
    pub fn closed(open: char, close: char, body: Row) -> Self {
        Self {
            close: Some(close),
            ..Self::open(open, body)
        }
    }

    pub(crate) fn is_left_right(&self) -> bool {
        self.open != '{' && self.close.is_some() && self.body.iter().any(Node::is_tall)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Letter,
    Function,
    Big,
    Operator,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Sym {
    pub typed: &'static str,
    pub latex: &'static str,
    pub drawn: &'static str,
    pub class: Class,
    pub kind: Kind,
}

const fn sym(
    typed: &'static str,
    latex: &'static str,
    drawn: &'static str,
    class: Class,
    kind: Kind,
) -> Sym {
    Sym {
        typed,
        latex,
        drawn,
        class,
        kind,
    }
}

const LONGEST_NAME: usize = 7;
pub static SYMS: [Sym; 67] = [
    sym("pi", "\\pi", "𝜋", Class::Ord, Kind::Letter),
    sym("theta", "\\theta", "𝜃", Class::Ord, Kind::Letter),
    sym("alpha", "\\alpha", "𝛼", Class::Ord, Kind::Letter),
    sym("beta", "\\beta", "𝛽", Class::Ord, Kind::Letter),
    sym("lambda", "\\lambda", "𝜆", Class::Ord, Kind::Letter),
    sym("sigma", "\\sigma", "𝜎", Class::Ord, Kind::Letter),
    sym("delta", "\\delta", "𝛿", Class::Ord, Kind::Letter),
    sym("mu", "\\mu", "𝜇", Class::Ord, Kind::Letter),
    sym("epsilon", "\\epsilon", "𝜖", Class::Ord, Kind::Letter),
    sym("omega", "\\omega", "𝜔", Class::Ord, Kind::Letter),
    sym("gamma", "\\gamma", "𝛾", Class::Ord, Kind::Letter),
    sym("zeta", "\\zeta", "𝜁", Class::Ord, Kind::Letter),
    sym("eta", "\\eta", "𝜂", Class::Ord, Kind::Letter),
    sym("iota", "\\iota", "𝜄", Class::Ord, Kind::Letter),
    sym("kappa", "\\kappa", "𝜅", Class::Ord, Kind::Letter),
    sym("rho", "\\rho", "𝜌", Class::Ord, Kind::Letter),
    sym("tau", "\\tau", "𝜏", Class::Ord, Kind::Letter),
    sym("upsilon", "\\upsilon", "𝜐", Class::Ord, Kind::Letter),
    sym("phi", "\\phi", "𝜙", Class::Ord, Kind::Letter),
    sym("chi", "\\chi", "𝜒", Class::Ord, Kind::Letter),
    sym("psi", "\\psi", "𝜓", Class::Ord, Kind::Letter),
    sym("Gamma", "\\Gamma", "Γ", Class::Ord, Kind::Letter),
    sym("Delta", "\\Delta", "Δ", Class::Ord, Kind::Letter),
    sym("Theta", "\\Theta", "Θ", Class::Ord, Kind::Letter),
    sym("Lambda", "\\Lambda", "Λ", Class::Ord, Kind::Letter),
    sym("Xi", "\\Xi", "Ξ", Class::Ord, Kind::Letter),
    sym("Pi", "\\Pi", "Π", Class::Ord, Kind::Letter),
    sym("Sigma", "\\Sigma", "Σ", Class::Ord, Kind::Letter),
    sym("Phi", "\\Phi", "Φ", Class::Ord, Kind::Letter),
    sym("Psi", "\\Psi", "Ψ", Class::Ord, Kind::Letter),
    sym("Omega", "\\Omega", "Ω", Class::Ord, Kind::Letter),
    sym("inf", "\\infty", "∞", Class::Ord, Kind::Letter),
    sym("sin", "\\sin", "sin", Class::Op, Kind::Function),
    sym("cos", "\\cos", "cos", Class::Op, Kind::Function),
    sym("tan", "\\tan", "tan", Class::Op, Kind::Function),
    sym("log", "\\log", "log", Class::Op, Kind::Function),
    sym("ln", "\\ln", "ln", Class::Op, Kind::Function),
    sym("exp", "\\exp", "exp", Class::Op, Kind::Function),
    sym("min", "\\min", "min", Class::Op, Kind::Big),
    sym("max", "\\max", "max", Class::Op, Kind::Big),
    sym("lim", "\\lim", "lim", Class::Op, Kind::Big),
    sym("sum", "\\sum", "∑", Class::Op, Kind::Big),
    sym("int", "\\int", "∫", Class::Op, Kind::Big),
    sym("*", "\\cdot", "⋅", Class::Bin, Kind::Operator),
    sym("+-", "\\pm", "±", Class::Bin, Kind::Operator),
    sym("!=", "\\neq", "≠", Class::Rel, Kind::Operator),
    sym("<=", "\\leq", "≤", Class::Rel, Kind::Operator),
    sym(">=", "\\geq", "≥", Class::Rel, Kind::Operator),
    sym("~=", "\\approx", "≈", Class::Rel, Kind::Operator),
    sym("->", "\\to", "→", Class::Rel, Kind::Operator),
    sym("in", "\\in", "∈", Class::Rel, Kind::Operator),
    sym("\\nu", "\\nu", "𝜈", Class::Ord, Kind::Letter),
    sym("\\xi", "\\xi", "𝜉", Class::Ord, Kind::Letter),
    sym(
        "\\varepsilon",
        "\\varepsilon",
        "𝜀",
        Class::Ord,
        Kind::Letter,
    ),
    sym("\\vartheta", "\\vartheta", "𝜗", Class::Ord, Kind::Letter),
    sym("\\varphi", "\\varphi", "𝜑", Class::Ord, Kind::Letter),
    sym("\\partial", "\\partial", "∂", Class::Ord, Kind::Letter),
    sym("\\nabla", "\\nabla", "∇", Class::Ord, Kind::Letter),
    sym("\\ldots", "\\ldots", "…", Class::Ord, Kind::Letter),
    sym("\\cdots", "\\cdots", "⋯", Class::Ord, Kind::Letter),
    sym("\\times", "\\times", "×", Class::Bin, Kind::Operator),
    sym("\\cup", "\\cup", "∪", Class::Bin, Kind::Operator),
    sym("\\cap", "\\cap", "∩", Class::Bin, Kind::Operator),
    sym("\\equiv", "\\equiv", "≡", Class::Rel, Kind::Operator),
    sym("\\propto", "\\propto", "∝", Class::Rel, Kind::Operator),
    sym("\\subset", "\\subset", "⊂", Class::Rel, Kind::Operator),
    sym(
        "\\Rightarrow",
        "\\Rightarrow",
        "⇒",
        Class::Rel,
        Kind::Operator,
    ),
];

const OTHER_COMMANDS: [(&str, &str); 4] = [
    ("\\ne", "!="),
    ("\\le", "<="),
    ("\\ge", ">="),
    ("\\rightarrow", "->"),
];

pub fn typed_sym(typed: &str) -> Option<&'static Sym> {
    SYMS.iter().find(|s| s.typed == typed)
}

pub fn latex_sym(command: &str) -> Option<&'static Sym> {
    let other = OTHER_COMMANDS.iter().find(|(other, _)| *other == command);
    match other {
        Some((_, typed)) => typed_sym(typed),
        None => SYMS.iter().find(|s| s.latex == command),
    }
}

impl Sym {
    pub fn is_word(&self) -> bool {
        self.typed.starts_with(|c: char| c.is_ascii_alphabetic())
    }
    pub fn is_command(&self) -> bool {
        self.typed.starts_with('\\')
    }
    pub fn is_slanted(&self) -> bool {
        self.drawn.starts_with(|c| ('𝛼'..='𝜛').contains(&c))
    }
    pub fn is_operand(&self) -> bool {
        self.kind != Kind::Operator
    }
    pub fn takes_next(&self) -> bool {
        matches!(self.kind, Kind::Function | Kind::Big)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Sub,
    Sup,
    Num,
    Den,
    Root,
    Fence,
    Group,
}

impl Slot {
    pub fn is_term(self) -> bool {
        !matches!(self, Slot::Root | Slot::Fence | Slot::Group)
    }
    pub fn is_script(self) -> bool {
        matches!(self, Slot::Sub | Slot::Sup)
    }
}

impl Node {
    pub fn slots(&self) -> &'static [Slot] {
        match self {
            Node::Char(_) | Node::Sym(_) | Node::Raw(_) => &[],
            Node::Script { sub, sup } => match (sub, sup) {
                (Some(_), Some(_)) => &[Slot::Sub, Slot::Sup],
                (Some(_), None) => &[Slot::Sub],
                (None, Some(_)) => &[Slot::Sup],
                (None, None) => &[],
            },
            Node::Frac(..) => &[Slot::Num, Slot::Den],
            Node::Root(_) => &[Slot::Root],
            Node::Fence(_) => &[Slot::Fence],
            Node::Group(_) => &[Slot::Group],
        }
    }

    pub fn slot(&self, slot: Slot) -> Option<&Row> {
        match (self, slot) {
            (Node::Script { sub, .. }, Slot::Sub) => sub.as_ref(),
            (Node::Script { sup, .. }, Slot::Sup) => sup.as_ref(),
            (Node::Frac(num, _), Slot::Num) => Some(num),
            (Node::Frac(_, den), Slot::Den) => Some(den),
            (Node::Root(body), Slot::Root) => Some(body),
            (Node::Fence(fence), Slot::Fence) => Some(&fence.body),
            (Node::Group(body), Slot::Group) => Some(body),
            _ => None,
        }
    }

    pub fn slot_mut(&mut self, slot: Slot) -> Option<&mut Row> {
        match (self, slot) {
            (Node::Script { sub, .. }, Slot::Sub) => sub.as_mut(),
            (Node::Script { sup, .. }, Slot::Sup) => sup.as_mut(),
            (Node::Frac(num, _), Slot::Num) => Some(num),
            (Node::Frac(_, den), Slot::Den) => Some(den),
            (Node::Root(body), Slot::Root) => Some(body),
            (Node::Fence(fence), Slot::Fence) => Some(&mut fence.body),
            (Node::Group(body), Slot::Group) => Some(body),
            _ => None,
        }
    }

    pub fn show(&mut self) {
        if let Node::Fence(fence) = self {
            fence.hidden = false;
        }
    }

    pub fn depth(&self) -> usize {
        let rows = self.slots().iter().filter_map(|&slot| self.slot(slot));
        let inner = rows.flatten().map(Node::depth).max();
        inner.unwrap_or(0) + usize::from(!self.slots().is_empty())
    }

    pub fn is_space(&self) -> bool {
        *self == Node::Char(' ')
    }

    pub fn is_letter(&self) -> bool {
        matches!(self, Node::Char(c) if c.is_alphabetic())
    }

    pub fn is_structure(&self) -> bool {
        match self {
            Node::Char(_) => false,
            Node::Sym(sym) => sym.is_command(),
            _ => true,
        }
    }

    pub fn is_operand(&self) -> bool {
        match self {
            Node::Char(c) => c.is_alphanumeric() || matches!(c, '.' | '!' | '\'' | '%'),
            Node::Sym(sym) => sym.is_operand(),
            _ => true,
        }
    }

    fn is_tall(&self) -> bool {
        match self {
            Node::Frac(..) => true,
            Node::Sym(sym) => matches!(sym.typed, "sum" | "int"),
            Node::Root(body) | Node::Group(body) => body.iter().any(Node::is_tall),
            Node::Fence(fence) => fence.body.iter().any(Node::is_tall),
            _ => false,
        }
    }

    pub fn takes_next(&self) -> bool {
        matches!(self, Node::Sym(sym) if sym.takes_next())
    }

    pub fn is_big(&self) -> bool {
        matches!(self, Node::Sym(sym) if sym.kind == Kind::Big)
    }
}

pub fn base_of<'a>(before: impl DoubleEndedIterator<Item = &'a Node>) -> Option<&'a Node> {
    let mut solid = before.rev().filter(|n| !n.is_space());
    solid.find(|n| !matches!(n, Node::Script { .. }))
}

pub fn without_group(mut row: Row) -> Row {
    if row.len() == 1
        && let Some(Node::Fence(fence)) = row.first_mut()
        && fence.close.is_some()
    {
        return std::mem::take(&mut fence.body);
    }
    row
}

pub fn segment(run: &[char], is_first: bool) -> Row {
    let mut out: Row = vec![];
    for &letter in run {
        push_letter(&mut out, letter);
    }
    if is_first {
        spell_lone_operator(&mut out);
    }
    out
}

fn is_in_a_longer_name(before: &[Node], sym: &Sym, letter: char) -> bool {
    let mut letters: Vec<char> = (before.iter().rev())
        .map_while(|n| char_of(n).filter(|c| c.is_alphabetic()))
        .take(LONGEST_NAME)
        .collect();
    letters.reverse();
    (0..=letters.len()).any(|from| {
        let mut start = String::from_iter(&letters[from..]);
        start.push_str(sym.typed);
        start.push(letter);
        SYMS.iter().any(|longer| longer.typed.starts_with(&start))
    })
}

pub fn spell_lone_operator(row: &mut Row) -> bool {
    let [Node::Sym(sym)] = row[..] else {
        return false;
    };
    if !sym.is_operand() {
        *row = sym.typed.chars().map(Node::Char).collect();
    }
    !sym.is_operand()
}

pub fn push_letter(out: &mut Row, letter: char) -> bool {
    if let Some(&Node::Sym(sym)) = out.last()
        && sym.is_word()
        && is_in_a_longer_name(&out[..out.len() - 1], sym, letter)
    {
        out.pop();
        out.extend(sym.typed.chars().map(Node::Char));
    }
    out.push(Node::Char(letter));
    let letters = out.iter().rev().take_while(|n| n.is_letter()).count();
    let from = out.len() - letters;
    let run: String = out[from..].iter().filter_map(char_of).collect();
    let starts_run = from == 0 || !matches!(&out[from - 1], Node::Sym(s) if s.is_word());
    let fits = |sym: &&Sym| {
        sym.is_word()
            && run.ends_with(sym.typed)
            && (sym.typed.len() > 2
                || matches!(sym.typed, "pi" | "mu")
                || (run == sym.typed && starts_run))
    };
    let Some(sym) = SYMS.iter().filter(fits).max_by_key(|s| s.typed.len()) else {
        return false;
    };
    out.truncate(out.len() - sym.typed.len());
    out.push(Node::Sym(sym));
    true
}

pub fn char_of(node: &Node) -> Option<char> {
    match node {
        Node::Char(c) => Some(*c),
        _ => None,
    }
}

pub fn pair(first: char, second: char) -> Option<&'static Sym> {
    let typed = String::from_iter([first, second]);
    typed_sym(&typed).filter(|sym| !sym.is_word())
}
