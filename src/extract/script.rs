//! One behavior script: its bytecode, split into the main body and its local
//! subroutines, and what each basic block does. `shape` makes nested statements
//! of the blocks.
use super::{
    expr::*,
    rom::{API, COUNT, Counter, Rom, Width},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy)]
pub(super) struct Ins {
    op: u32,
    arg: u32,
    size: u32,
}

/// Instructions in the order they were found, which decides about names.
#[derive(Default)]
struct Code {
    order: Vec<u32>,
    at: HashMap<u32, Ins>,
}
impl Code {
    fn insert(&mut self, p: u32, ins: Ins) {
        self.at.insert(p, ins);
        self.order.push(p)
    }
}
impl std::ops::Index<u32> for Code {
    type Output = Ins;
    fn index(&self, p: u32) -> &Ins {
        &self.at[&p]
    }
}

fn decode(rom: Rom, i: usize) -> Code {
    let start = rom.script(i) + 2;
    let mut code = Code::default();
    let mut work = vec![0];
    while let Some(mut p) = work.pop() {
        while !code.at.contains_key(&p) {
            let op = rom.byte(start + p);
            let (arg, size) = match op {
                0x14 | 4 | 0xe | 0x18 | 0x2e | 0x36 | 0x44 | 0x46 | 0x48 | 0x4c | 0x52 => {
                    (rom.word(start + p + 1), 3)
                }
                0 | 0xa | 2 | 0xc | 0x16 | 0x2c | 0x34 | 0x58 => (rom.byte(start + p + 1), 2),
                _ => (0, 1),
            };
            code.insert(p, Ins { op, arg, size });
            match op {
                0x44 | 0x46 | 0x4c => work.push(arg),
                0x48 => {
                    p = arg;
                    continue;
                }
                0x50 | 0x56 => break,
                _ => {}
            }
            p += size
        }
    }
    code
}

pub(super) struct Var {
    pub slot: u32,
    pub width: u32,
    pub range: Range,
    pub truth: bool,
    /// It can be read before it is written.
    pub unset: bool,
    /// More than one function uses it.
    pub shared: bool,
    pub assigned: Vec<Id>,
    pub name: Option<String>,
    pub kind: Option<&'static str>,
    pub hints: Counter<&'static str>,
    pub labels: Counter<&'static str>,
}

pub(super) type Sid = usize;
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Do {
    Assign(usize),
    /// A numbered temporary, or `_`.
    Temp(Option<usize>),
    Call,
    Poke(u32, Width),
    If,
    Loop,
    While,
    Repeat,
    For(usize),
    Break,
    Goto(String),
    Label(String),
    Return,
    Finish,
    Local(usize),
}
#[derive(Clone, Debug)]
pub(super) struct Stmt {
    pub kind: Do,
    pub e: Option<Id>,
    pub body: Vec<Sid>,
    pub other: Vec<Sid>,
    /// An assignment that also declares its variable.
    pub local: bool,
    /// A declaration that has to set the variable.
    pub zero: bool,
    /// Where a `for` starts, and whether its body reads the variable.
    pub start: i64,
    pub used: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Term {
    None,
    If(Id),
    Return(Option<Id>),
    End(Option<Id>),
}
pub(super) struct Block {
    start: u32,
    pub end: u32,
    pub stmts: Vec<Sid>,
    pub term: Term,
    pub succ: Vec<u32>,
    pub pred: Vec<u32>,
}

pub(super) struct Func {
    pub entry: u32,
    pub blocks: BTreeMap<u32, Block>,
    addresses: Vec<u32>,
    calls: Vec<u32>,
    takes: usize,
    gives: bool,
    pub truth: bool,
    range: Range,
    results: Vec<Id>,
    pub body: Vec<Sid>,
    pub name: String,
    pub params: Vec<String>,
    pub param_vars: Vec<Option<usize>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Passed {
    Truth,
    Number(Range),
}
/// Whole-program facts: ranges of arguments passed between scripts.
pub(super) struct Facts {
    params: Vec<Vec<Range>>,
    /// The same for local functions, by script, function and position.
    locals: HashMap<(usize, usize, usize), Passed>,
}

type Slot = (u32, u32);

pub(super) struct Script<'a> {
    rom: Rom<'a>,
    pub id: usize,
    code: Code,
    pub t: Trees,
    pub stmts: Vec<Stmt>,
    temps: usize,
    pub funcs: Vec<Func>,
    /// Functions, callees first. The main body is the last.
    pub order: Vec<usize>,
    pub vars: Vec<Var>,
    var_at: HashMap<u32, usize>,
    returns_to: HashMap<u32, Vec<u32>>,
}

impl<'a> Script<'a> {
    pub fn new(rom: Rom<'a>, id: usize) -> Self {
        let mut s = Self {
            rom,
            id,
            code: decode(rom, id),
            t: Trees::default(),
            stmts: vec![],
            temps: 0,
            funcs: vec![],
            order: vec![],
            vars: vec![],
            var_at: HashMap::new(),
            returns_to: HashMap::new(),
        };
        s.split(0);
        s.find_vars();
        s
    }

