//! Compiled AutoLISP: Visual LISP `.fas` files (FAS4 from AutoCAD 2000–2020, FAS5 from 2021 on)
//! and `.vlx` applications that bundle them with DCL dialogs. The VLX/FAS layouts and the
//! instruction set follow Fas-Disasm (Hopfengetraenk/Fas-Disasm, `FasFile.cls`), each instruction
//! checked against what AutoCAD 2025's `vlisp-compile` produces for known source
//! (`docs/master-v2/oracle/fas`). Loading compiled code is the decision of ADR-004 (option 2).
//!
//! A FAS file holds two byte-code streams, each with its own table of constants: the function
//! stream (module 1: the `defun` bodies) and the loader stream (module 0). The loader first fills
//! both tables (strings, symbols, numbers, lists and the compiled functions themselves), then its
//! main part runs like the file's top-level forms (`(setq C:CMD <function>)`, …). The byte code
//! runs in [`super::eval`]'s machine (a `Frame::Fas`) so a compiled routine waits for input, calls
//! interpreted ones and unwinds on errors like an interpreted one.

use std::sync::{Arc, OnceLock};

use super::eval::Ctx;
use super::value::{Func, Sym, Value};
use super::{LispError, eval};

/// Largest compiled file read.
pub const MAX_BYTES: usize = 64 << 20;
/// Most constants one table may declare.
const MAX_CONSTS: usize = 1 << 20;
/// Instructions one machine step runs before letting the machine count a step.
const SLICE: usize = 512;
/// Deepest operand stack in one call.
const MAX_OPERANDS: usize = 1 << 16;

/// One FAS file: module 0 is its loader stream, module 1 its function stream.
pub struct Unit {
    pub name: String,
    modules: [Module; 2],
}

struct Module {
    code: Vec<u8>,
    consts: OnceLock<Vec<Value>>,
}

/// Where a compiled function starts.
#[derive(Clone)]
pub struct Compiled {
    unit: Arc<Unit>,
    module: u8,
    offset: u32,
}

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<compiled {}:{}@{}>", self.unit.name, self.module, self.offset)
    }
}

/// What a compiled file loads: the main part of each FAS file, run in order, and the dialogs a
/// VLX carries.
pub struct Program {
    pub mains: Vec<Value>,
    pub dcl: Vec<(String, String)>,
    /// Resources a VLX carries that are neither FAS nor DCL (by type), not loaded.
    pub skipped: Vec<String>,
}

/// Compiled AutoLISP by its name or first bytes.
pub fn is_compiled(name: &str, bytes: &[u8]) -> bool {
    let ext = std::path::Path::new(&name.replace('\\', "/")).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let head = &bytes[..bytes.len().min(64)];
    matches!(ext.as_deref(), Some("fas" | "vlx")) || find(head, b"FAS4-FILE").is_some() || find(head, b"FAS5-FILE").is_some() || head.starts_with(b"VRTLIB-")
}

/// A compiled file's bytes carried in a `String`, one char per byte (U+0000–U+00FF), so it goes
/// through the paths that load LISP source unchanged.
pub fn carry(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// The bytes [`carry`] put in a string; `None` when it holds other text.
pub fn uncarry(text: &str) -> Option<Vec<u8>> {
    text.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect()
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Read a `.vlx` or `.fas` file.
pub fn load(name: &str, bytes: &[u8]) -> Result<Program, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("{name}: compiled file larger than 64 MB"));
    }
    if bytes.starts_with(b"VRTLIB-1") {
        return load_vlx(name, bytes);
    }
    let main = load_fas(name, bytes)?;
    Ok(Program { mains: vec![main], dcl: Vec::new(), skipped: Vec::new() })
}

