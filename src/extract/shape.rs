//! Control flow: nested statements from the graph of blocks, then tidier loops,
//! and the places where variables are declared.
use super::{expr::*, script::*};
use std::collections::{HashMap, HashSet};

/// Rebuild the bodies of all functions.
pub(super) fn structure(s: &mut Script) {
    for f in s.order.clone() {
        if s.funcs[f].truth {
            let mut blocks = std::mem::take(&mut s.funcs[f].blocks);
            for b in blocks.values_mut() {
                if let Term::Return(Some(e)) = b.term {
                    b.term = Term::Return(Some(s.t.condition(e)))
                }
            }
            s.funcs[f].blocks = blocks
        }
        let body = Shape::new(s, f).region(s, s.funcs[f].entry, None, &[]);
        s.funcs[f].body = body
    }
}

/// Loops around a place: where each starts and what follows it.
type Loops = [(u32, Option<u32>)];

/// The order of a reducible flow graph.
struct Shape {
    f: usize,
    dominator: HashMap<u32, u32>,
    loops: HashMap<u32, HashSet<u32>>,
    /// A node with several forward entries, or placed after a loop, is emitted
    /// once behind the statement that dominates it. Others go inline.
    after_loop: HashMap<u32, Vec<u32>>,
    after_node: HashMap<u32, Vec<u32>>,
    placed: HashSet<u32>,
}