    // Functions and blocks.
    fn split(&mut self, entry: u32) -> usize {
        if let Some(i) = self.funcs.iter().position(|f| f.entry == entry) {
            return i;
        }
        let me = self.funcs.len();
        self.funcs.push(Func {
            entry,
            blocks: BTreeMap::new(),
            addresses: vec![],
            calls: vec![],
            takes: 0,
            gives: false,
            truth: false,
            range: U16,
            results: vec![],
            body: vec![],
            name: String::new(),
            params: vec![],
            param_vars: vec![],
        });
        let (mut order, mut seen) = (vec![], HashSet::new());
        let mut calls: Vec<u32> = vec![];
        let mut leaders = BTreeSet::from([entry]);
        let mut work = vec![entry];
        while let Some(mut p) = work.pop() {
            while seen.insert(p) {
                order.push(p);
                let Ins { op, arg, size } = self.code[p];
                match op {
                    0x44 | 0x46 => {
                        leaders.extend([arg, p + size]);
                        work.push(arg)
                    }
                    0x48 => {
                        leaders.insert(arg);
                        p = arg;
                        continue;
                    }
                    0x4c if !calls.contains(&arg) => {
                        calls.push(arg);
                        self.split(arg);
                    }
                    0x50 | 0x56 => break,
                    _ => {}
                }
                p += size
            }
        }
        let mut blocks = BTreeMap::new();
        for &start in &leaders {
            let mut p = start;
            let (end, succ) = loop {
                let Ins { op, arg, size } = self.code[p];
                p += size;
                match op {
                    0x44 | 0x46 => break (p, vec![p, arg]),
                    0x48 => break (p, vec![arg]),
                    0x50 | 0x56 => break (p, vec![]),
                    _ if leaders.contains(&p) => break (p, vec![p]),
                    _ => {}
                }
            };
            let block = Block {
                start,
                end,
                stmts: vec![],
                term: Term::None,
                succ,
                pred: vec![],
            };
            blocks.insert(start, block);
        }
        for start in leaders {
            for next in blocks[&start].succ.clone() {
                blocks.get_mut(&next).unwrap().pred.push(start)
            }
        }
        // Operand stack effect decides how many values it takes and leaves.
        let (mut depth, mut low, mut exit) = (HashSet::new(), 0, None);
        let given = if entry == 0 {
            self.rom.arguments(self.id)
        } else {
            0
        };
        let mut work = vec![(entry, given as i64)];
        while let Some((p, mut d)) = work.pop() {
            if !depth.insert(p) {
                continue;
            }
            let Ins { op, arg, size } = self.code[p];
            if matches!(op, 0x50 | 0x56) {
                if op == 0x50 {
                    exit = Some(d)
                }
                continue;
            }
            let (take, give) = self.arity(op, arg);
            low = low.min(d - take);
            d += give - take;
            if op != 0x48 {
                work.push((p + size, d))
            }
            if matches!(op, 0x44 | 0x46 | 0x48) {
                work.push((arg, d))
            }
        }
        let f = &mut self.funcs[me];
        f.blocks = blocks;
        f.addresses = order;
        f.calls = calls;
        if entry == 0 {
            f.takes = given
        } else {
            f.takes = -low as usize;
            f.gives = exit.is_some_and(|d| d != low)
        }
        me
    }
    fn arity(&mut self, op: u32, arg: u32) -> (i64, i64) {
        match op {
            0 | 0xa | 0x14 | 2 | 4 | 0xc | 0xe | 0x16 | 0x18 | 0xc2 | 0xc0 => (0, 1),
            0x2c | 0x2e | 0x34 | 0x36 | 0x44 | 0x46 | 0xbc => (1, 0),
            0x48 => (0, 0),
            0x78 | 0x84 | 0x86 | 0x88 | 0xbe => (1, 1),
            0xba => (1, 2),
            0x52 => {
                let script = arg as usize;
                let gives = self.rom.returns(script);
                (self.rom.arguments(script) as i64, gives.into())
            }
            0x58 => {
                let s = &API.services[&arg];
                (s.params.len() as i64, s.ret.is_some().into())
            }
            0x4c => {
                let f = self.split(arg);
                (self.funcs[f].takes as i64, self.funcs[f].gives.into())
            }
            _ => (2, 1),
        }
    }