fn load_vlx(name: &str, bytes: &[u8]) -> Result<Program, String> {
    let damaged = |what: &str| format!("{name}: damaged VLX ({what})");
    let mut program = Program { mains: Vec::new(), dcl: Vec::new(), skipped: Vec::new() };
    let mut off = 12usize;
    while off + 7 <= bytes.len() {
        let size = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize;
        // The library ends with an empty record and its signature again.
        if size == 0 || bytes[off..].starts_with(b"VRTLIB-") {
            break;
        }
        let kind = u16::from_le_bytes([bytes[off + 4], bytes[off + 5]]);
        let len = usize::from(bytes[off + 6]);
        let end = off.checked_add(size).filter(|&e| e <= bytes.len() && size >= 7 + len).ok_or_else(|| damaged("record size"))?;
        let res = String::from_utf8_lossy(&bytes[off + 7..off + 7 + len]).into_owned();
        let data = &bytes[off + 7 + len..end];
        match kind {
            0x532 => program.mains.push(load_fas(&format!("{name}:{res}"), data)?),
            0x546 => program.dcl.push((format!("{res}.dcl"), ansi(data))),
            // The application's properties and file list: the files come in that order anyway.
            0x4d8 => {}
            other => program.skipped.push(format!("{res} (type {other:#x})")),
        }
        off = (end + 3) & !3;
    }
    if program.mains.is_empty() && program.dcl.is_empty() {
        return Err(damaged("no FAS or DCL inside"));
    }
    Ok(program)
}

/// Text in the Windows-1252 code page, which AutoCAD up to 2020 wrote FAS4 strings and VLX
/// dialogs in.
fn ansi(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—',
        '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { HIGH[usize::from(b - 0x80)] } else { char::from(b) }).collect()
}

/// The two streams of a FAS file, decrypted: (table size, code), function stream first.
fn streams(name: &str, bytes: &[u8]) -> Result<(u8, Vec<(usize, Vec<u8>)>), String> {
    let damaged = |what: &str| format!("{name}: damaged FAS file ({what})");
    let head = find(&bytes[..bytes.len().min(64)], b"-FILE ; Do not change it!").ok_or_else(|| damaged("header"))?;
    let version = match bytes.get(head.wrapping_sub(1)) {
        Some(b'4') => 4,
        Some(b'5') => 5,
        _ => return Err(format!("{name}: only FAS4 and FAS5 compiled files can be loaded")),
    };
    let mut pos = head + b"-FILE ; Do not change it!".len();
    let mut out = Vec::new();
    while out.len() < 2 {
        while bytes.get(pos).is_some_and(|b| b.is_ascii_whitespace()) {
            pos += 1;
        }
        let (len, p) = number(bytes, pos).ok_or_else(|| damaged("stream length"))?;
        pos = p;
        while bytes.get(pos).is_some_and(|b| b.is_ascii_whitespace()) {
            pos += 1;
        }
        let (nvars, p) = number(bytes, pos).ok_or_else(|| damaged("stream table size"))?;
        pos = p;
        if bytes.get(pos) == Some(&b' ') {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b'$') {
            return Err(damaged("stream start"));
        }
        pos += 1;
        let end = pos.checked_add(len).filter(|&e| e < bytes.len()).ok_or_else(|| damaged("stream size"))?;
        let mut code = bytes[pos..end].to_vec();
        pos = end;
        if bytes[pos] != b'$' {
            // A key: each byte is xored with two consecutive key bytes (no key when it starts at 0).
            let n = usize::from(bytes[pos]);
            let key = bytes.get(pos + 1..pos + 1 + n).filter(|k| !k.is_empty()).ok_or_else(|| damaged("key"))?;
            if key[0] != 0 {
                for (k, b) in code.iter_mut().enumerate() {
                    *b ^= key[k % n] ^ key[(k + 1) % n];
                }
            }
            pos += 1 + n;
            if bytes.get(pos) != Some(&b'$') {
                return Err(damaged("stream end"));
            }
        }
        pos += 1;
        if nvars > MAX_CONSTS {
            return Err(damaged("table size"));
        }
        out.push((nvars, code));
    }
    Ok((version, out))
}

fn number(bytes: &[u8], pos: usize) -> Option<(usize, usize)> {
    let digits = bytes.get(pos..)?.iter().take_while(|b| b.is_ascii_digit()).count();
    let n = std::str::from_utf8(&bytes[pos..pos + digits]).ok()?.parse().ok()?;
    Some((n, pos + digits))
}

/// Prefix of the symbols the loader marks as Visual LISP internals (`ads-cmd`, `kwote`, …): no
/// LISP code can spell them, so they never meet a user's symbol.
const INTERNAL: &str = "\u{1}vl:";

/// What the loader's stack holds while it fills the tables.
enum Item {
    V(Value),
    /// The function stream (the loader's argument).
    Module,
}