impl Shape {
    fn new(s: &Script, f: usize) -> Self {
        let blocks = &s.funcs[f].blocks;
        let entry = s.funcs[f].entry;
        fn visit(s: &Script, f: usize, n: u32, seen: &mut HashSet<u32>, order: &mut Vec<u32>) {
            seen.insert(n);
            let mut next = s.funcs[f].blocks[&n].succ.clone();
            next.sort_by(|a, b| b.cmp(a));
            for m in next {
                if !seen.contains(&m) {
                    visit(s, f, m, seen, order)
                }
            }
            order.push(n)
        }
        let mut order = vec![];
        visit(s, f, entry, &mut HashSet::new(), &mut order);
        order.reverse();
        let rank: HashMap<_, _> = order.iter().enumerate().map(|(i, n)| (*n, i)).collect();
        let mut dominator = HashMap::from([(entry, entry)]);
        let mut changed = true;
        while changed {
            changed = false;
            for n in &order[1..] {
                let mut new = None;
                for &q in &blocks[n].pred {
                    if !dominator.contains_key(&q) {
                        continue;
                    }
                    let mut a = q;
                    let mut b = new.unwrap_or(q);
                    while a != b {
                        while rank[&a] > rank[&b] {
                            a = dominator[&a]
                        }
                        while rank[&b] > rank[&a] {
                            b = dominator[&b]
                        }
                    }
                    new = Some(a)
                }
                let new = new.unwrap();
                changed |= dominator.insert(*n, new) != Some(new)
            }
        }
        let mut shape = Self {
            f,
            dominator,
            loops: HashMap::new(),
            after_loop: HashMap::new(),
            after_node: HashMap::new(),
            placed: HashSet::new(),
        };
        for (&n, b) in blocks {
            for &h in &b.succ {
                if !shape.dominates(h, n) {
                    assert!(rank[&h] > rank[&n], "irreducible loop");
                    continue;
                }
                let nodes = shape.loops.entry(h).or_insert_with(|| HashSet::from([h]));
                let mut work = vec![n];
                while let Some(q) = work.pop() {
                    if nodes.insert(q) {
                        work.extend(&blocks[&q].pred)
                    }
                }
            }
        }
        for &n in &order[1..] {
            let forward = blocks[&n].pred.iter();
            let merge = forward.filter(|&&q| !shape.dominates(n, q)).count() > 1;
            let d = shape.dominator[&n];
            let left = shape
                .loops
                .iter()
                .filter(|(_, nodes)| nodes.contains(&d) && !nodes.contains(&n))
                .min_by_key(|(h, _)| rank[h]);
            if let Some((&h, nodes)) = left {
                let last = nodes.iter().map(|q| blocks[q].end).max();
                // Compilers put the code after a loop right behind its last jump.
                if merge || Some(n) == last || nodes.len() == 1 {
                    shape.after_loop.entry(h).or_default().push(n);
                    shape.placed.insert(n);
                }
            } else if merge {
                shape.after_node.entry(d).or_default().push(n);
                shape.placed.insert(n);
            }
        }
        shape
    }
    fn dominates(&self, a: u32, mut b: u32) -> bool {
        while b != a {
            let up = self.dominator[&b];
            if up == b {
                return false;
            }
            b = up
        }
        true
    }
    fn jump(&self, s: &mut Script, n: u32, next: Option<u32>, loops: &Loops) -> Vec<Sid> {
        if Some(n) == next {
            return vec![];
        }
        let around = loops.iter().any(|(h, _)| *h == n);
        let kind = match loops.last() {
            Some((_, Some(follow))) if *follow == n => Do::Break,
            _ if around => Do::Goto(format!("continue_{n:03x}")),
            _ if !self.placed.contains(&n) => return self.region(s, n, next, loops),
            _ => Do::Goto(format!("at_{n:03x}")),
        };
        vec![s.stmt(kind, None)]
    }
    /// Each placed node in turn.
    fn chain(
        &self,
        s: &mut Script,
        out: &mut Vec<Sid>,
        nodes: &[u32],
        next: Option<u32>,
        loops: &Loops,
    ) {
        for (i, &n) in nodes.iter().enumerate() {
            let follow = nodes.get(i + 1).copied().or(next);
            out.push(s.stmt(Do::Label(format!("at_{n:03x}")), None));
            out.extend(self.region(s, n, follow, loops))
        }
    }
    fn region(&self, s: &mut Script, n: u32, next: Option<u32>, loops: &Loops) -> Vec<Sid> {
        if !self.loops.contains_key(&n) || loops.iter().any(|(h, _)| *h == n) {
            return self.inner(s, n, next, loops);
        }
        let rest = self.after_loop.get(&n).map_or(&[][..], |v| v);
        let mut inside = loops.to_vec();
        inside.push((n, rest.first().copied().or(next)));
        let mut body = self.inner(s, n, Some(n), &inside);
        body.push(s.stmt(Do::Label(format!("continue_{n:03x}")), None));
        let whole = s.stmt(Do::Loop, None);
        s.stmts[whole].body = body;
        let mut out = vec![whole];
        self.chain(s, &mut out, rest, next, loops);
        out
    }
    fn inner(&self, s: &mut Script, n: u32, next: Option<u32>, loops: &Loops) -> Vec<Sid> {
        let nodes = self.after_node.get(&n).map_or(&[][..], |v| v);
        let follow = nodes.first().copied().or(next);
        let block = &s.funcs[self.f].blocks[&n];
        let (term, succ) = (block.term, block.succ.clone());
        let mut out = block.stmts.clone();
        match term {
            Term::None => out.extend(self.jump(s, succ[0], follow, loops)),
            Term::If(e) => {
                let body = self.jump(s, succ[0], follow, loops);
                let other = self.jump(s, succ[1], follow, loops);
                let whole = s.stmt(Do::If, Some(e));
                s.stmts[whole].body = body;
                s.stmts[whole].other = other;
                out.push(whole)
            }
            Term::Return(e) => out.push(s.stmt(Do::Return, e)),
            Term::End(e) if self.f == 0 => out.push(s.stmt(Do::Return, e)),
            Term::End(e) => out.push(s.stmt(Do::Finish, e)),
        }
        self.chain(s, &mut out, nodes, next, loops);
        out
    }
}

/// The names that are jumped to.
pub(super) fn jumps(s: &Script) -> HashSet<String> {
    let all = s.order.iter().flat_map(|&f| s.body(f));
    all.filter_map(|i| match &s.stmts[i].kind {
        Do::Goto(name) => Some(name.clone()),
        _ => None,
    })
    .collect()
}

/// Whether nothing after these statements is reached from them.
fn stops(s: &Script, body: &[Sid]) -> bool {
    let Some(&last) = body.last() else {
        return false;
    };
    let last = &s.stmts[last];
    match last.kind {
        Do::Break | Do::Goto(_) | Do::Return | Do::Finish => true,
        Do::Loop => !leaves(s, &last.body),
        Do::If => stops(s, &last.body) && stops(s, &last.other),
        _ => false,
    }
}
/// Whether a break in this loop body ends the loop itself.
fn leaves(s: &Script, body: &[Sid]) -> bool {
    body.iter().any(|&i| {
        let x = &s.stmts[i];
        x.kind == Do::Break || x.kind == Do::If && (leaves(s, &x.body) || leaves(s, &x.other))
    })
}