    // Variables: the connected writes and reads of a frame slot.
    /// Slot and width, and whether the instruction writes it.
    fn access(&self, p: u32) -> Option<(Slot, bool)> {
        let Ins { op, arg, .. } = self.code[p];
        match op {
            2 | 0xc | 0xc2 => Some(((arg, 1), false)),
            0x16 => Some(((arg, 2), false)),
            0x2c => Some(((arg, 1), true)),
            0x34 => Some(((arg, 2), true)),
            _ => None,
        }
    }
    fn after(&self, p: u32) -> Vec<u32> {
        let Ins { op, arg, size } = self.code[p];
        match op {
            0x56 => vec![],
            0x50 => self.returns_to.get(&p).cloned().unwrap_or_default(),
            0x48 | 0x4c => vec![arg],
            0x44 | 0x46 => vec![p + size, arg],
            _ => vec![p + size],
        }
    }
    /// Reads of a slot that can see the value it has at these addresses.
    fn reached(&self, mut work: Vec<u32>, key: Slot) -> Vec<u32> {
        let (mut seen, mut hits) = (HashSet::new(), vec![]);
        while let Some(p) = work.pop() {
            if !seen.insert(p) {
                continue;
            }
            match self.access(p) {
                Some((k, true)) if k == key => continue,
                Some((k, false)) if k == key => hits.push(p),
                _ => {}
            }
            work.extend(self.after(p))
        }
        hits
    }
    fn find_vars(&mut self) {
        for f in &self.funcs {
            for &p in &self.code.order {
                let ins = self.code[p];
                if ins.op != 0x4c || ins.arg != f.entry {
                    continue;
                }
                for r in &f.addresses {
                    if self.code[*r].op == 0x50 {
                        self.returns_to.entry(*r).or_default().push(p + 3)
                    }
                }
            }
        }
        fn root(group: &HashMap<u32, u32>, mut p: u32) -> u32 {
            while group[&p] != p {
                p = group[&p]
            }
            p
        }
        let uses: Vec<_> = self
            .code
            .order
            .iter()
            .filter_map(|&p| self.access(p).map(|(key, writes)| (p, key, writes)))
            .collect();
        let mut group: HashMap<_, _> = uses.iter().map(|u| (u.0, u.0)).collect();
        for &(p, key, writes) in &uses {
            if writes {
                for q in self.reached(self.after(p), key) {
                    let (from, to) = (root(&group, q), root(&group, p));
                    group.insert(from, to);
                }
            }
        }
        let mut keys: Vec<Slot> = vec![];
        for (_, key, _) in &uses {
            if !keys.contains(key) {
                keys.push(*key)
            }
        }
        let mut unset = HashSet::new();
        for key in keys {
            let hits = self.reached(vec![0], key);
            for &q in hits.iter().skip(1) {
                let (from, to) = (root(&group, q), root(&group, hits[0]));
                group.insert(from, to);
            }
            unset.extend(hits)
        }
        let mut webs: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (p, ..) in &uses {
            webs.entry(root(&group, *p)).or_default().push(*p)
        }
        for (first, web) in webs {
            let (slot, width) = self.access(first).unwrap().0;
            let has = |op| web.iter().any(|p| self.code[*p].op == op);
            let signed = has(0xc) && !has(2) && !has(0xc2);
            let users = self
                .funcs
                .iter()
                .filter(|f| web.iter().any(|p| f.addresses.contains(p)));
            let var = Var {
                slot,
                width,
                range: match width {
                    1 if signed => S8,
                    1 => U8,
                    _ => U16,
                },
                truth: false,
                unset: web.iter().any(|p| unset.contains(p)),
                shared: users.count() > 1,
                assigned: vec![],
                name: None,
                kind: None,
                hints: Counter::default(),
                labels: Counter::default(),
            };
            for p in web {
                self.var_at.insert(p, self.vars.len());
            }
            self.vars.push(var)
        }
    }