/// Read a FAS file: fill its tables and return its main part as a function of no arguments.
fn load_fas(name: &str, bytes: &[u8]) -> Result<Value, String> {
    let (version, mut streams) = streams(name, bytes)?;
    let (loader_size, loader) = streams.pop().unwrap_or_default();
    let (funcs_size, funcs) = streams.pop().unwrap_or_default();
    let unit = Arc::new(Unit {
        name: name.to_string(),
        modules: [Module { code: loader, consts: OnceLock::new() }, Module { code: funcs, consts: OnceLock::new() }],
    });
    let damaged = |what: String| format!("{name}: can't read the FAS loader ({what})");
    let code = &unit.modules[0].code;
    let mut tables = [vec![Value::Nil; loader_size], vec![Value::Nil; funcs_size]];
    let mut stack: Vec<Item> = Vec::new();
    let mut r = Reader { code, pc: 0 };
    if r.u8().map_err(damaged)? != 0x14 {
        return Err(damaged("no entry".into()));
    }
    r.pc += 4;
    let pop = |stack: &mut Vec<Item>| stack.pop().ok_or_else(|| damaged("stack underflow".into()));
    loop {
        let at = r.pc;
        let op = r.u8().map_err(damaged)?;
        match op {
            0x01 => stack.push(Item::V(Value::Nil)),
            0x02 => stack.push(Item::V(Value::t())),
            0x32 => stack.push(Item::V(Value::Int(i32::from(r.u8().map_err(damaged)? as i8)))),
            0x33 => stack.push(Item::V(Value::Int(r.i32().map_err(damaged)?))),
            0x5C => {
                r.u16().map_err(damaged)?;
                stack.push(Item::Module);
            }
            0x0A => {
                pop(&mut stack)?;
            }
            0x2A => {
                let (Item::V(y), Item::V(x)) = (pop(&mut stack)?, pop(&mut stack)?) else { return Err(damaged(format!("cons of a module at {at}"))) };
                stack.push(Item::V(Value::cons(x, y)));
            }
            0x39 => {
                let n = usize::from(r.u16().map_err(damaged)?);
                let items = take(&mut stack, n).ok_or_else(|| damaged(format!("list at {at}")))?;
                stack.push(Item::V(Value::list(items)));
            }
            0x55 => {
                for _ in 0..r.u16().map_err(damaged)? {
                    let n = usize::from(r.u16().map_err(damaged)?);
                    let s = r.bytes(n).map_err(damaged)?;
                    stack.push(Item::V(Value::str(&if version >= 5 { String::from_utf8_lossy(s).into_owned() } else { ansi(s) })));
                }
            }
            0x56 | 0x5B => loop {
                let s = r.zstr().map_err(damaged)?;
                if s.is_empty() {
                    break;
                }
                let s = String::from_utf8_lossy(s);
                stack.push(Item::V(Value::Sym(if op == 0x56 { Sym(Arc::from(format!("{INTERNAL}{s}").as_str())) } else { Sym::new(&s) })));
            },
            0x3B => {
                let s = r.zstr().map_err(damaged)?;
                let v = std::str::from_utf8(s).ok().and_then(|s| s.trim().parse::<f64>().ok()).ok_or_else(|| damaged(format!("real at {at}")))?;
                stack.push(Item::V(Value::Real(v)));
            }
            0x43 => {
                let (pos, n) = (usize::from(r.u16().map_err(damaged)?), usize::from(r.u16().map_err(damaged)?));
                let target = pop(&mut stack)?;
                let t = usize::from(matches!(target, Item::Module));
                let items = take(&mut stack, n).ok_or_else(|| damaged(format!("table store at {at}")))?;
                let slots = tables[t].get_mut(pos..pos + n).ok_or_else(|| damaged(format!("table index at {at}")))?;
                for (slot, v) in slots.iter_mut().zip(items) {
                    *slot = v;
                }
                stack.push(target);
            }
            0x3A => {
                let (Item::V(Value::Sym(fname)), Item::V(Value::Int(offset)), module) = (pop(&mut stack)?, pop(&mut stack)?, pop(&mut stack)?) else {
                    return Err(damaged(format!("function at {at}")));
                };
                let module = u8::from(matches!(module, Item::Module));
                let offset = u32::try_from(offset).map_err(|_| damaged(format!("function offset at {at}")))?;
                let f = Compiled { unit: unit.clone(), module, offset };
                header(&f).map_err(|e| damaged(e.msg))?;
                let fname = (!fname.name().starts_with('-')).then_some(fname);
                stack.push(Item::V(Value::Func(Arc::new(Func::compiled(fname, f)))));
            }
            0x1C => break,
            other => return Err(damaged(format!("instruction {other:#04x} at {at}"))),
        }
    }
    let [t0, t1] = tables;
    // Both set once, here: the unit's functions read them from now on.
    let _ = unit.modules[0].consts.set(t0);
    let _ = unit.modules[1].consts.set(t1);
    let main = Compiled { unit: unit.clone(), module: 0, offset: u32::try_from(r.pc).map_err(|_| damaged("size".into()))? };
    header(&main).map_err(|e| damaged(e.msg))?;
    Ok(Value::Func(Arc::new(Func::compiled(None, main))))
}

