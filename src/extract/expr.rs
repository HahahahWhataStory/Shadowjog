//! Expressions. Arithmetic is 16-bit in the original. Every expression carries
//! the interval it can take as a Lua integer, and u16() and friends appear only
//! where wrapping could be observed.
use super::rom::{API, Width};

/// Expressions refer to each other by their place in `Trees`. Several can share
/// one, and a change to it shows in all of them.
pub(super) type Id = usize;
pub(super) type Range = (i64, i64);
pub(super) const U8: Range = (0, 255);
pub(super) const S8: Range = (-128, 127);
pub(super) const U16: Range = (0, 65535);
pub(super) const S16: Range = (-32768, 32767);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Target {
    Service(u32),
    Script(usize),
    /// A local function, by its place in `Script::funcs`.
    Sub(usize),
    Lib(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Const(i64),
    Var(usize),
    /// Function and position.
    Param(usize, usize),
    /// Its number, and the value it holds.
    Temp(usize, Id),
    Mem(u32, Width),
    Call(Target),
    Bin(&'static str),
    Un(&'static str),
    Wrap(&'static str),
    Cmp(&'static str),
    And,
    Or,
    Not,
    /// A truth value as a number, -1 or 0.
    Flag,
    True,
    False,
}

#[derive(Clone, Debug)]
pub(super) struct Node {
    pub kind: Kind,
    pub a: Vec<Id>,
    pub lo: i64,
    pub hi: i64,
    pub truth: bool,
    /// When the original evaluates it.
    pub seq: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Acts on the game.
    Write,
    /// Reads the game.
    Read,
    /// Reads a variable.
    Var,
    /// Calls a local function.
    Sub,
}

#[derive(Default)]
pub(super) struct Trees(pub Vec<Node>);

impl std::ops::Index<Id> for Trees {
    type Output = Node;
    fn index(&self, i: Id) -> &Node {
        &self.0[i]
    }
}
impl std::ops::IndexMut<Id> for Trees {
    fn index_mut(&mut self, i: Id) -> &mut Node {
        &mut self.0[i]
    }
}

fn wrap_name(r: Range) -> &'static str {
    match r {
        U8 => "u8",
        S8 => "s8",
        U16 => "u16",
        S16 => "s16",
        _ => unreachable!(),
    }
}

impl Trees {
    pub fn add(&mut self, kind: Kind, a: Vec<Id>, (lo, hi): Range, truth: bool) -> Id {
        let seq = self.0.len();
        self.0.push(Node {
            kind,
            a,
            lo,
            hi,
            truth,
            seq,
        });
        seq
    }
    pub fn value(&mut self, kind: Kind, a: Vec<Id>, range: Range) -> Id {
        self.add(kind, a, range, false)
    }
    pub fn truth(&mut self, kind: Kind, a: Vec<Id>) -> Id {
        self.add(kind, a, U16, true)
    }
    pub fn constant(&mut self, v: i64) -> Id {
        self.value(Kind::Const(v), vec![], (v, v))
    }
    pub fn known(&self, e: Id) -> Option<i64> {
        match self[e].kind {
            Kind::Const(v) => Some(v),
            _ => None,
        }
    }
    pub fn inside(&self, e: Id, r: Range) -> bool {
        r.0 <= self[e].lo && self[e].hi <= r.1
    }
    /// The parts of an expression in the order Lua evaluates them.
    pub fn walk(&self, e: Id) -> Vec<Id> {
        fn visit(t: &Trees, e: Id, out: &mut Vec<Id>) {
            for &x in &t[e].a {
                visit(t, x, out)
            }
            out.push(e)
        }
        let mut out = vec![];
        visit(self, e, &mut out);
        out
    }
    pub fn number(&mut self, e: Id) -> Id {
        if self[e].truth {
            self.value(Kind::Flag, vec![e], (-1, 0))
        } else {
            e
        }
    }
    pub fn wrap(&mut self, e: Id, r: Range) -> Id {
        let mut e = self.number(e);
        if self.inside(e, r) {
            return e;
        }
        if let Some(v) = self.known(e) {
            return self.constant((v - r.0).rem_euclid(r.1 - r.0 + 1) + r.0);
        }
        // A wrap is idempotent below a narrower or equal one.
        let name = wrap_name(r);
        while let Kind::Wrap(inner) = self[e].kind
            && (matches!(name, "u8" | "s8") || matches!(inner, "u16" | "s16"))
        {
            e = self[e].a[0]
        }
        if self.inside(e, r) {
            return e;
        }
        self.value(Kind::Wrap(name), vec![e], r)
    }
    pub fn negate(&mut self, e: Id) -> Id {
        let a = self[e].a.clone();
        match self[e].kind {
            Kind::Not => a[0],
            Kind::Cmp(op) => {
                let op = match op {
                    "==" => "~=",
                    "~=" => "==",
                    "<" => ">=",
                    ">=" => "<",
                    ">" => "<=",
                    _ => ">",
                };
                self.truth(Kind::Cmp(op), a)
            }
            kind @ (Kind::And | Kind::Or)
                if a.iter()
                    .all(|&x| matches!(self[x].kind, Kind::Cmp(_) | Kind::Not)) =>
            {
                let a = a.into_iter().map(|x| self.negate(x)).collect();
                let other = if kind == Kind::And {
                    Kind::Or
                } else {
                    Kind::And
                };
                self.truth(other, a)
            }
            _ => self.truth(Kind::Not, vec![e]),
        }
    }
    /// The truth value behind a number that was made from one.
    fn flagged(&self, e: Id) -> Option<Id> {
        match self[e].kind {
            Kind::Flag => Some(self[e].a[0]),
            Kind::Wrap(_) if self[self[e].a[0]].kind == Kind::Flag => Some(self[self[e].a[0]].a[0]),
            _ => None,
        }
    }
    pub fn condition(&mut self, e: Id) -> Id {
        if self[e].truth {
            return e;
        }
        if let Some(v) = self.known(e) {
            let kind = if v & 0xffff != 0 {
                Kind::True
            } else {
                Kind::False
            };
            return self.truth(kind, vec![]);
        }
        if let Some(x) = self.flagged(e) {
            return x;
        }
        if let Kind::Bin(op @ ("&" | "|")) = self[e].kind
            && self[e].a.iter().any(|&x| self.flagged(x).is_some())
        {
            let a = self[e].a.clone();
            let a = a.into_iter().map(|x| self.condition(x)).collect();
            return self.truth(if op == "&" { Kind::And } else { Kind::Or }, a);
        }
        let zero = self.constant(0);
        self.compare("~=", e, zero)
    }
    fn compare(&mut self, op: &'static str, a: Id, b: Id) -> Id {
        let equality = matches!(op, "==" | "~=");
        for (x, y) in [(a, b), (b, a)] {
            if equality
                && self[x].truth
                && let Some(v) = self.known(y)
            {
                match v & 0xffff {
                    0 => return if op == "~=" { x } else { self.negate(x) },
                    0xffff => return if op == "==" { x } else { self.negate(x) },
                    _ => {}
                }
            }
        }
        let (mut a, mut b) = (self.number(a), self.number(b));
        if equality {
            // Equal modulo 65536 is equal when the operands are less than that apart.
            for (x, mut y) in [(a, b), (b, a)] {
                if let Some(v) = self.known(x)
                    && self.known(y).is_none()
                {
                    if !self.inside(y, U16) && !self.inside(y, S16) {
                        y = self.wrap(y, U16)
                    }
                    let mut v = v & 0xffff;
                    if v > self[y].hi && v - 65536 >= self[y].lo.min(-1) {
                        v -= 65536
                    }
                    let x = self.constant(v);
                    return self.truth(Kind::Cmp(op), vec![y, x]);
                }
            }
            if self[a].hi.max(self[b].hi) - self[a].lo.min(self[b].lo) > 65535 {
                a = self.wrap(a, U16);
                b = self.wrap(b, U16)
            }
        } else {
            a = self.wrap(a, U16);
            b = self.wrap(b, U16)
        }
        self.truth(Kind::Cmp(op), vec![a, b])
    }
    fn quirk(&mut self, name: &'static str, a: Id, b: Id) -> Id {
        self.truth(Kind::Call(Target::Lib(name)), vec![a, b])
    }
    pub fn binary(&mut self, op: u32, a: Id, b: Id) -> Id {
        let both = self[a].truth && self[b].truth;
        match op {
            0x7e if both => return self.truth(Kind::And, vec![a, b]),
            0x80 if both => return self.truth(Kind::Or, vec![a, b]),
            0xaa | 0xb0 => return self.compare("==", a, b),
            0xb2 | 0xb8 => return self.compare("~=", a, b),
            _ => {}
        }
        let (mut a, mut b) = (self.number(a), self.number(b));
        let known = self.known(b);
        let positive = known.is_some_and(|v| 0 < v && v < 0x8000);
        let ((alo, ahi), (blo, bhi)) = ((self[a].lo, self[a].hi), (self[b].lo, self[b].hi));
        match op {
            0x5c => {
                if let Some(v) = known {
                    let v = if v >= 0x8000 { v - 65536 } else { v };
                    b = self.constant(v);
                    if v < 0 {
                        let less = self.constant(-v);
                        return self.value(Kind::Bin("-"), vec![a, less], (alo + v, ahi + v));
                    }
                }
                self.fold("+", a, b, (alo + self[b].lo, ahi + self[b].hi))
            }
            0x5e => self.fold("-", a, b, (alo - bhi, ahi - blo)),
            0x60 | 0x62 => {
                // The high byte of the left factor is mishandled by the original.
                if !(self.inside(a, U8) || self.inside(a, (-255, 255)) && op == 0x62) {
                    let name = if op == 0x60 {
                        "multiply"
                    } else {
                        "multiply_signed"
                    };
                    return self.value(Kind::Call(Target::Lib(name)), vec![a, b], U16);
                }
                b = self.wrap(b, U16);
                let top = self[b].hi;
                self.fold("*", a, b, ((alo * top).min(0), (ahi * top).max(0)))
            }
            0x7a => {
                let n = known.filter(|n| *n < 16).expect("a constant shift");
                self.fold("<<", a, b, (alo << n, ahi << n))
            }
            0x7c => {
                let n = known.filter(|n| *n < 16).expect("a constant shift");
                a = self.wrap(a, U16);
                self.fold(">>", a, b, (self[a].lo >> n, self[a].hi >> n))
            }
            0x7e => {
                for (x, mut y) in [(a, b), (b, a)] {
                    let Some(v) = self.known(x) else { continue };
                    let v = v & 0xffff;
                    // Clearing bits reads better with a complement.
                    if v >= 0xff00 || v == 0x7fff {
                        y = self.wrap(y, U16);
                        let top = v.min(self[y].hi);
                        let bits = self.constant(!v & 0xffff);
                        let mask = self.value(Kind::Un("~"), vec![bits], (0, v));
                        return self.value(Kind::Bin("&"), vec![y, mask], (0, top));
                    }
                    let top = if self[y].lo < 0 { v } else { v.min(self[y].hi) };
                    let mask = self.constant(v);
                    return self.value(Kind::Bin("&"), vec![y, mask], (0, top));
                }
                if alo < 0 && blo < 0 {
                    a = self.wrap(a, U16)
                }
                let top = |t: &Self, e: Id| if t[e].lo >= 0 { t[e].hi } else { 0 };
                let top = top(self, a).max(top(self, b));
                self.value(Kind::Bin("&"), vec![a, b], (0, top))
            }
            0x80 | 0x82 => {
                a = self.wrap(a, U16);
                b = self.wrap(b, U16);
                let bits = 64 - self[a].hi.max(self[b].hi).leading_zeros();
                let name = if op == 0x80 { "|" } else { "~" };
                self.value(Kind::Bin(name), vec![a, b], (0, (1 << bits) - 1))
            }
            // Unsigned orders. Strict ones decrement first, so nothing is "not below 0".
            0x8a if known.is_some_and(|v| v != 0) => self.compare("<", a, b),
            0x8a => self.quirk("below", a, b),
            0x92 => self.compare("<=", a, b),
            0x9a => self.compare(">", a, b),
            // Mixed orders, only with a nonnegative constant on the right.
            0x8c if positive => self.signed("<", a, b),
            0x8c => self.quirk("below_signed", a, b),
            0x94 if positive => self.signed("<=", a, b),
            0x94 => self.quirk("at_most_signed", a, b),
            0x9c if positive || known == Some(0) => self.signed(">", a, b),
            0x9c => self.quirk("above_signed", a, b),
            0xb4 if known.is_some_and(|v| v < 0x8000) => self.compare("~=", a, b),
            0xb4 => self.quirk("negative_or_differs", a, b),
            0xac => self.quirk("positive_and_differs", a, b),
            _ => panic!("operator {op:02X}"),
        }
    }
    fn signed(&mut self, op: &'static str, a: Id, b: Id) -> Id {
        let a = self.wrap(a, S16);
        self.truth(Kind::Cmp(op), vec![a, b])
    }
    fn fold(&mut self, op: &'static str, a: Id, b: Id, range: Range) -> Id {
        if let (Some(a), Some(b)) = (self.known(a), self.known(b)) {
            let v = match op {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "<<" => a << b,
                _ => a >> b,
            };
            return self.constant(v & 0xffff);
        }
        let e = self.value(Kind::Bin(op), vec![a, b], range);
        if range.0 < -(1 << 31) || range.1 > 1 << 31 {
            self.wrap(e, U16)
        } else {
            e
        }
    }
    pub fn minus(&mut self, e: Id) -> Id {
        match self.known(e) {
            Some(v) => self.constant(-v & 0xffff),
            None => {
                let range = (-self[e].hi, -self[e].lo);
                self.value(Kind::Un("-"), vec![e], range)
            }
        }
    }
    pub fn complement(&mut self, e: Id) -> Id {
        if self[e].truth {
            return self.negate(e);
        }
        match self.known(e) {
            Some(v) => self.constant(!v & 0xffff),
            None => {
                let range = (!self[e].hi, !self[e].lo);
                self.value(Kind::Un("~"), vec![e], range)
            }
        }
    }

    // The evaluation order of one tree.
    pub fn effect(&self, e: Id) -> Option<Effect> {
        match self[e].kind {
            Kind::Call(Target::Service(i)) if API.services[&i].pure => Some(Effect::Read),
            Kind::Call(Target::Service(_) | Target::Script(_)) => Some(Effect::Write),
            Kind::Call(Target::Sub(_)) => Some(Effect::Sub),
            Kind::Mem(..) => Some(Effect::Read),
            Kind::Var(_) => Some(Effect::Var),
            _ => None,
        }
    }
    /// Whether evaluating it can change something.
    pub fn acts(&self, e: Id) -> bool {
        matches!(self.effect(e), Some(Effect::Write | Effect::Sub))
    }
    pub fn clash(&self, a: Id, b: Id) -> bool {
        use Effect::*;
        match (self.effect(a), self.effect(b)) {
            (None, _) | (_, None) => false,
            (Some(Sub), _) | (_, Some(Sub)) => true,
            (Some(Var), _) | (_, Some(Var)) => false,
            (Some(a), Some(b)) => a == Write || b == Write,
        }
    }
    /// Calls on the right of and/or, which the original always makes.
    pub fn skipped(&self, e: Id, inner: bool, out: &mut Vec<Id>) {
        if inner && self.acts(e) {
            out.push(e)
        }
        let lazy = matches!(self[e].kind, Kind::And | Kind::Or);
        for (n, &x) in self[e].a.iter().enumerate() {
            self.skipped(x, inner || lazy && n > 0, out)
        }
    }
    pub fn replace(&mut self, e: Id, old: Id, new: Id) -> Id {
        if e == old {
            return new;
        }
        for n in 0..self[e].a.len() {
            let x = self.replace(self[e].a[n], old, new);
            self[e].a[n] = x
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_only_where_it_shows() {
        let mut t = Trees::default();
        let small = t.value(Kind::Var(0), vec![], U8);
        assert_eq!(t.wrap(small, U16), small);
        let one = t.constant(1);
        let sum = t.binary(0x5c, small, one);
        assert_eq!((t[sum].lo, t[sum].hi), (1, 256));
        let byte = t.wrap(sum, U8);
        assert_eq!(t[byte].kind, Kind::Wrap("u8"));
        // The inner wrap makes no difference to the outer one.
        let word = t.value(Kind::Wrap("u16"), vec![sum], U16);
        let byte = t.wrap(word, U8);
        assert_eq!(t[byte].a, [sum]);
        let minus = t.constant(-1);
        let word = t.wrap(minus, U16);
        assert_eq!(t.known(word), Some(0xffff));
    }

    #[test]
    fn conditions_read_naturally() {
        let mut t = Trees::default();
        let x = t.value(Kind::Var(0), vec![], S16);
        let none = t.constant(0xffff);
        let same = t.binary(0xaa, none, x);
        assert_eq!(t[same].kind, Kind::Cmp("=="));
        assert_eq!(t.known(t[same].a[1]), Some(-1));
        let not = t.negate(same);
        assert_eq!(t[not].kind, Kind::Cmp("~="));
        let flag = t.number(same);
        assert_eq!(t.condition(flag), same);
    }
}