    // Symbolic evaluation.
    pub fn evaluate(&mut self, facts: &Facts) {
        fn visit(s: &Script, f: usize, order: &mut Vec<usize>) {
            if order.contains(&f) {
                return;
            }
            for a in &s.funcs[f].calls {
                visit(
                    s,
                    s.funcs.iter().position(|g| g.entry == *a).unwrap(),
                    order,
                )
            }
            order.push(f)
        }
        let mut order = vec![];
        visit(self, 0, &mut order);
        self.t.0.clear();
        self.stmts.clear();
        self.temps = 0;
        for v in &mut self.vars {
            v.assigned.clear()
        }
        for &f in &order {
            self.function(f, facts)
        }
        self.order = order
    }
    pub fn stmt(&mut self, kind: Do, e: Option<Id>) -> Sid {
        self.stmts.push(Stmt {
            kind,
            e,
            body: vec![],
            other: vec![],
            local: false,
            zero: false,
            start: 0,
            used: false,
        });
        self.stmts.len() - 1
    }
    fn temp(&mut self, e: Id, out: &mut Vec<Sid>) -> Id {
        let n = self.temps;
        self.temps += 1;
        out.push(self.stmt(Do::Temp(Some(n)), Some(e)));
        let Node { lo, hi, truth, .. } = self.t[e];
        self.t.add(Kind::Temp(n, e), vec![], (lo, hi), truth)
    }
    /// Hoist calls into temporaries until Lua's order equals the original's.
    fn ordered(&mut self, mut e: Id, out: &mut Vec<Sid>) -> Id {
        loop {
            let atoms = self.t.walk(e);
            let atoms: Vec<_> = atoms
                .into_iter()
                .filter(|&x| self.t.effect(x).is_some())
                .collect();
            let mut wrong = vec![];
            for (i, &x) in atoms.iter().enumerate() {
                for &y in &atoms[i + 1..] {
                    if self.t[x].seq > self.t[y].seq && self.t.clash(x, y) {
                        wrong.extend([x, y])
                    }
                }
            }
            self.t.skipped(e, false, &mut wrong);
            let Some(mut first) = wrong.into_iter().min_by_key(|&x| self.t[x].seq) else {
                return e;
            };
            loop {
                let within = self.t.walk(first);
                let earlier = atoms.iter().copied().filter(|&x| {
                    self.t[x].seq < self.t[first].seq
                        && self.t.clash(x, first)
                        && !within.contains(&x)
                });
                match earlier.min_by_key(|&x| self.t[x].seq) {
                    Some(x) => first = x,
                    None => break,
                }
            }
            let copy = self.t[first].clone();
            self.t.0.push(copy);
            let inner = self.t.0.len() - 1;
            let inner = self.ordered(inner, out);
            let temp = self.temp(inner, out);
            e = self.t.replace(e, first, temp)
        }
    }
    fn function(&mut self, f: usize, facts: &Facts) {
        let mut stack = vec![];
        for i in (0..self.funcs[f].takes).rev() {
            let passed = if f == 0 {
                Passed::Number(facts.params[self.id][i])
            } else {
                let key = (self.id, f, i);
                *facts.locals.get(&key).unwrap_or(&Passed::Number(U16))
            };
            let (range, truth) = match passed {
                Passed::Truth => ((0, 1), true),
                Passed::Number(r) => (r, false),
            };
            stack.push(self.t.add(Kind::Param(f, i), vec![], range, truth))
        }
        self.funcs[f].results.clear();
        let entry = self.funcs[f].entry;
        let mut pending = HashMap::from([(entry, stack)]);
        let (mut done, mut work) = (HashSet::new(), vec![entry]);
        while let Some(p) = work.pop() {
            if !done.insert(p) {
                continue;
            }
            let stack = self.block(f, p, pending[&p].clone());
            for &q in &self.funcs[f].blocks[&p].succ {
                pending.insert(q, stack.clone());
                work.push(q)
            }
        }
        let results = &self.funcs[f].results;
        let truth = !results.is_empty()
            && results
                .iter()
                .all(|&r| self.t[r].truth || matches!(self.t.known(r), Some(0 | 0xffff)));
        let lo = results.iter().map(|&r| self.t[r].lo).min().unwrap_or(0);
        let hi = results.iter().map(|&r| self.t[r].hi).max().unwrap_or(65535);
        self.funcs[f].truth = truth;
        self.funcs[f].range = if hi - lo > 65535 { U16 } else { (lo, hi) }
    }
    /// Evaluate pending operands that the next statement could change.
    fn settle(
        &mut self,
        stack: &mut [Id],
        out: &mut Vec<Sid>,
        changes: impl Fn(&Trees, Id) -> bool,
    ) {
        for x in stack {
            if self.t.walk(*x).into_iter().any(|y| changes(&self.t, y)) {
                let e = self.ordered(*x, out);
                *x = self.temp(e, out)
            }
        }
    }
    fn acts(&mut self, e: Id, stack: &mut [Id], out: &mut Vec<Sid>) {
        let mut atoms = self.t.walk(e);
        atoms.retain(|&x| self.t.acts(x));
        if !atoms.is_empty() {
            self.settle(stack, out, |t, y| atoms.iter().any(|&x| t.clash(y, x)))
        }
    }
    fn store(&mut self, v: usize, e: Id, stack: &mut [Id], out: &mut Vec<Sid>) {
        self.settle(stack, out, |t, y| t[y].kind == Kind::Var(v));
        self.acts(e, stack, out);
        let e = self.ordered(e, out);
        self.vars[v].assigned.push(e);
        let e = if self.vars[v].truth {
            self.t.condition(e)
        } else {
            self.t.wrap(e, self.vars[v].range)
        };
        out.push(self.stmt(Do::Assign(v), Some(e)))
    }
    fn block(&mut self, f: usize, start: u32, mut stack: Vec<Id>) -> Vec<Id> {
        let mut out = vec![];
        let end = self.funcs[f].blocks[&start].end;
        let mut term = Term::None;
        let mut p = start;
        while p < end {
            let here = p;
            let Ins { op, arg, size } = self.code[here];
            p += size;
            let small = i64::from(arg);
            match op {
                0 | 0x14 => stack.push(self.t.constant(small)),
                0xa => {
                    let v = if small < 128 { small } else { small + 0xff00 };
                    stack.push(self.t.constant(v))
                }
                0xc0 => stack.push(self.t.constant(0)),
                2 | 0xc | 0xc2 | 0x16 => {
                    let v = self.var_at[&here];
                    let Var { range, truth, .. } = self.vars[v];
                    let mut e = self.t.add(Kind::Var(v), vec![], range, truth);
                    if !truth {
                        e = match op {
                            2 | 0xc2 => self.t.wrap(e, U8),
                            0xc => self.t.wrap(e, S8),
                            _ => e,
                        }
                    }
                    stack.push(e)
                }
                4 | 0xe | 0x18 => {
                    let (width, range) = match op {
                        4 => (Width::Byte, U8),
                        0xe => (Width::SignedByte, S8),
                        _ => (Width::Word, U16),
                    };
                    stack.push(self.t.value(Kind::Mem(arg, width), vec![], range))
                }
                0x2c | 0x34 => {
                    let e = stack.pop().unwrap();
                    self.store(self.var_at[&here], e, &mut stack, &mut out)
                }
                0x2e | 0x36 => {
                    let e = stack.pop().unwrap();
                    self.acts(e, &mut stack, &mut out);
                    self.settle(&mut stack, &mut out, |t, y| {
                        !matches!(t.effect(y), None | Some(Effect::Var))
                    });
                    let mut width = if op == 0x2e { Width::Byte } else { Width::Word };
                    if op == 0x2e
                        && !API.memory.contains_key(&(arg, width))
                        && API.memory.contains_key(&(arg, Width::SignedByte))
                    {
                        width = Width::SignedByte
                    }
                    let e = self.ordered(e, &mut out);
                    out.push(self.stmt(Do::Poke(arg, width), Some(e)))
                }
                0x52 | 0x58 | 0x4c => {
                    let (target, take, give, range, truth) = self.callee(op, arg);
                    let mut args = stack.split_off(stack.len() - take);
                    args.reverse();
                    if op == 0x4c {
                        // Unlike the engine, a Lua function sees a constant's sign.
                        for x in &mut args {
                            if let Some(v) = self.t.known(*x).filter(|v| *v >= 0xff00) {
                                *x = self.t.constant(v - 65536)
                            }
                        }
                    }
                    let e = self.t.add(Kind::Call(target), args, range, truth);
                    if give {
                        stack.push(e)
                    } else {
                        self.acts(e, &mut stack, &mut out);
                        let e = self.ordered(e, &mut out);
                        out.push(self.stmt(Do::Call, Some(e)))
                    }
                }
                0xbc => {
                    let e = stack.pop().unwrap();
                    if self.t.walk(e).into_iter().any(|x| self.t.acts(x)) {
                        self.acts(e, &mut stack, &mut out);
                        let e = self.ordered(e, &mut out);
                        out.push(self.stmt(Do::Call, Some(e)))
                    }
                }
                0xba => {
                    let e = stack.pop().unwrap();
                    let next = (p < end).then(|| self.code[p]);
                    if matches!(
                        self.t[e].kind,
                        Kind::Const(_) | Kind::Var(_) | Kind::Param(..) | Kind::Temp(..)
                    ) {
                        stack.extend([e, e])
                    } else if let Some(next) = next.filter(|i| matches!(i.op, 0x2c | 0x34)) {
                        let v = self.var_at[&p];
                        p += next.size;
                        self.keep(v, e, &mut stack, &mut out)
                    } else {
                        self.acts(e, &mut stack, &mut out);
                        let e = self.ordered(e, &mut out);
                        let temp = self.temp(e, &mut out);
                        stack.extend([temp, temp])
                    }
                }
                0x78 => {
                    let e = self.t.number(stack.pop().unwrap());
                    stack.push(self.t.minus(e))
                }
                0x84 => {
                    let e = stack.pop().unwrap();
                    stack.push(self.t.complement(e))
                }
                0x86 | 0x88 => {
                    let one = self.t.constant(1);
                    let op = if op == 0x86 { 0x5c } else { 0x5e };
                    let e = stack.pop().unwrap();
                    stack.push(self.t.binary(op, e, one))
                }
                0xbe => {
                    let e = stack.pop().unwrap();
                    stack.push(self.t.condition(e))
                }
                0x44 | 0x46 => {
                    let e = self.t.condition(stack.pop().unwrap());
                    self.acts(e, &mut stack, &mut out);
                    term = Term::If(self.ordered(e, &mut out));
                    // The successors are [next, target]. Make it [when true, when false].
                    if op == 0x46 {
                        self.funcs[f].blocks.get_mut(&start).unwrap().succ = vec![arg, p]
                    }
                }
                0x48 => {}
                0x50 => {
                    let e = self.funcs[f].gives.then(|| stack.pop().unwrap());
                    let e = e.map(|e| self.ordered(e, &mut out));
                    self.funcs[f].results.extend(e);
                    term = Term::Return(e)
                }
                0x56 => {
                    let e = stack.pop().map(|e| self.ordered(e, &mut out));
                    term = Term::End(e.filter(|_| self.rom.returns(self.id)))
                }
                _ => {
                    let b = stack.pop().unwrap();
                    let a = stack.pop().unwrap();
                    stack.push(self.t.binary(op, a, b))
                }
            }
        }
        let block = self.funcs[f].blocks.get_mut(&start).unwrap();
        debug_assert_eq!(block.start, start);
        block.stmts = out;
        block.term = term;
        stack
    }
    /// What a call goes to, how much it takes, whether it gives something, and what.
    fn callee(&self, op: u32, arg: u32) -> (Target, usize, bool, Range, bool) {
        match op {
            0x4c => {
                let i = self.funcs.iter().position(|g| g.entry == arg).unwrap();
                let g = &self.funcs[i];
                (Target::Sub(i), g.takes, g.gives, g.range, g.truth)
            }
            0x52 => {
                let i = arg as usize;
                let (takes, gives) = (self.rom.arguments(i), self.rom.returns(i));
                (Target::Script(i), takes, gives, U16, false)
            }
            _ => {
                let s = &API.services[&arg];
                let range = match s.ret {
                    // Party selection can return the full 16-bit word before
                    // the actor table has been initialized. Keep byte stores.
                    _ if arg == 7 => S16,
                    Some("byte") => U8,
                    Some("actor") => (-1, 0x7e),
                    Some("object") => S16,
                    Some("coord") => (0, 0x3fff),
                    _ => U16,
                };
                let truth = s.ret == Some("bool");
                let target = Target::Service(arg);
                (target, s.params.len(), s.ret.is_some(), range, truth)
            }
        }
    }
    /// Store a value that is also used afterwards.
    fn keep(&mut self, v: usize, e: Id, stack: &mut Vec<Id>, out: &mut Vec<Sid>) {
        let Var { range, truth, .. } = self.vars[v];
        if truth && self.t[e].truth {
            self.store(v, e, stack, out);
            stack.push(self.t.truth(Kind::Var(v), vec![]));
            return;
        }
        let kept = self.t.wrap(e, range);
        let (lo, hi) = (self.t[e].lo, self.t[e].hi);
        let fits = self.t.inside(e, range);
        let word = matches!(self.t[kept].kind, Kind::Wrap("u16" | "s16"));
        if self.t[kept].lo != lo && word || fits {
            self.store(v, e, stack, out);
            let range = if fits { (lo, hi) } else { range };
            stack.push(self.t.value(Kind::Var(v), vec![], range))
        } else {
            self.acts(e, stack, out);
            let e = self.ordered(e, out);
            let temp = self.temp(e, out);
            self.store(v, temp, stack, out);
            stack.push(temp)
        }
    }