fn take(stack: &mut Vec<Item>, n: usize) -> Option<Vec<Value>> {
    let at = stack.len().checked_sub(n)?;
    stack.drain(at..).map(|i| if let Item::V(v) = i { Some(v) } else { None }).collect()
}

struct Reader<'a> {
    code: &'a [u8],
    pc: usize,
}

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.code.get(self.pc..self.pc + n).ok_or_else(|| format!("code ends at {}", self.pc))?;
        self.pc += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn i32(&mut self) -> Result<i32, String> {
        let b = self.bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// A 16-bit operand of a running instruction.
    fn w(&mut self) -> Result<u16, LispError> {
        self.u16().map_err(LispError::new)
    }
    fn zstr(&mut self) -> Result<&[u8], String> {
        let n = self.code.get(self.pc..).and_then(|r| r.iter().position(|&b| b == 0)).ok_or_else(|| format!("unterminated name at {}", self.pc))?;
        let s = &self.code[self.pc..self.pc + n];
        self.pc += n + 1;
        Ok(s)
    }
}

/// A compiled function's entry: its slots (arguments first) and how many arguments it takes.
struct Header {
    slots: usize,
    min: usize,
    max: usize,
}

fn header(f: &Compiled) -> Result<Header, LispError> {
    let code = &f.unit.modules[usize::from(f.module)].code;
    let at = f.offset as usize;
    match code.get(at..at + 5) {
        Some([0x14, lo, min, max, hi]) => Ok(Header { slots: (usize::from(hi & 0xFE) << 7) | usize::from(*lo), min: usize::from(*min), max: usize::from(*max) }),
        _ => Err(LispError::new(format!("{}: no compiled function at {at}", f.unit.name))),
    }
}

/// A running compiled function: its place in the code, operand stack, slots and the dynamic
/// bindings it made (restored on return or when an error unwinds through it).
pub struct Run {
    f: Compiled,
    pc: usize,
    stack: Vec<Value>,
    slots: Vec<Value>,
    binds: Vec<(Sym, Option<Value>)>,
    /// The value the machine hands back is a call's result to push.
    want: bool,
}

impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}+{}", self.f, self.pc)
    }
}

/// What a slice of a compiled function asks of the machine.
pub enum Step {
    /// Call `f` with `args`; its value goes back to the function.
    Call(Value, Vec<Value>),
    /// The function returned.
    Return(Value),
    /// Out of instructions for this slice.
    Yield,
}

/// Start `f` with `args`.
pub fn enter(f: &Compiled, args: Vec<Value>) -> Result<Run, LispError> {
    let h = header(f)?;
    if args.len() < h.min {
        return Err(LispError::new("too few arguments"));
    }
    if args.len() > h.max {
        return Err(LispError::new("too many arguments"));
    }
    let mut slots = args;
    slots.resize(h.slots.max(slots.len()), Value::Nil);
    Ok(Run { f: f.clone(), pc: f.offset as usize + 5, stack: Vec::new(), slots, binds: Vec::new(), want: false })
}

impl Run {
    /// The machine's value: a call's result when one was asked for.
    pub fn resume(&mut self, v: Value) {
        if std::mem::take(&mut self.want) {
            self.stack.push(v);
        }
    }

    /// Bindings still in place, to restore.
    pub fn take_binds(&mut self) -> Vec<(Sym, Option<Value>)> {
        std::mem::take(&mut self.binds)
    }

    fn pop(&mut self) -> Result<Value, LispError> {
        self.stack.pop().ok_or_else(|| self.broken("operand stack underflow"))
    }

