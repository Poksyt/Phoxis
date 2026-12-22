//! Finding Discord functions again in another build of its exe.
//!
//! The whole exe is indexed once (about ten seconds): every function gets a feature set that survives a rebuild, made
//! of instruction kinds, struct offsets, constants and what its data references point at (texts, source file names),
//! never addresses. A fingerprint is that feature set for one function plus those of the functions calling it and the
//! ones it calls, which tell lookalikes (GPUI has one copy per type) apart. A place inside a function is stored as an
//! instruction of it and found again by lining the two instruction lists up.
//!
//! Fingerprint file, one line each:
//!   `name kind n loose minhash callers_count callers callees [index sequence]`
//! `kind`: fn (the function), end (function and its end), at (an instruction), rel (its rel32 field), to (what it
//! points at), disp (its memory displacement), imm (its immediate). Lines with the same name are alternatives from
//! different builds; `name[]` is a list, `name[3]` being its element 3.
use iced_x86::*;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

const BASE: u64 = 0x1_4000_0000;
const HASHES: usize = 48;

fn h(a: u64, b: u64) -> u64 {
    let x = (a.rotate_left(5) ^ b).wrapping_mul(0x517c_c1b7_2722_0a95);
    x ^ (x >> 29)
}

struct Sec {
    va: u32,
    size: u32,
    raw: u32,
    raw_size: u32,
    name: [u8; 8],
}

/// What a function looks like, without addresses.
#[derive(Clone, PartialEq)]
struct Shape {
    n: u32,
    loose: u64,
    mh: [u16; HASHES],
}

struct Fun {
    start: u32,
    end: u32,
    strict: u64,
    shape: Shape,
    /// functions it refers to, in order
    refs: Vec<u32>,
}