    // Walking over the result.
    pub fn takes(&self, f: usize) -> usize {
        self.funcs[f].takes
    }
    /// These statements and all inside them.
    pub fn every(&self, stmts: &[Sid]) -> Vec<Sid> {
        fn visit(s: &Script, stmts: &[Sid], out: &mut Vec<Sid>) {
            for &i in stmts {
                out.push(i);
                visit(s, &s.stmts[i].body, out);
                visit(s, &s.stmts[i].other, out)
            }
        }
        let mut out = vec![];
        visit(self, stmts, &mut out);
        out
    }
    /// All statements of a function.
    pub fn body(&self, f: usize) -> Vec<Sid> {
        self.every(&self.funcs[f].body)
    }
    pub fn exprs(&self, s: Sid) -> Vec<Id> {
        self.stmts[s].e.map(|e| self.t.walk(e)).unwrap_or_default()
    }
    /// How often an expression reads a variable.
    pub fn reads(&self, e: Option<Id>, v: usize) -> usize {
        let parts = e.map(|e| self.t.walk(e)).unwrap_or_default();
        parts
            .into_iter()
            .filter(|&x| self.t[x].kind == Kind::Var(v))
            .count()
    }
}

/// Evaluate until argument ranges, signs and kinds stop changing.
pub(super) fn settle(rom: Rom, scripts: &mut [Script], roots: &HashSet<usize>) {
    let mut facts = Facts {
        params: (0..COUNT).map(|i| vec![U16; rom.arguments(i)]).collect(),
        locals: HashMap::new(),
    };
    for _ in 0..12 {
        let mut moved = false;
        let mut spawned = HashSet::new();
        let mut ranges: HashMap<_, Vec<Range>> = HashMap::new();
        let mut inner: HashMap<_, Vec<Passed>> = HashMap::new();
        for s in scripts.iter_mut() {
            s.evaluate(&facts);
            moved |= s.signs();
            for &f in &s.order {
                for b in s.funcs[f].blocks.values() {
                    let last = match b.term {
                        Term::None => None,
                        Term::If(e) => Some(e),
                        Term::Return(e) | Term::End(e) => e,
                    };
                    let trees = b.stmts.iter().filter_map(|&i| s.stmts[i].e).chain(last);
                    for e in trees.flat_map(|e| s.t.walk(e)) {
                        let Kind::Call(target) = s.t[e].kind else {
                            continue;
                        };
                        for (i, &a) in s.t[e].a.iter().enumerate() {
                            let Node { lo, hi, truth, .. } = s.t[a];
                            match target {
                                Target::Sub(g) => {
                                    let passed = if truth {
                                        Passed::Truth
                                    } else {
                                        Passed::Number((lo, hi))
                                    };
                                    inner.entry((s.id, g, i)).or_default().push(passed)
                                }
                                Target::Script(id) => {
                                    let range = if truth { U16 } else { (lo, hi) };
                                    ranges.entry((id, i)).or_default().push(range)
                                }
                                Target::Service(id) => {
                                    if API.services[&id].kinds[i] == "script"
                                        && let Some(v) = s.t.known(a)
                                    {
                                        spawned.insert(v as usize);
                                    }
                                }
                                Target::Lib(_) => {}
                            }
                        }
                    }
                }
            }
        }
        for (id, params) in facts.params.iter_mut().enumerate() {
            for (i, param) in params.iter_mut().enumerate() {
                let mut all = ranges.remove(&(id, i)).unwrap_or_default();
                // The engine starts scripts with their actor's handle in $00.
                if i == 0 && (roots.contains(&id) || spawned.contains(&id) || all.is_empty()) {
                    all.push((0, 0x7e))
                }
                let r = hull(&all).filter(|r| r.0 >= 0 && r.1 <= 65535);
                let r = r.unwrap_or(U16);
                moved |= *param != r;
                *param = r
            }
        }
        for (key, all) in inner {
            // A truth value stays one only if all callers agree.
            let numbers: Vec<_> = all
                .iter()
                .filter_map(|p| match p {
                    Passed::Number(r) => Some(*r),
                    Passed::Truth => None,
                })
                .collect();
            let passed = match hull(&numbers) {
                None => Passed::Truth,
                Some(r) if numbers.len() == all.len() => Passed::Number(r),
                Some(_) => Passed::Number(U16),
            };
            let old = facts.locals.insert(key, passed);
            moved |= old.unwrap_or(Passed::Number(U16)) != passed
        }
        if !moved {
            return;
        }
    }
    panic!("types do not settle")
}
fn hull(all: &[Range]) -> Option<Range> {
    let lo = all.iter().map(|r| r.0).min()?;
    Some((lo, all.iter().map(|r| r.1).max()?))
}

impl Script<'_> {
    /// Signs of word variables: any small negative value makes one signed.
    fn signs(&mut self) -> bool {
        let mut moved = false;
        for v in &mut self.vars {
            let t = &self.t;
            let top = if v.width == 1 { 255 } else { 65535 };
            let is = |e: Id, test: &dyn Fn(i64) -> bool| t[e].truth || t.known(e).is_some_and(test);
            if !v.truth
                && v.assigned.iter().any(|&e| is(e, &|x| x & top == top))
                && v.assigned
                    .iter()
                    .all(|&e| is(e, &|x| x & top == 0 || x & top == top))
            {
                v.truth = true;
                moved = true
            }
            if v.width != 2 || v.range != U16 || v.truth {
                continue;
            }
            let negative = |e: Id| t.known(e).is_some_and(|x| x >= 0xff00);
            let bin = |e: Id| matches!(t[e].kind, Kind::Bin(_));
            let loose = |e: Id| bin(e) || matches!(t[e].kind, Kind::Un(_) | Kind::Wrap(_));
            let small = |e: Id| t.inside(e, S16);
            if v.assigned
                .iter()
                .all(|&e| small(e) || negative(e) || loose(e))
                && v.assigned
                    .iter()
                    .any(|&e| t[e].lo < 0 && small(e) && !bin(e) || negative(e))
            {
                v.range = S16;
                moved = true
            }
        }
        moved
    }
}
