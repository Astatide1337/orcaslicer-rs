//! Byte-oriented Perl expressions for OrcaSlicer. See Boost.Regex v5's
//! basic_regex_parser, perl_matcher_non_recursive and regex_iterator.
mod parser;
mod replacement;
use std::collections::HashMap;
use std::ops::Range;
#[derive(Debug)]
pub struct Error {
    pub code: u8,
    pub position: usize,
    pub message: Vec<u8>,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(&self.message))
    }
}
impl std::error::Error for Error {}
fn error(code: u8, msg: &str) -> Error {
    Error { code, position: 0, message: msg.into() }
}
fn complexity() -> Error {
    error(
        18,
        "The complexity of matching the regular expression exceeded predefined bounds.  Try refactoring the regular expression to make each choice made by the state machine unambiguous.  This exception is thrown to prevent \"eternal\" matches that take an indefinite period time to locate.",
    )
}
type Names = HashMap<Vec<u8>, Vec<usize>>;
#[derive(Debug)]
pub struct Captures<'a> {
    pub ranges: Vec<Option<Range<usize>>>,
    names: &'a Names,
    last: usize,
}
impl Captures<'_> {
    pub fn get(&self, n: usize) -> Option<&Range<usize>> {
        self.ranges.get(n)?.as_ref()
    }
    pub fn name(&self, name: &[u8]) -> Option<&Range<usize>> {
        self.names.get(name)?.iter().find_map(|&n| self.get(n))
    }
}
#[derive(Clone, Copy, Default, Debug)]
struct Set([u64; 4]);
impl Set {
    fn has(self, b: u8) -> bool {
        self.0[usize::from(b / 64)] & (1 << (b % 64)) != 0
    }
    fn add(&mut self, b: u8) {
        self.0[usize::from(b / 64)] |= 1 << (b % 64)
    }
    fn invert(&mut self) {
        self.0 = self.0.map(|x| !x)
    }
}
fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}
fn line(b: u8) -> bool {
    matches!(b, 10 | 12 | 13)
}
#[derive(Debug)]
enum Node {
    Byte(Set),
    Anchor(u8),
    Newline,
    Grapheme,
    Collate(Set, Vec<[u8; 2]>, bool),
    Test(usize, usize, usize),
    Named(Vec<u8>, bool),
    Seq(Vec<usize>),
    Alt(Vec<usize>),
    Save(usize, usize),
    Atomic(usize),
    Look(usize, bool, usize),
    Repeat(usize, usize, usize, bool),
    Ref(usize, bool),
    Call(usize),
    Cond(usize, usize, usize),
    Verb(u8),
}
#[derive(Debug)]
pub struct Regex {
    nodes: Vec<Node>,
    groups: Vec<usize>,
    names: Names,
    len: usize,
    contains: Option<Vec<u8>>,
    recursive: bool,
}
#[derive(Clone, Copy)]
enum Task {
    Run(usize),
    Branch(usize, usize, usize),
    Prune(usize),
    Close(usize, usize),
    Repeat(usize, usize, usize),
    Cut(usize, usize),
    Assert(usize, usize, bool),
    Return,
    Retry(usize, usize, usize),
}
#[derive(Clone)]
struct State {
    pos: usize,
    start: usize,
    last: usize,
    caps: Vec<Option<Range<usize>>>,
    todo: Vec<Task>,
    choice: Option<usize>,
    atomic_depth: usize,
    calls: Vec<CallFrame>,
    counter: Option<usize>,
}
#[derive(Clone)]
struct CallFrame {
    group: usize,
    pos: usize,
    caps: Vec<Option<Range<usize>>>,
    last: usize,
}