pub struct Image<'a> {
    d: &'a [u8],
    secs: Vec<Sec>,
    funs: Vec<Fun>,
    idx: FxHashMap<u32, u32>,
    callers: Vec<Vec<u32>>,
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn u64_at(d: &[u8], o: usize) -> u64 {
    d.get(o..o + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
}

/// How alike two functions are, 0 to 1.
fn sim(a: &Shape, b: &Shape) -> f32 {
    if a.loose == b.loose {
        return 1.0;
    }
    let same = a.mh.iter().zip(&b.mh).filter(|(x, y)| x == y).count() as f32 / HASHES as f32;
    (same * 0.8 + a.n.min(b.n) as f32 / a.n.max(b.n).max(1) as f32 * 0.2).min(0.99)
}

impl<'a> Image<'a> {
    pub fn new(d: &'a [u8]) -> Option<Self> {
        let pe = u32_at(d, 0x3c) as usize;
        let count = u32_at(d, pe + 4) as usize >> 16;
        let first = pe + 24 + (u32_at(d, pe + 20) as usize & 0xffff);
        let secs: Vec<Sec> = (0..count)
            .map(|i| first + 40 * i)
            .map(|o| Some(Sec { va: u32_at(d, o + 12), size: u32_at(d, o + 8), raw: u32_at(d, o + 20), raw_size: u32_at(d, o + 16),
                                name: d.get(o..o + 8)?.try_into().ok()? }))
            .collect::<Option<_>>()?;
        let mut img = Image { d, secs, funs: vec![], idx: Default::default(), callers: vec![] };
        let pd = img.secs.iter().find(|s| &s.name == b".pdata\0\0")?;
        let (raw, n) = (pd.raw as usize, pd.size as usize / 12);
        let mut known: Vec<(u32, u32)> =
            (0..n).map(|i| (u32_at(d, raw + 12 * i), u32_at(d, raw + 12 * i + 4))).filter(|x| x.0 != 0).collect();
        known.sort_unstable();
        known.dedup_by_key(|x| x.0);
        let mut funs: Vec<Fun> = known.par_iter().map(|&(s, e)| img.fun(s, e)).collect();
        // leaf functions have no unwind info: take them from the references to them
        let text = img.secs.iter().find(|s| &s.name == b".text\0\0\0")?;
        let (t0, t1) = (text.va, text.va + text.size);
        let mut leaves: Vec<u32> = funs.iter().flat_map(|f| &f.refs).copied()
            .filter(|&r| r >= t0 && r < t1 && {
                let i = known.partition_point(|y| y.0 <= r);
                i == 0 || known[i - 1].1 <= r
            })
            .collect::<FxHashSet<u32>>().into_iter().collect();
        leaves.sort_unstable();
        let more: Vec<Fun> = leaves.par_iter().enumerate().map(|(k, &s)| {
            let next = known.get(known.partition_point(|y| y.0 <= s)).map_or(t1, |y| y.0);
            let limit = leaves.get(k + 1).map_or(next, |&n| next.min(n)).min(s + 4096);
            img.fun(s, img.leaf_end(s, limit))
        }).collect();
        funs.extend(more);
        funs.sort_unstable_by_key(|f| f.start);
        img.idx = funs.iter().enumerate().map(|(i, f)| (f.start, i as u32)).collect();
        img.callers = vec![vec![]; funs.len()];
        for (i, f) in funs.iter().enumerate() {
            for t in &f.refs {
                if let Some(&j) = img.idx.get(t) {
                    if img.callers[j as usize].last() != Some(&(i as u32)) {
                        img.callers[j as usize].push(i as u32);
                    }
                }
            }
        }
        img.funs = funs;
        Some(img)
    }

    fn off(&self, rva: u32) -> Option<usize> {
        self.secs.iter().find(|s| rva >= s.va && rva - s.va < s.raw_size).map(|s| (rva - s.va + s.raw) as usize)
    }

    fn code(&self, start: u32, end: u32) -> Decoder<'a> {
        let d = self.d;
        let o = self.off(start).unwrap_or(d.len());
        Decoder::with_ip(64, &d[o..(o + (end - start) as usize).min(d.len()).max(o)], start as u64, 0)
    }

    fn leaf_end(&self, s: u32, e: u32) -> u32 {
        let mut far = 0;
        for i in &mut self.code(s, e) {
            if i.is_invalid() {
                break;
            }
            if i.is_jcc_short_or_near() || i.is_jmp_short_or_near() {
                let t = i.near_branch_target();
                if t > i.ip() && t < e as u64 {
                    far = far.max(t);
                }
            }
            let ends = matches!(i.flow_control(), FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::IndirectBranch);
            if ends && i.next_ip() > far {
                return i.next_ip() as u32;
            }
        }
        e
    }

    /// What a data reference points at: a hash that survives rebuilds, and the functions in it if it is a vtable.
    fn data(&self, rva: u32) -> (u64, Vec<u32>) {
        let Some(o) = self.off(rva).filter(|o| o + 128 < self.d.len()) else { return (1, vec![]) };
        let sec = self.secs.iter().find(|s| rva >= s.va && rva - s.va < s.raw_size).unwrap();
        match &sec.name {
            b".text\0\0\0" => return (2, vec![rva]),
            b".rdata\0\0" => {}
            _ => return (3, vec![]),
        }
        let (a, b, c) = (u64_at(self.d, o), u64_at(self.d, o + 8), u64_at(self.d, o + 16));
        let ptr = |x: u64| x > BASE && x < BASE + 0x3000_0000;
        if ptr(a) && b > 5 && b < 300 {
            // a panic location: the source file's name
            if let Some(name) = self.off((a - BASE) as u32).and_then(|p| self.d.get(p..p + b as usize)).filter(|s| s.ends_with(b".rs")) {
                let cut = name.iter().rposition(|&c| c == b'\\' || c == b'/').map_or(0, |k| k + 1);
                return (name[cut..].iter().fold(77, |x, &c| h(x, c as u64)), vec![]);
            }
        }
        if (ptr(a) || a == 0) && b < 0x10_0000 && c.is_power_of_two() && c <= 64 {
            // a vtable: drop, size, align, methods
            let text = self.secs.iter().find(|s| &s.name == b".text\0\0\0").unwrap();
            let fns = [0].into_iter().chain(3..14).map(|k| u64_at(self.d, o + 8 * k))
                .enumerate().take_while(|&(k, x)| k == 0 || ptr(x))
                .filter(|x| ptr(x.1)).map(|x| (x.1 - BASE) as u32)
                .filter(|&r| r >= text.va && r < text.va + text.size).collect();
            return (h(h(78, b), c), fns);
        }
        let head = &self.d[o..o + 12];
        if head.iter().all(|c| (32..127).contains(c)) {
            return (head.iter().fold(79, |x, &c| h(x, c as u64)), vec![]);
        }
        if head[..8] == [0; 8] {
            return (4, vec![]);
        }
        if ptr(a) { (5, vec![]) } else { (h(80, a), vec![]) }
    }

    /// One instruction as hashes, with (strict) and without (loose) what a rebuild changes.
    fn token(&self, i: &Instruction, s: u32, e: u32, refs: &mut Vec<u32>) -> (u64, u64) {
        let mut strict = h(3, i.mnemonic() as u64);
        let mut loose = strict;
        for k in 0..i.op_count() {
            match i.op_kind(k) {
                OpKind::Register => strict = h(strict, i.op_register(k) as u64 + 1000),
                OpKind::Memory if i.is_ip_rel_memory_operand() => {
                    let (x, fns) = self.data(i.ip_rel_memory_address() as u32);
                    strict = h(strict, x);
                    loose = h(loose, x);
                    refs.extend(fns);
                }
                OpKind::Memory => {
                    let (b, d) = (i.memory_base(), i.memory_displacement64());
                    strict = h(h(strict, d), (b as u64) << 16 | (i.memory_index() as u64) << 4 | i.memory_index_scale() as u64);
                    loose = h(loose, if b == Register::RSP || b == Register::RBP { 9 } else { d });
                }
                OpKind::NearBranch64 => {
                    let t = i.near_branch_target() as u32;
                    if i.is_call_near() || t < s || t >= e {
                        refs.push(t);
                    } else {
                        strict = h(strict, (t as u64).wrapping_sub(i.ip()));
                    }
                    loose = h(loose, 8);
                }
                _ => {
                    if let Ok(v) = i.try_immediate(k) {
                        strict = h(strict, v);
                        loose = h(loose, if v < 0x10000 { v } else { 7 });
                    }
                }
            }
        }
        (strict, loose)
    }

    fn fun(&self, s: u32, e: u32) -> Fun {
        let (mut strict, mut loose, mut n) = (1, 1, 0);
        let (mut a, mut b) = (0, 0);
        let mut refs = vec![];
        let mut mins = [u32::MAX; HASHES];
        for i in &mut self.code(s, e) {
            n += 1;
            let (st, lo) = self.token(&i, s, e, &mut refs);
            strict = h(strict, st);
            loose = h(loose, lo);
            let gram = h(h(a, b), lo); // three instructions in a row
            (a, b) = (b, lo);
            let mut x = gram;
            for m in &mut mins {
                x = x.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23) ^ gram;
                *m = (*m).min((x >> 20) as u32);
            }
        }
        let mh = mins.map(|m| (m ^ (m >> 16)) as u16);
        Fun { start: s, end: e, strict: h(strict, n as u64), shape: Shape { n, loose: h(loose, n as u64), mh }, refs }
    }

    fn sequence(&self, f: &Fun) -> (Vec<Instruction>, Vec<u32>) {
        let mut refs = vec![];
        self.code(f.start, f.end).iter().map(|i| { let t = self.token(&i, f.start, f.end, &mut refs).1 as u32; (i, t) }).unzip()
    }

    fn containing(&self, rva: u32) -> Option<usize> {
        let k = self.funs.partition_point(|f| f.start <= rva).checked_sub(1)?;
        (rva < self.funs[k].end).then_some(k)
    }

    fn callees(&self, k: usize) -> impl Iterator<Item = &Fun> {
        self.funs[k].refs.iter().filter_map(|t| self.idx.get(t)).map(|&j| &self.funs[j as usize])
    }

    /// The fingerprint line of `name`: `kind` at `rva` (see the top of this file).
    pub fn fingerprint(&self, name: &str, kind: &str, rva: u32) -> Option<String> {
        let k = self.containing(rva)?;
        let f = &self.funs[k];
        let list = |v: Vec<&Shape>| if v.is_empty() { "-".into() } else { v.iter().map(|s| shape_text(s)).collect::<Vec<_>>().join(",") };
        let mut callers: Vec<&Shape> = vec![];
        for &c in &self.callers[k] {
            let s = &self.funs[c as usize].shape;
            if callers.len() < 8 && s.n >= 12 && !callers.contains(&s) {
                callers.push(s);
            }
        }
        let callees = self.callees(k).take(12).map(|f| &f.shape).collect();
        let mut out = format!("{name} {kind} {} {} {} {}", shape_text(&f.shape), self.callers[k].len(), list(callers), list(callees));
        if !matches!(kind, "fn" | "end") {
            let (code, seq) = self.sequence(f);
            let at = code.iter().position(|i| rva >= i.ip() as u32 && rva < i.next_ip() as u32)?;
            out += &format!(" {at} {}", seq.iter().map(|x| format!("{x:08x}")).collect::<String>());
        }
        Some(out)
    }

    /// The function most like the fingerprint: (index, score, how alike it is by itself), or None if it isn't clear.
    fn find(&self, p: &Print) -> Result<(usize, f32), String> {
        let mut own: Vec<(f32, u32)> = self.funs.par_iter().enumerate()
            .map(|(i, f)| (sim(&p.shape, &f.shape), i as u32)).filter(|x| x.0 > 0.45).collect();
        own.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let Some(&(best, _)) = own.first() else { return Err("nothing alike".into()) };
        let near = own.partition_point(|x| x.0 >= best - 0.3).min(20_000);
        let mut scored: Vec<(f32, f32, u32)> = own[..near].par_iter().map(|&(s, i)| {
            let i = i as usize;
            let mean = |v: Vec<f32>| if v.is_empty() { 1.0 } else { v.iter().sum::<f32>() / v.len() as f32 };
            let theirs: Vec<&Shape> = self.callees(i).take(16).map(|f| &f.shape).collect();
            let callees = mean(p.callees.iter().enumerate()
                .map(|(k, c)| theirs.iter().enumerate().filter(|(j, _)| j.abs_diff(k) <= 2).map(|(_, t)| sim(c, t)).fold(0.0, f32::max)).collect());
            let users = &self.callers[i];
            let callers = mean(p.callers.iter()
                .map(|c| users.iter().take(400).map(|&u| sim(c, &self.funs[u as usize].shape)).fold(0.0, f32::max)).collect());
            let popular = ((users.len() as f32 + 1.0) / (p.users as f32 + 1.0)).log2().abs().min(4.0);
            (s + 0.5 * callees + 0.5 * callers - 0.04 * popular, s, i as u32)
        }).collect();
        scored.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
        let (score, _, i) = scored[0];
        if score < 1.15 {
            return Err(format!("best score {score:.2}"));
        }
        let f = &self.funs[i as usize];
        // a lookalike as good as the best one is fine only if it is the same code calling the same functions
        if let Some(o) = scored[1..].iter().take_while(|o| score - o.0 < 0.03).map(|o| &self.funs[o.2 as usize])
            .find(|o| o.strict != f.strict || o.refs.len() != f.refs.len() || o.refs.iter().zip(&f.refs).any(|(a, b)| a != b && !self.same(*a, *b))) {
            return Err(format!("{:x} and {:x} are too alike", f.start, o.start));
        }
        Ok((i as usize, score))
    }

    fn same(&self, a: u32, b: u32) -> bool {
        matches!((self.idx.get(&a), self.idx.get(&b)), (Some(&a), Some(&b)) if self.funs[a as usize].strict == self.funs[b as usize].strict)
    }

    fn resolve(&self, p: &Print) -> Result<(f32, String), String> {
        let (k, score) = self.find(p)?;
        let f = &self.funs[k];
        let value = match p.kind {
            "fn" => format!("{:x}", f.start),
            "end" => format!("{:x}-{:x}", f.start, f.end),
            kind => {
                let (code, seq) = self.sequence(f);
                let at = align(&p.seq, &seq, p.at).ok_or("its instruction is gone")?;
                let i = &code[at];
                match kind {
                    "at" => format!("{:x}", i.ip()),
                    "rel" => format!("{:x}", i.next_ip() - 4),
                    "to" if i.is_ip_rel_memory_operand() => format!("{:x}", i.ip_rel_memory_address()),
                    "to" => format!("{:x}", i.near_branch_target()),
                    "disp" => format!("{:x}", i.memory_displacement64()),
                    _ => format!("{:x}", (0..i.op_count()).find_map(|k| i.try_immediate(k).ok()).ok_or("no immediate")?),
                }
            }
        };
        Ok((score, value))
    }
}