pub(super) fn tidy(s: &mut Script, body: &[Sid], used: &HashSet<String>) -> Vec<Sid> {
    let mut out = vec![];
    let is_label = |s: &Script, i: Sid| matches!(s.stmts[i].kind, Do::Label(_));
    let mut todo = body.iter().copied().peekable();
    while let Some(i) = todo.next() {
        if matches!(&s.stmts[i].kind, Do::Label(name) if !used.contains(name)) {
            continue;
        }
        let mut body = tidy(s, &s.stmts[i].body.clone(), used);
        let mut other = tidy(s, &s.stmts[i].other.clone(), used);
        if s.stmts[i].kind == Do::If {
            let mut e = s.stmts[i].e.unwrap();
            if body.is_empty() && other.is_empty() {
                if s.t.walk(e).into_iter().any(|x| s.t.acts(x)) {
                    out.push(s.stmt(Do::Temp(None), Some(e)))
                }
                continue;
            }
            if body.is_empty() {
                e = s.t.negate(e);
                body = std::mem::take(&mut other)
            }
            let mut rest = vec![];
            if !other.is_empty() && (stops(s, &body) || stops(s, &other)) {
                if !stops(s, &body)
                    || stops(s, &other) && s.every(&other).len() < s.every(&body).len()
                {
                    e = s.t.negate(e);
                    std::mem::swap(&mut body, &mut other)
                }
                rest = std::mem::take(&mut other)
            }
            s.stmts[i].e = Some(e);
            if !rest.is_empty() {
                s.stmts[i].body = body;
                s.stmts[i].other = vec![];
                out.push(i);
                // Whatever follows cannot be reached if both arms stopped.
                if stops(s, &rest) {
                    while todo.next_if(|&n| !is_label(s, n)).is_some() {}
                }
                out.extend(rest);
                continue;
            }
        }
        s.stmts[i].body = body;
        s.stmts[i].other = other;
        out.push(i);
        if stops(s, &[i]) {
            while todo.next_if(|&n| !is_label(s, n)).is_some() {}
        }
    }
    out
}

/// Turn endless loops with a break at an end into while, repeat and for.
pub(super) fn loops(s: &mut Script, body: &[Sid]) -> Vec<Sid> {
    let mut out = vec![];
    for &i in body {
        let mut body = loops(s, &s.stmts[i].body.clone());
        s.stmts[i].other = loops(s, &s.stmts[i].other.clone());
        let only_break = |s: &Script, x: Sid| {
            let x = &s.stmts[x];
            x.kind == Do::If
                && matches!(x.body[..], [y] if s.stmts[y].kind == Do::Break)
                && x.other.is_empty()
        };
        if s.stmts[i].kind == Do::Loop && !body.is_empty() {
            let (head, tail) = (body[0], body[body.len() - 1]);
            if only_break(s, head) {
                let e = s.t.negate(s.stmts[head].e.unwrap());
                s.stmts[i].kind = Do::While;
                s.stmts[i].e = Some(e);
                body.remove(0);
            } else if only_break(s, tail) {
                s.stmts[i].kind = Do::Repeat;
                s.stmts[i].e = s.stmts[tail].e;
                body.pop();
            }
        }
        s.stmts[i].body = body;
        if s.stmts[i].kind == Do::Repeat {
            count(s, i, &mut out);
        }
        out.push(i)
    }
    out
}