// Boost's saved_repeater chain is separate from its recursion stack. Keep
// immutable links so that alternatives can restore a head without copying it.
enum Counter {
    Boundary(usize),
    Repeat { id: usize, count: usize, start: usize },
}
#[derive(Default)]
struct Counters(Vec<(Counter, Option<usize>)>);
impl Counters {
    fn push(&mut self, st: &mut State, counter: Counter) {
        self.0.push((counter, st.counter));
        st.counter = Some(self.0.len() - 1);
    }
    // perl_matcher.hpp, repeater_count::unwind_until. When passing a
    // different repeat Boost also steps past the marker immediately below it.
    fn lookup(&self, st: &State, id: usize) -> (usize, usize) {
        let mut cursor = st.counter;
        while let Some(i) = cursor {
            let (ref counter, next) = self.0[i];
            match counter {
                Counter::Repeat { id: key, count, start } if *key == id => return (*count, *start),
                Counter::Boundary(group) if st.calls.last().is_some_and(|c| c.group == *group) => break,
                _ => (),
            }
            cursor = next;
            if let Some(j) = cursor
                && matches!(self.0[j].0, Counter::Boundary(_))
            {
                cursor = self.0[j].1
            }
        }
        (0, usize::MAX)
    }
}
impl Regex {
    pub fn new(p: &[u8]) -> Result<Self, Error> {
        Self::compile(p, false)
    }
    /// Like boost::regex_match, require the entire subject.
    pub fn is_match(&self, s: &[u8]) -> Result<bool, Error> {
        // A common preset condition is an unanchored literal surrounded by dot-stars.
        if let Some(lit) = &self.contains {
            return Ok(s.windows(lit.len()).any(|w| w == lit));
        }
        Ok(self.full_match(s)?.is_some())
    }
    pub fn full_match(&self, s: &[u8]) -> Result<Option<Captures<'_>>, Error> {
        self.run(s, 0, true, false)
    }
    pub fn search(&self, s: &[u8]) -> Result<Option<Captures<'_>>, Error> {
        self.run(s, 0, false, false)
    }
    /// Retry at the previous end, excluding only an initial empty match.
    pub fn iter<'a>(&'a self, s: &'a [u8]) -> impl Iterator<Item = Result<Captures<'a>, Error>> + 'a {
        let (mut from, mut retry, mut done) = (0, false, false);
        std::iter::from_fn(move || {
            if done {
                return None;
            }
            done = true;
            match self.run(s, from, false, retry) {
                Ok(Some(m)) => {
                    let r = m.get(0).unwrap();
                    from = r.end;
                    retry = r.is_empty();
                    done = false;
                    Some(Ok(m))
                }
                Ok(None) => None,
                Err(e) => Some(Err(e)),
            }
        })
    }
    // The start map for a literal/group prefix. Unknown prefixes must
    // still enter the VM (in particular for assertions and control verbs).
    fn first_byte(&self, mut id: usize) -> Option<Set> {
        loop {
            id = match &self.nodes[id] {
                Node::Byte(set) => return Some(*set),
                Node::Seq(seq) => *seq.first()?,
                Node::Save(_, body) => *body,
                _ => return None,
            };
        }
    }
    fn run(&self, s: &[u8], from: usize, full: bool, retry: bool) -> Result<Option<Captures<'_>>, Error> {
        use Node::*;
        use Task::{Assert, Close, Cut, Retry, Return, Run};
        let n = (s.len() - from).max(1);
        // perl_matcher_common.hpp, estimate_max_state_count for random access.
        let mut budget = 100000usize
            .saturating_add(n.saturating_mul(self.len.max(1).saturating_pow(2)))
            .max((100000 + n.saturating_pow(2).min(99900000)).min(100000000));
        let mut begin = from;
        let mut alternatives: Vec<State> = vec![];
        let mut counters = Counters::default();
        let first = self.first_byte(self.groups[0]);
        let mut st = State {
            counter: None,
            pos: begin,
            start: begin,
            last: usize::MAX,
            caps: vec![None; self.groups.len()],
            todo: Vec::with_capacity(8),
            choice: None,
            atomic_depth: 0,
            calls: vec![],
        };
        while begin <= s.len() {
            if let Some(set) = first
                && !s.get(begin).is_some_and(|&b| set.has(b))
            {
                if full {
                    break;
                }
                begin += 1;
                continue;
            }
            counters.0.clear();
            st.counter = None;
            st.pos = begin;
            st.start = begin;
            st.last = usize::MAX;
            st.caps.fill(None);
            st.todo.clear();
            st.todo.push(Run(self.groups[0]));
            st.choice = None;
            st.atomic_depth = 0;
            st.calls.clear();
            let mut next = begin + 1;
            loop {
                'path: {
                    while let Some(task) = st.todo.pop() {
                        if budget == 0 {
                            return Err(complexity());
                        }
                        // Sequence and repeat dispatch are bookkeeping. Boost visits the
                        // actual repeat state and charges a failure when it backtracks.
                        if !matches!(task,Run(id) if matches!(self.nodes[id],Seq(_)|Node::Repeat(..)))
                            && !matches!(task, Retry(..) | Task::Branch(..))
                        {
                            budget -= 1
                        }

                        let frame_size = st.todo.len() + st.caps.len().saturating_mul(st.calls.len() + 1);
                        if alternatives.len() > 20000
                            || st.calls.len() > 1000
                            || counters.0.len() > 4_000_000
                            || frame_size.saturating_mul(alternatives.len() + 1) > 4_000_000
                        {
                            return Err(error(19, "Ran out of stack space trying to match the regular expression."));
                        }
                        let pos = st.pos;
                        match task {
                            Task::Branch(id, i, base) => {
                                let Alt(ids) = &self.nodes[id] else { unreachable!() };
                                if i + 1 < ids.len() {
                                    let mut other = st.clone();
                                    other.todo.push(Task::Branch(id, i + 1, base));
                                    alternatives.push(other)
                                }
                                st.choice = Some(base);
                                st.todo.push(Run(ids[i]))
                            }
                            Task::Prune(base) => {
                                alternatives.truncate(base);
                                break 'path;
                            }

                            Close(i, a) => {
                                st.caps[i] = Some(a..pos);
                                st.last = i
                            }
                            Cut(k, start) => {
                                st.atomic_depth -= 1;
                                // Boost discards saved captures on an atomic commit. Earlier
                                // choices then see groups closed inside the committed branch.
                                alternatives.truncate(k);
                                for state in &mut alternatives {
                                    for (dest, src) in state.caps.iter_mut().zip(&st.caps).skip(1) {
                                        if src.as_ref().is_some_and(|r| r.start >= start) {
                                            dest.clone_from(src)
                                        }
                                    }
                                }
                            }
                            Return => {
                                let frame = st.calls.pop().unwrap();
                                if !frame.caps.is_empty() {
                                    st.caps = frame.caps
                                }
                                st.last = frame.last;
                                // match_endmark pushes a closing marker. Whole-pattern
                                // recursion returns via match_match, which leaves it out.
                                if frame.group != 0 {
                                    counters.push(&mut st, Counter::Boundary(frame.group))
                                }
                            }
                            Assert(k, p, positive) => {
                                alternatives.truncate(k);
                                if !positive {
                                    break 'path;
                                }
                                st.pos = p
                            }
                            Retry(min, end, step) => {
                                st.pos = end;
                                if end != min {
                                    let mut other = st.clone();
                                    other.todo.push(Retry(min, end.wrapping_add(step), step));
                                    alternatives.push(other)
                                }
                            }
                            Task::Repeat(id, count, prev) => {
                                let Node::Repeat(body, min, max, lazy) = self.nodes[id] else { unreachable!() };
                                let tracked = self.recursive && !matches!(self.nodes[body], Byte(_));
                                let (count, prev) =
                                    if tracked && count > 0 { counters.lookup(&st, id) } else { (count, prev) };
                                if tracked {
                                    counters.push(&mut st, Counter::Repeat { id, count, start: pos })
                                }
                                if count >= max || prev == pos && count >= min {
                                    continue;
                                }
                                if let Byte(set) = self.nodes[body] {
                                    let mut end = pos;
                                    while end - pos < max && s.get(end).is_some_and(|&b| set.has(b)) {
                                        end += 1
                                    }
                                    if end - pos < min {
                                        break 'path;
                                    }
                                    let lo = pos + min;
                                    st.todo.push(if lazy { Retry(end, lo, 1) } else { Retry(lo, end, usize::MAX) });
                                    continue;
                                }
                                if let Call(group) = self.nodes[body]
                                    && let Some(set) = self.first_byte(self.groups[group])
                                    && !s.get(pos).is_some_and(|&b| set.has(b))
                                {
                                    if count < min {
                                        break 'path;
                                    }
                                    continue;
                                }
                                let again = [Task::Repeat(id, count + 1, pos), Run(body)];
                                // Boost uses the next state's start map to avoid saving a
                                // backtrack point when the suffix cannot match at this offset.
                                let skip = match st.todo.last() {
                                    Some(Run(i)) => match self.nodes[*i] {
                                        Byte(set) => s.get(pos).is_some_and(|&b| set.has(b)),
                                        _ => true,
                                    },
                                    _ => true,
                                };
                                let mut take = |state: &mut State| {
                                    if tracked {
                                        counters.push(state, Counter::Repeat { id, count: count + 1, start: pos })
                                    }
                                    state.todo.extend(again)
                                };
                                if count < min || !skip {
                                    take(&mut st)
                                } else {
                                    let mut other = st.clone();
                                    if lazy {
                                        take(&mut other)
                                    } else {
                                        take(&mut st)
                                    }
                                    alternatives.push(other)
                                }
                            }
                            Run(id) => match &self.nodes[id] {
                                Byte(set) => {
                                    if s.get(pos).is_some_and(|&b| set.has(b)) {
                                        st.pos += 1
                                    } else {
                                        break 'path;
                                    }
                                }
                                Grapheme => {
                                    if pos == s.len() {
                                        break 'path;
                                    }
                                    st.pos += 1
                                }
                                Collate(set, pairs, neg) => {
                                    let pair = pairs.iter().any(|p| s[pos..].starts_with(p));
                                    if pos == s.len() || (pair || set.has(s[pos])) == *neg {
                                        break 'path;
                                    }
                                    st.pos += if pair { 2 } else { 1 };
                                }
                                Test(test, yes, no) => {
                                    let mut other = st.clone();
                                    other.todo.push(Run(*no));
                                    let k = alternatives.len();
                                    alternatives.push(other);
                                    st.todo.extend([Run(*yes), Assert(k, pos, true), Run(*test)])
                                }
                                Newline => {
                                    if s[pos..].starts_with(b"\r\n") {
                                        st.pos += 2
                                    } else if s.get(pos).is_some_and(|b| matches!(b, 10..=13 | 133)) {
                                        st.pos += 1
                                    } else {
                                        break 'path;
                                    }
                                }
                                Anchor(a) => {
                                    let l = pos.checked_sub(1).map(|i| s[i]);
                                    let r = s.get(pos).copied();
                                    let crlf = l == Some(13) && r == Some(10);
                                    let (left, right) = (l.is_some_and(word), r.is_some_and(word));
                                    if !match a {
                                        b'A' => pos == 0,
                                        b'z' => pos == s.len(),
                                        b'G' => pos == from,
                                        // The search start map for a leading soft end contains CR and LF.
                                        b'Z' => {
                                            (id != self.groups[0] || r != Some(12))
                                                && s[pos..].iter().copied().all(line)
                                        }
                                        b'^' => pos == 0 || !crlf && l.is_some_and(line),
                                        b'$' => r.is_none() || !crlf && r.is_some_and(line),
                                        b'b' => left != right,
                                        b'B' => left == right,
                                        b'<' => !left && right,
                                        b'>' => left && !right,
                                        b'K' => {
                                            st.start = pos;
                                            true
                                        }
                                        _ => false,
                                    } {
                                        break 'path;
                                    }
                                }
                                Seq(ids) => st.todo.extend(ids.iter().rev().copied().map(Run)),
                                Alt(_) => st.todo.push(Task::Branch(id, 0, alternatives.len())),
                                Save(i, body) => st.todo.extend([Close(*i, pos), Run(*body)]),
                                Atomic(body) => {
                                    st.atomic_depth += 1;
                                    if st.atomic_depth >= 80 {
                                        return Err(complexity());
                                    }
                                    st.todo.extend([Cut(alternatives.len(), pos), Run(*body)])
                                }
                                Look(body, positive, width) => {
                                    if *width > pos {
                                        if *positive {
                                            break 'path;
                                        }
                                        continue;
                                    }
                                    let k = alternatives.len();
                                    if !positive {
                                        alternatives.push(st.clone())
                                    }
                                    st.pos -= width;
                                    st.todo.extend([Assert(k, pos, *positive), Run(*body)])
                                }
                                Node::Repeat(..) => st.todo.push(Task::Repeat(id, 0, usize::MAX)),
                                Ref(_, icase) | Named(_, icase) => {
                                    let range = match &self.nodes[id] {
                                        Ref(i, _) => st.caps.get(*i).and_then(Option::as_ref),
                                        Named(name, _) => self.names[name].iter().find_map(|&i| st.caps[i].as_ref()),
                                        _ => unreachable!(),
                                    };
                                    let Some(range) = range else { break 'path };
                                    let value = &s[range.clone()];
                                    if !s[pos..].get(..value.len()).is_some_and(|v| {
                                        if *icase { v.eq_ignore_ascii_case(value) } else { v == value }
                                    }) {
                                        break 'path;
                                    }
                                    st.pos += value.len()
                                }
                                Call(i) => {
                                    if st.calls.iter().rev().find(|c| c.group == *i).is_some_and(|c| c.pos == pos) {
                                        break 'path;
                                    }
                                    st.calls.push(CallFrame {
                                        group: *i,
                                        pos,
                                        caps: if st.caps.len() == 1 { vec![] } else { st.caps.clone() },
                                        last: st.last,
                                    });
                                    counters.push(&mut st, Counter::Boundary(*i));
                                    st.todo.extend([Return, Run(self.groups[*i])])
                                }
                                Cond(i, yes, no) => st.todo.push(Run(
                                    if if *i == usize::MAX {
                                        !st.calls.is_empty()
                                    } else {
                                        st.caps.get(*i).is_some_and(Option::is_some)
                                    } {
                                        *yes
                                    } else {
                                        *no
                                    },
                                )),
                                Verb(v) => match v {
                                    b'F' => break 'path,
                                    b'A' => {
                                        while let Some(t) = st.todo.pop() {
                                            match t {
                                                Close(i, a) => {
                                                    st.caps[i] = Some(a..pos);
                                                    st.last = i
                                                }
                                                Assert(..) | Return => {
                                                    st.todo.push(t);
                                                    break;
                                                }
                                                _ => (),
                                            }
                                        }
                                    }
                                    _ => {
                                        // A verb takes effect when unwinding reaches it. A successful
                                        // atomic group may discard the marker before that happens.
                                        let mut marker = st.clone();
                                        marker.todo.clear();
                                        let base = if *v == b'T' { st.choice.unwrap_or(0) } else { 0 };
                                        marker.todo.push(Task::Prune(base));
                                        alternatives.push(marker);
                                        if *v == b'C' {
                                            next = s.len() + 1
                                        } else if *v == b'S' {
                                            next = next.max(pos)
                                        }
                                    }
                                },
                            },
                        }
                    }
                    if st.start <= st.pos
                        && st.start >= from
                        && (!full || st.pos == s.len() && st.start == 0)
                        && (!retry || st.pos != from)
                    {
                        st.caps[0] = Some(st.start..st.pos);
                        return Ok(Some(Captures { ranges: st.caps, names: &self.names, last: st.last }));
                    }
                }

                if let Some(other) = alternatives.pop() {
                    st = other;
                    continue;
                }
                break;
            }
            if full {
                break;
            }
            begin = next;
        }
        Ok(None)
    }
}