/// Where instruction `at` of `a` is in `b`: both lists are cut at their common parts (longest first), like a diff.
fn align(a: &[u32], b: &[u32], at: usize) -> Option<usize> {
    let (mut a0, mut a1, mut b0, mut b1) = (0, a.len(), 0, b.len());
    loop {
        // the longest common run
        let mut places: FxHashMap<u32, Vec<usize>> = Default::default();
        for (j, x) in b[b0..b1].iter().enumerate() {
            places.entry(*x).or_default().push(j + b0);
        }
        let (mut best, mut runs) = ((0, 0, 0), FxHashMap::<usize, usize>::default());
        for i in a0..a1 {
            let mut now = FxHashMap::default();
            for &j in places.get(&a[i]).into_iter().flatten() {
                let n = if j > b0 { runs.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                now.insert(j, n);
                if n > best.0 {
                    best = (n, i + 1 - n, j + 1 - n);
                }
            }
            runs = now;
        }
        let (n, i, j) = best;
        if n == 0 {
            // an instruction that changed (a moved struct field) between two that didn't
            return (a1 - a0 == b1 - b0 && a1 > a0).then(|| b0 + at - a0);
        }
        if at >= i && at < i + n {
            return Some(j + at - i);
        }
        if at < i { (a1, b1) = (i, j) } else { (a0, b0) = (i + n, j + n) }
    }
}

fn shape_text(s: &Shape) -> String {
    format!("{}:{:x}:{}", s.n, s.loose, s.mh.iter().map(|m| format!("{m:04x}")).collect::<String>())
}

fn parse_shape(t: &str) -> Option<Shape> {
    let mut p = t.split(':');
    let (n, loose, mh) = (p.next()?.parse().ok()?, u64::from_str_radix(p.next()?, 16).ok()?, p.next()?);
    let mut out = [0; HASHES];
    for (k, o) in out.iter_mut().enumerate() {
        *o = u16::from_str_radix(mh.get(4 * k..4 * k + 4)?, 16).ok()?;
    }
    Some(Shape { n, loose, mh: out })
}

struct Print<'a> {
    name: &'a str,
    kind: &'a str,
    shape: Shape,
    users: usize,
    callers: Vec<Shape>,
    callees: Vec<Shape>,
    at: usize,
    seq: Vec<u32>,
}