/// x = N repeat ... x = x - 1 until x == 0   becomes   for x = N, 1, -1
fn count(s: &mut Script, whole: Sid, out: &mut Vec<Sid>) -> Option<()> {
    let until = &s.t[s.stmts[whole].e?];
    if until.kind != Kind::Cmp("==") || s.t.known(until.a[1]) != Some(0) {
        return None;
    }
    let Kind::Var(v) = s.t[until.a[0]].kind else {
        return None;
    };
    let (&step, inner) = s.stmts[whole].body.split_last()?;
    let inner = inner.to_vec();
    let mut at = out.len().checked_sub(1)?;
    // Other constants may be set between the start value and the loop.
    while at > 0
        && matches!(s.stmts[out[at]].kind, Do::Assign(x) if x != v)
        && s.t.known(s.stmts[out[at]].e?).is_some()
    {
        at -= 1
    }
    let first = &s.stmts[out[at]];
    if s.stmts[step].kind != Do::Assign(v) || first.kind != Do::Assign(v) {
        return None;
    }
    let mut e = s.stmts[step].e?;
    if let Kind::Wrap(_) = s.t[e].kind {
        e = s.t[e].a[0]
    }
    if s.t[e].kind != Kind::Bin("-")
        || s.t[s.t[e].a[0]].kind != Kind::Var(v)
        || s.t.known(s.t[e].a[1]) != Some(1)
    {
        return None;
    }
    let start = s.t.known(first.e?).filter(|n| *n > 0)?;
    let all = s.every(&inner);
    if s.vars[v].shared
        || all.iter().any(|&x| {
            let kind = &s.stmts[x].kind;
            *kind == Do::Assign(v) || matches!(kind, Do::Label(_)) && inner.last() == Some(&x)
        })
    {
        return None;
    }
    // The variable must not be read again before it is written.
    let mut uses = 0;
    for b in s.order.iter().flat_map(|&f| s.funcs[f].blocks.values()) {
        uses += b
            .stmts
            .iter()
            .map(|&x| s.reads(s.stmts[x].e, v))
            .sum::<usize>();
        uses += match b.term {
            Term::None => 0,
            Term::If(e) => s.reads(Some(e), v),
            Term::Return(e) | Term::End(e) => s.reads(e, v),
        }
    }
    let own = s.every(&[whole]);
    if uses != own.iter().map(|&x| s.reads(s.stmts[x].e, v)).sum::<usize>() {
        return None;
    }
    let used = all.iter().any(|&x| s.reads(s.stmts[x].e, v) > 0);
    out.remove(at);
    let whole = &mut s.stmts[whole];
    whole.kind = Do::For(v);
    whole.e = None;
    whole.body = inner;
    whole.start = start;
    whole.used = used;
    Some(())
}

// Declarations.
pub(super) fn mentions(s: &Script, i: Sid, v: usize) -> bool {
    let x = &s.stmts[i];
    x.kind == Do::Assign(v)
        || x.kind == Do::For(v)
        || s.reads(x.e, v) > 0
        || x.body.iter().chain(&x.other).any(|&t| mentions(s, t, v))
}
/// Give v the smallest block holding all of its uses.
pub(super) fn declare(s: &mut Script, body: &mut Vec<Sid>, v: usize, jumps: &HashSet<String>) {
    let hits: Vec<_> = (0..body.len())
        .filter(|&i| mentions(s, body[i], v))
        .collect();
    let (Some(&at), Some(&last)) = (hits.first(), hits.last()) else {
        return;
    };
    let i = body[at];
    let x = &s.stmts[i];
    let direct = s.reads(x.e, v) > 0;
    if hits.len() == 1 {
        if x.kind == Do::For(v) {
            return;
        }
        if matches!(
            x.kind,
            Do::If | Do::Loop | Do::While | Do::Repeat | Do::For(_)
        ) {
            let inside = |side: &[Sid]| side.iter().any(|&t| mentions(s, t, v));
            let (body, other) = (inside(&x.body), inside(&x.other));
            // Inside a loop the value may survive from one turn to the next.
            if !direct && body != other {
                let mut side = if body {
                    x.body.clone()
                } else {
                    x.other.clone()
                };
                if x.kind == Do::If || first_sets(s, &side, v) {
                    declare(s, &mut side, v, jumps);
                    if body {
                        s.stmts[i].body = side
                    } else {
                        s.stmts[i].other = side
                    }
                    return;
                }
            }
        }
    }
    let crossed = body[at..=last]
        .iter()
        .any(|&t| matches!(&s.stmts[t].kind, Do::Label(name) if jumps.contains(name)));
    if x.kind == Do::Assign(v) && !direct && !crossed {
        s.stmts[i].local = true
    } else {
        let local = s.stmt(Do::Local(v), None);
        s.stmts[local].zero = s.vars[v].unset;
        body.insert(at, local)
    }
}
pub(super) fn first_sets(s: &Script, body: &[Sid], v: usize) -> bool {
    for &i in body {
        let x = &s.stmts[i];
        if x.kind == Do::Assign(v) {
            return s.reads(x.e, v) == 0;
        }
        if x.kind == Do::For(v) {
            return true;
        }
        if mentions(s, i, v) {
            return false;
        }
    }
    false
}