    fn broken(&self, what: &str) -> LispError {
        LispError::new(format!("{}: compiled code at {} can't run ({what})", self.f.unit.name, self.pc))
    }

    fn bind(&mut self, ctx: &mut Ctx<'_>, s: Sym, v: Value) {
        self.binds.push((s.clone(), ctx.env.globals.get(&s).cloned()));
        ctx.env.set(&s, v);
    }

    /// Run instructions until a call, the return or the end of the slice.
    pub fn step(&mut self, ctx: &mut Ctx<'_>) -> Result<Step, LispError> {
        let unit = self.f.unit.clone();
        let module = &unit.modules[usize::from(self.f.module)];
        let consts = module.consts.get().map(Vec::as_slice).unwrap_or_default();
        let code = module.code.as_slice();
        for _ in 0..SLICE {
            if self.stack.len() > MAX_OPERANDS {
                return Err(LispError::new("internal stack limit reached"));
            }
            let at = self.pc;
            let mut r = Reader { code, pc: at };
            let op = r.u8().map_err(|e| self.broken(&e))?;
            let constant = |i: u16| consts.get(usize::from(i)).cloned().ok_or_else(|| LispError::new(format!("{}: constant {i} out of range at {at}", unit.name)));
            let symbol = |i: u16| match consts.get(usize::from(i)) {
                Some(Value::Sym(s)) => Ok(s.clone()),
                _ => Err(LispError::new(format!("{}: constant {i} at {at} is not a symbol", unit.name))),
            };
            let jump = |r: &mut Reader<'_>| -> Result<usize, LispError> {
                let d = r.i32().map_err(|e| LispError::new(format!("{}: {e}", unit.name)))?;
                r.pc.checked_add_signed(d as isize).filter(|&t| t < code.len()).ok_or_else(|| LispError::new(format!("{}: jump out of the code at {at}", unit.name)))
            };
            match op {
                0x01 => self.stack.push(Value::Nil),
                0x02 => self.stack.push(Value::t()),
                0x03 => {
                    let s = symbol(r.w()?)?;
                    self.stack.push(eval::lookup(ctx.env, &s));
                }
                0x06 => {
                    let s = symbol(r.w()?)?;
                    let v = self.pop()?;
                    ctx.env.set(&s, v);
                }
                0x09 => {
                    let v = constant(r.w()?)?;
                    self.stack.push(v);
                }
                0x0A => {
                    self.pop()?;
                }
                0x0B => {
                    let v = self.stack.last().cloned().ok_or_else(|| self.broken("operand stack underflow"))?;
                    self.stack.push(v);
                }
                0x16 => {
                    let v = self.pop()?;
                    self.pc = r.pc;
                    return Ok(Step::Return(v));
                }
                // Bind symbols to values (pairs pushed symbol first) for the rest of the call.
                0x18 => {
                    let n = usize::from(r.w()? >> 1);
                    let at_ = self.stack.len().checked_sub(2 * n).ok_or_else(|| self.broken("operand stack underflow"))?;
                    let pairs: Vec<Value> = self.stack.drain(at_..).collect();
                    for pair in pairs.chunks(2) {
                        let Value::Sym(s) = &pair[0] else { return Err(self.broken("binding a non-symbol")) };
                        self.bind(ctx, s.clone(), pair[1].clone());
                    }
                }
                // Undo the last bindings.
                0x19 => {
                    let n = usize::from(r.w()?);
                    let at_ = self.binds.len().checked_sub(n).ok_or_else(|| self.broken("unbinding more than was bound"))?;
                    let undo: Vec<_> = self.binds.drain(at_..).collect();
                    restore(ctx, undo);
                }
                0x20 => {}
                0x23 => {
                    let v = self.pop()?;
                    self.stack.push(Value::bool(v.is_nil()));
                }
                0x28 | 0x29 => {
                    let v = self.pop()?;
                    if !v.is_list() {
                        return Err(LispError::bad_arg("consp", &v));
                    }
                    self.stack.push(if op == 0x28 { v.car() } else { v.cdr() });
                }
                0x2A => {
                    let y = self.pop()?;
                    let x = self.pop()?;
                    self.stack.push(Value::cons(x, y));
                }
                0x32 => {
                    let b = r.u8().map_err(|e| self.broken(&e))?;
                    self.stack.push(Value::Int(i32::from(b as i8)));
                }
                0x33 => {
                    let n = r.i32().map_err(|e| self.broken(&e))?;
                    self.stack.push(Value::Int(n));
                }
                0x35 | 0x51 => {
                    let argc = usize::from(r.u8().map_err(|e| self.broken(&e))?);
                    let s = symbol(r.w()?)?;
                    r.pc += if op == 0x51 { 2 } else { 1 };
                    let at_ = self.stack.len().checked_sub(argc).ok_or_else(|| self.broken("operand stack underflow"))?;
                    let args: Vec<Value> = self.stack.drain(at_..).collect();
                    self.pc = r.pc;
                    if let Some(internal) = s.name().strip_prefix(INTERNAL) {
                        match self.internal(ctx, internal, args)? {
                            Some(step) => {
                                self.want = true;
                                return Ok(step);
                            }
                            None => continue,
                        }
                    }
                    let f = eval::lookup(ctx.env, &s);
                    if f.is_nil() {
                        return Err(LispError::new(format!("no function definition: {}", s.name())));
                    }
                    self.want = true;
                    return Ok(Step::Call(f, args));
                }
                // `(> n 0)`, which `repeat` tests its count with.
                0x4B => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.stack.push(super::builtins::gt(&[a, b])?);
                }
                0x50 => {
                    let v = self.pop()?;
                    self.stack.push(super::builtins::one_minus(&[v])?);
                }
                0x57 => {
                    r.pc = jump(&mut r)?;
                }
                0x5C => {
                    let i = usize::from(r.w()?);
                    let v = self.slots.get(i).cloned().ok_or_else(|| self.broken("slot out of range"))?;
                    self.stack.push(v);
                }
                0x5D | 0x5E => {
                    let i = usize::from(r.w()?);
                    let v = if op == 0x5D { self.pop()? } else { Value::Nil };
                    if i >= self.slots.len() {
                        return Err(self.broken("slot out of range"));
                    }
                    self.slots[i] = v;
                }
                // Pop, jump when nil (`if`, `while`, `repeat`).
                0x67 => {
                    let to = jump(&mut r)?;
                    if self.pop()?.is_nil() {
                        r.pc = to;
                    }
                }
                // Jump keeping the value when it is not nil (`cond`, `or`); else drop it.
                0x68 | 0x6A => {
                    let to = jump(&mut r)?;
                    let nil = self.stack.last().ok_or_else(|| self.broken("operand stack underflow"))?.is_nil();
                    if nil == (op == 0x6A) {
                        r.pc = to;
                    } else {
                        self.pop()?;
                    }
                }
                other => return Err(self.broken(&format!("instruction {other:#04x} not supported"))),
            }
            self.pc = r.pc;
        }
        Ok(Step::Yield)
    }

    /// Visual LISP's internal functions the compiler calls: `None` when done in place.
    fn internal(&mut self, ctx: &mut Ctx<'_>, name: &str, args: Vec<Value>) -> Result<Option<Step>, LispError> {
        let value = match name {
            // `(defun f (… / locals))`: the locals are bound to nil for the call.
            "_al-bind-alist" => {
                for s in args.first().map(Value::to_vec).unwrap_or_default() {
                    let Value::Sym(s) = s else { return Err(LispError::bad_arg("symbolp", &s)) };
                    self.bind(ctx, s, Value::Nil);
                }
                Value::Nil
            }
            // `(function f)`, `'f` of a compiled lambda.
            "kwote" => args.into_iter().next().unwrap_or_default(),
            // Marks a `c:` function as a command: commands are found by their `C:` name already.
            "vl-ACAD-defun" => args.into_iter().next().unwrap_or_default(),
            // `(command a b …)` compiles to one call per argument.
            "ads-cmd" => return Ok(Some(Step::Call(eval::lookup(ctx.env, &Sym::new("COMMAND")), args))),
            other => return Err(LispError::new(format!("{}: Visual LISP internal function {other} is not supported", self.f.unit.name))),
        };
        self.stack.push(value);
        Ok(None)
    }
}

fn restore(ctx: &mut Ctx<'_>, saved: Vec<(Sym, Option<Value>)>) {
    for (s, v) in saved.into_iter().rev() {
        match v {
            Some(v) => {
                ctx.env.globals.insert(s, v);
            }
            None => {
                ctx.env.globals.remove(&s);
            }
        }
    }
}