fn parse(line: &str) -> Option<Print<'_>> {
    let mut w = line.split(' ');
    let (name, kind, shape, users) = (w.next()?, w.next()?, parse_shape(w.next()?)?, w.next()?.parse().ok()?);
    let list = |t: &str| if t == "-" { Some(vec![]) } else { t.split(',').map(parse_shape).collect::<Option<Vec<_>>>() };
    let (callers, callees) = (list(w.next()?)?, list(w.next()?)?);
    let at = w.next().map_or(Some(0), |x| x.parse().ok())?;
    let seq = w.next().unwrap_or("");
    let seq = (0..seq.len() / 8).map(|k| u32::from_str_radix(&seq[8 * k..8 * k + 8], 16).ok()).collect::<Option<_>>()?;
    Some(Print { name, kind, shape, users, callers, callees, at, seq })
}

/// `name value` for each name found and `name ?reason` for the others.
pub fn find_all(img: &Image, prints: &str) -> String {
    let prints: Vec<Print> = prints.lines().filter_map(parse).collect();
    let results: Vec<_> = prints.par_iter().map(|p| img.resolve(p)).collect();
    let mut names: Vec<&str> = vec![];
    for p in &prints {
        if !names.contains(&p.name) {
            names.push(p.name);
        }
    }
    names.iter().map(|n| {
        let all = || prints.iter().zip(&results).filter(|x| x.0.name == *n);
        // the best of the builds the fingerprints came from
        match all().filter_map(|x| x.1.as_ref().ok()).max_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((_, v)) => format!("{n} {v}\n"),
            None => format!("{n} ?{}\n", all().filter_map(|x| x.1.as_ref().err()).next().unwrap()),
        }
    }).collect()
}

unsafe fn answer(text: String, out: *mut u8, cap: usize) -> usize {
    if text.len() <= cap {
        std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
    }
    text.len()
}

/// Looks the fingerprints (text) up in an exe (its bytes). Returns the answer's length, written to `out` if it fits.
#[no_mangle]
pub unsafe extern "C" fn phoxis_find(exe: *const u8, exe_len: usize, prints: *const u8, prints_len: usize, out: *mut u8, cap: usize) -> usize {
    std::panic::catch_unwind(|| {
        let (exe, prints) = (std::slice::from_raw_parts(exe, exe_len), std::slice::from_raw_parts(prints, prints_len));
        let text = Image::new(exe).zip(std::str::from_utf8(prints).ok()).map_or(String::new(), |(img, p)| find_all(&img, p));
        answer(text, out, cap)
    }).unwrap_or(0)
}

/// Makes the fingerprints of `name kind rva` lines (development only, see tools/fingerprints.py).
#[no_mangle]
pub unsafe extern "C" fn phoxis_fingerprint(exe: *const u8, exe_len: usize, list: *const u8, list_len: usize, out: *mut u8, cap: usize) -> usize {
    std::panic::catch_unwind(|| {
        let (exe, list) = (std::slice::from_raw_parts(exe, exe_len), std::slice::from_raw_parts(list, list_len));
        let Some((img, list)) = Image::new(exe).zip(std::str::from_utf8(list).ok()) else { return 0 };
        let text = list.lines().filter_map(|l| {
            let mut w = l.split(' ');
            let (name, kind, rva) = (w.next()?, w.next()?, u32::from_str_radix(w.next()?, 16).ok()?);
            Some(img.fingerprint(name, kind, rva).unwrap_or_else(|| format!("!{l}")) + "\n")
        }).collect();
        answer(text, out, cap)
    }).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_around_changes() {
        let a = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(align(&a, &[9, 9, 1, 2, 3, 40, 5, 6, 7, 8], 3), Some(5)); // changed in place
        assert_eq!(align(&a, &[1, 2, 3, 9, 9, 4, 5, 6, 7, 8], 4), Some(6)); // moved
        assert_eq!(align(&a, &[1, 2, 3, 5, 6, 7, 8], 3), None); // gone
    }
}
