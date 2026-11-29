//! x86-64 code for a block prefix: the AArch64 compiler's plan (jit.rs) for prefixes, chains,
//! RAM guards and a runner's stops. Normally System V; R7A optionally uses
//! the native Windows x64 ABI at entry and every helper boundary. Not op for op: a guest register
//! is read and written in the Cpu at each use (jit.rs keeps them in host registers within a
//! block, its `RegCache`), and `Un`, `Div`, the pair loads and stores, `sti` / `cli` and the
//! byte reversals, which jit.rs has code for, go through the interpreter's executor here.
//!
//! Register plan (callee-saved, so helpers may be called freely):
//!   rbx = &Cpu, rbp = &Ctx, r12 = RAM host base, r13 = XIP host base, r14d = instructions done
//!   in this call before the current block, r15 = code flags. Too few callee-saved registers
//!   for the rest: the limit and the two values kept across a helper call within one
//!   instruction live in the frame, [rsp], [rsp + 8], [rsp + 16]. Scratch: eax / ecx / edx /
//!   esi (the AArch64 code's w0 / w1 / w2 / w3), r10 / r11. Every block has the same frame, so a
//!   chained body runs in the frame of the function Rust called.
//!
//! Floats: add / sub / mul / div / compares in SSE, which gives what Rust's f32 gives on this
//! host (the interpreter); conversions to integers saturate as Rust's `as` does (cvttss2si alone
//! gives 0x8000_0000 for NaN and out of range); min / max through the interpreter's executor.

use super::{h_pair, h_ram_ok, h_read, h_write, insns, off_hold, off_pc, off_probe, off_reg, off_rets, off_sp, off_stop_io, off_stop_pc, off_stop_rest, op_helper, JitMem, Kept, RamGuard, ITAB_BITS, OFF_BRK, OFF_PRED, OFF_SLOT, OFF_VER};
use crate::jit_x64::{m, mx, Alu, Asm, Cc, Fop, Label, Mem, Reg, Sh, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP, R10, R11, R12, R13, R14, R15, R8, R9};
use crate::{Base, Bus, Cond, Fast, Op, RmwOp};

const CPU: Reg = RBX;
const CTX: Reg = RBP;
const RAM: Reg = R12;
const XIP: Reg = R13;
const DONE: Reg = R14;
const FLAGS: Reg = R15;
// All chained bodies share one ABI and frame. Win64 reserves 32 bytes
// of outgoing shadow space and 8 bytes for the fifth helper argument.
// The original four locals follow; none overlaps a callee-owned slot.
use super::WIN64_JIT_ABI;
const LOCAL_BASE: i32 = if WIN64_JIT_ABI { 40 } else { 0 };
const LIMIT: i32 = LOCAL_BASE;
const KEEP: i32 = LOCAL_BASE + 8;
const KEEP2: i32 = LOCAL_BASE + 16;
/// a probe copy's stop: the index of the instruction at the stop pc (`emit_ops`)
const STOPI: i32 = LOCAL_BASE + 24;
const FRAME: u8 = if WIN64_JIT_ABI { 72 } else { 40 };
const SAVED_BYTES: i32 = if WIN64_JIT_ABI { 64 } else { 48 };
// Stack at entry: return address, four home slots, arg5, arg6.
// Offsets from the current aligned rsp after eight pushes and allocation.
const WIN_ARG5: i32 = FRAME as i32 + SAVED_BYTES + 40;
const WIN_ARG6: i32 = WIN_ARG5 + 8;
const _: () = assert!(FRAME as i32 >= STOPI + 4 && FRAME % 16 == 8);

// R6A: static per-span mapping into four volatile host GPRs. The allowlist
// below is deliberately restricted to emitters that do not touch these
// registers except on explicitly instrumented slow helper paths.
#[cfg(feature = "x64-register-cache")]
const CACHE_HOSTS: [Reg; 4] = [R8, R9, RDI, R10];

#[cfg(feature = "x64-register-cache")]
#[derive(Clone, Copy, Default)]
struct CacheUse {
    accesses: u16,
    first_read: bool,
    written: bool,
}
#[cfg(feature = "x64-register-cache")]
impl CacheUse {
    fn touch(&mut self, write: bool) {
        if self.accesses == 0 { self.first_read = !write; }
        self.accesses += 1;
        self.written |= write;
    }
    fn score(self) -> u16 {
        self.accesses - u16::from(self.first_read) - u16::from(self.written)
    }
}
#[cfg(feature = "x64-register-cache")]
#[derive(Clone, Copy)]
struct CacheSlot {
    guest: u8,
    valid: bool,
    dirty: bool,
}

// Count the actual ld_reg/st_reg accesses in emission order, including
// alias-sensitive pre/post updates. Return false for any non-allowlisted
// op; it is a full cache barrier. No cache through a branch, swapped pair,
// predication, arbitrary helper, or a probe copy.
#[cfg(feature = "x64-register-cache")]
fn cache_accesses(f: Fast, uses: &mut [CacheUse; 16]) -> bool {
    let mut touch = |r: u8, write: bool| uses[(r & 15) as usize].touch(write);
    match f {
        Fast::Nop | Fast::SpAdd { .. } => {}
        Fast::MovI { d, .. } | Fast::RFromSp { d, .. } => touch(d, true),
        Fast::Mov { d, s } | Fast::AddRI { d, s, .. }
        | Fast::ShlI { d, s, .. } | Fast::SarI { d, s, .. }
        | Fast::Ext { d, s, .. } | Fast::BitExt { d, s, .. } => {
            touch(s, false); touch(d, true);
        }
        Fast::Alu3 { d, a, b, .. } | Fast::MinMax { d, a, b, .. } => {
            touch(a, false); touch(b, false); touch(d, true);
        }
        Fast::Alu3I { d, a, .. } => { touch(a, false); touch(d, true); }
        Fast::Alu2 { d, b, .. } => { touch(d, false); touch(b, false); touch(d, true); }
        Fast::Alu2I { d, .. } => { touch(d, false); touch(d, true); }
        Fast::A4 { d, s, rk, rv, .. } => {
            if rk != 1 { touch(rv as u8, false); }
            touch(s, false); touch(d, true);
        }
        Fast::FOp { d, a, b, op } if matches!(op, 0..=3 | 0x1f | 0x5f | 0x8f | 0x9f) => {
            touch(a, false);
            if op <= 3 { touch(b, false); }
            touch(d, true);
        }
        Fast::Mov2 { dh, dl, sh, sl } => {
            touch(sh, false); touch(sl, false); touch(dh, true); touch(dl, true);
        }
        Fast::Mov2I { dh, dl, .. } => { touch(dl, true); touch(dh, true); }
        Fast::BitIns { d, s, .. } => { touch(s, false); touch(d, false); touch(d, true); }
        Fast::Ld { d, b, .. } => {
            if let Base::Reg(r) = b { touch(r, false); }
            touch(d, true);
        }
        Fast::St { s, b, .. } => {
            if let Base::Reg(r) = b { touch(r, false); }
            touch(s, false);
        }
        Fast::LdW { d, b, .. } | Fast::LdBu { d, b, .. } => {
            touch(b, false); touch(d, true);
        }
        Fast::LdWSp { d, .. } => touch(d, true),
        Fast::StW { s, b, .. } => { touch(b, false); touch(s, false); }
        Fast::StWSp { s, .. } => touch(s, false),
        Fast::LdIdx { d, b, i, .. } => { touch(b, false); touch(i, false); touch(d, true); }
        Fast::StIdx { s, b, i, .. } => { touch(b, false); touch(i, false); touch(s, false); }
        Fast::LdPost { d, b, .. } => {
            touch(b, false); touch(d, true); touch(b, false); touch(b, true);
        }
        Fast::StPost { s, b, .. } => {
            touch(b, false); touch(s, false); touch(b, false); touch(b, true);
        }
        Fast::LdPre { d, b, i, .. } => {
            touch(b, false); if i < 16 { touch(i, false); }
            touch(b, true); touch(d, true);
        }
        Fast::StPre { s, b, i, .. } => {
            touch(b, false); if i < 16 { touch(i, false); }
            touch(b, true); touch(s, false);
        }
        Fast::LdPostR { d, b, i, .. } => {
            touch(i, false); touch(b, false); touch(d, true); touch(b, false); touch(b, true);
        }
        Fast::StPostR { s, b, i, .. } => {
            touch(b, false); touch(s, false); touch(b, false); touch(i, false); touch(b, true);
        }
        _ => return false,
    }
    true
}
#[cfg(feature = "x64-register-cache")]
fn cache_plan(uses: [CacheUse; 16]) -> [Option<CacheSlot>; 4] {
    let mut regs: [usize; 16] = std::array::from_fn(|i| i);
    // Favor predicted eliminated memory accesses, writes, then low register
    // number. No allocation, no run-time profiling, deterministic ties.
    regs.sort_unstable_by_key(|&r| std::cmp::Reverse((uses[r].score(), uses[r].written, 15-r)));
    std::array::from_fn(|i| {
        let r = regs[i];
        (uses[r].score() > 0).then_some(CacheSlot { guest: r as u8, valid: false, dirty: false })
    })
}

#[cfg(all(test, feature = "x64-register-cache"))]
#[test]
fn cache_plan_selects_reused_registers_and_rejects_helpers() {
    let mut uses = [CacheUse::default(); 16];
    for f in [
        Fast::MovI { d: 3, v: 42 },
        Fast::Alu2I { d: 3, v: 1, op: Op::Add },
        Fast::StW { s: 3, b: 8, off: 0 },
        Fast::LdW { d: 3, b: 8, off: 4 },
        Fast::Mov { d: 7, s: 3 },
    ] {
        assert!(cache_accesses(f, &mut uses));
    }
    assert_eq!(uses[3].score(), 5);
    assert_eq!(uses[8].score(), 1);
    let p = cache_plan(uses);
    assert_eq!(p[0].unwrap().guest, 3);
    assert_eq!(p[1].unwrap().guest, 8);
    assert!(p[2].is_none());
    assert!(!cache_accesses(Fast::Raw { route: 21, raw: 0xe1d0 }, &mut uses));
    assert!(!cache_accesses(Fast::LdPair { p: 0, b: Base::Reg(8), off: 0 }, &mut uses));
    assert!(!cache_accesses(Fast::Goto { target: 32 }, &mut uses));
}

struct Gen<'a> {
    #[cfg(feature = "x64-register-cache")]
    cache: [Option<CacheSlot>; 4],
    a: Asm,
    mem: &'a JitMem,
    exit: Label,
    h_read: u64,
    h_write: u64,
    h_pair: u64,
    /// `Jit::itab`'s address
    itab: u64,
    kept: &'a mut Kept,
    /// the runner's stop checks are compiled (`Jit::stops`)
    stops: bool,
    /// emitting a probe copy (`emit_ops`): the block's instructions
    probe_copy: Option<u32>,
    #[cfg(feature = "detail-profile")]
    traffic: crate::detail_profile::Traffic,
}

fn icond(c: Cond) -> Cc {
    match c {
        Cond::Eq => Cc::E,
        Cond::Ne => Cc::Ne,
        Cond::LtU => Cc::B,
        Cond::GtU => Cc::A,
        Cond::LeU => Cc::Be,
        Cond::GeU => Cc::Ae,
        Cond::LtS => Cc::L,
        Cond::GtS => Cc::G,
        Cond::LeS => Cc::Le,
        Cond::GeS => Cc::Ge,
        _ => unreachable!("a float condition"),
    }
}

impl Gen<'_> {
    // Emit physical memory accesses (including slow-path repair), rather
    // than counting the guest-level accesses satisfied from host registers.
    #[cfg(feature = "x64-register-cache")]
    fn cache_index(&self, r: u8) -> Option<usize> {
        self.cache.iter().position(|s| s.is_some_and(|s| s.guest == r & 15))
    }
    #[cfg(feature = "x64-register-cache")]
    fn cache_writeback(&mut self) {
        // Do not change the compile-time mapping or dirty bits: this may be
        // emitted into only one side of a conditional slow path or early exit.
        for (i, slot) in self.cache.into_iter().enumerate() {
            if let Some(s) = slot.filter(|s| s.dirty) {
                debug_assert!(s.valid);
                self.a.st(m(CPU, off_reg(s.guest) as i32), CACHE_HOSTS[i]);
                #[cfg(feature = "detail-profile")]
                { self.traffic.stores[s.guest as usize] += 1; }
            }
        }
    }
    #[cfg(feature = "x64-register-cache")]
    fn cache_reload(&mut self) {
        // After a slow call, only live cached registers must be restored.
        // Leave RAX (the helper's return value) and all original scratch alone.
        for (i, slot) in self.cache.into_iter().enumerate() {
            if let Some(s) = slot.filter(|s| s.valid) {
                self.a.ld(CACHE_HOSTS[i], m(CPU, off_reg(s.guest) as i32));
                #[cfg(feature = "detail-profile")]
                { self.traffic.loads[s.guest as usize] += 1; }
            }
        }
    }
    #[cfg(feature = "x64-register-cache")]
    fn cache_finish(&mut self) {
        self.cache_writeback();
        self.cache = [None; 4];
    }
    // R6B: use a cached guest operand in its assigned host register
    // instead of round-tripping it through the traditional scratch pair.
    // These routines are called only from allowlisted straight-line
    // emission. They do not change the R6A span or writeback contract.
    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_read(&mut self, r: u8, scratch: Reg) -> Reg {
        if let Some(i) = self.cache_index(r) {
            let host = CACHE_HOSTS[i];
            let slot = self.cache[i].as_mut().unwrap();
            if !slot.valid {
                self.a.ld(host, m(CPU, off_reg(r) as i32));
                slot.valid = true;
                #[cfg(feature = "detail-profile")]
                { self.traffic.loads[(r & 15) as usize] += 1; }
            }
            host
        } else {
            self.ld_reg(scratch, r);
            scratch
        }
    }

    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_target(&self, d: u8) -> Reg {
        self.cache_index(d).map_or(RDX, |i| CACHE_HOSTS[i])
    }

    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_write(&mut self, d: u8, src: Reg) {
        if let Some(i) = self.cache_index(d) {
            let host = CACHE_HOSTS[i];
            if host != src { self.a.mov_rr(host, src); }
            let slot = self.cache[i].as_mut().unwrap();
            slot.valid = true;
            slot.dirty = true;
        } else {
            self.a.st(m(CPU, off_reg(d) as i32), src);
            #[cfg(feature = "detail-profile")]
            { self.traffic.stores[(d & 15) as usize] += 1; }
        }
    }

    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_mov(&mut self, d: u8, s: u8) -> bool {
        if self.cache_index(d).is_none() && self.cache_index(s).is_none() {
            return false;
        }
        let src = self.direct_read(s, RAX);
        self.direct_write(d, src);
        true
    }

    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_binary(&mut self, d: u8, a: u8, b: u8, op: Op) -> bool {
        // Leave variable shifts on the original scratch-register emitter.
        if matches!(op, Op::Shl | Op::Shr | Op::Sar)
            || (self.cache_index(d).is_none() && self.cache_index(a).is_none()
                && self.cache_index(b).is_none()) {
            return false;
        }
        // Read BOTH sources before modifying the destination; all register
        // aliases, including d == b in a noncommutative op, are permitted.
        let mut lhs = self.direct_read(a, RAX);
        let mut rhs = self.direct_read(b, RCX);
        let target = self.direct_target(d);
        let op = if matches!(op, Op::RSub) {
            std::mem::swap(&mut lhs, &mut rhs);
            Op::Sub
        } else { op };
        if matches!(op, Op::AndNot) {
            // Complement a temporary, never the cached source.
            self.a.mov_rr(R11, rhs);
            self.a.not(R11);
            rhs = R11;
        }
        if target == rhs && target != lhs {
            if matches!(op, Op::Add | Op::Or | Op::Xor | Op::And | Op::Mul) {
                std::mem::swap(&mut lhs, &mut rhs);
            } else {
                // target is a cache register here, not the scratch RDX.
                debug_assert!(target != RDX);
                self.a.mov_rr(RDX, rhs);
                rhs = RDX;
            }
        }
        if target != lhs { self.a.mov_rr(target, lhs); }
        match op {
            Op::Add => self.a.alu_rr(Alu::Add, target, rhs),
            Op::Sub => self.a.alu_rr(Alu::Sub, target, rhs),
            Op::Or => self.a.alu_rr(Alu::Or, target, rhs),
            Op::Xor => self.a.alu_rr(Alu::Xor, target, rhs),
            Op::And | Op::AndNot => self.a.alu_rr(Alu::And, target, rhs),
            Op::Mul => self.a.imul(target, rhs),
            _ => unreachable!(),
        }
        self.direct_write(d, target);
        true
    }

    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_imm(&mut self, d: u8, a: u8, v: u32, op: Op) -> bool {
        if self.cache_index(d).is_none() && self.cache_index(a).is_none() {
            return false;
        }
        let lhs = self.direct_read(a, RAX);
        let target = self.direct_target(d);
        if target != lhs { self.a.mov_rr(target, lhs); }
        match op {
            Op::Add => self.add_imm(target, v),
            Op::Sub => self.a.alu_ri(Alu::Sub, target, v),
            Op::RSub => {
                self.a.neg(target);
                self.add_imm(target, v);
            }
            Op::Or => self.a.alu_ri(Alu::Or, target, v),
            Op::Xor => self.a.alu_ri(Alu::Xor, target, v),
            Op::And => self.a.alu_ri(Alu::And, target, v),
            Op::AndNot => self.a.alu_ri(Alu::And, target, !v),
            Op::Mul => {
                self.a.mov_ri(RCX, v);
                self.a.imul(target, RCX);
            }
            Op::Shl | Op::Shr | Op::Sar => {
                // The general guest ALU uses the low eight count bits,
                // unlike the specialized ShlI/SarI forms (masked to 31).
                let n = v & 0xff;
                if n >= 32 && !matches!(op, Op::Sar) {
                    self.a.mov_ri(target, 0);
                } else if n != 0 {
                    self.a.sh_i(match op {
                        Op::Shl => Sh::Shl, Op::Shr => Sh::Shr, _ => Sh::Sar,
                    }, target, n.min(31) as u8);
                }
            }
        }
        self.direct_write(d, target);
        true
    }

    #[cfg(feature = "x64-direct-cache-alu")]
    fn direct_emit(&mut self, fast: Fast) -> bool {
        // Empty mapping at every helper, branch, probe and pair barrier.
        // Do not change any uncached emitter or guest-flag semantics.
        match fast {
            Fast::Mov { d, s } => self.direct_mov(d, s),
            Fast::AddRI { d, s, v } => self.direct_imm(d, s, v, Op::Add),
            Fast::ShlI { d, s, n } => self.direct_imm(d, s, (n & 31) as u32, Op::Shl),
            Fast::SarI { d, s, n } => self.direct_imm(d, s, (n & 31) as u32, Op::Sar),
            Fast::Alu3 { d, a, b, op } => self.direct_binary(d, a, b, op),
            Fast::Alu2 { d, b, op } => self.direct_binary(d, d, b, op),
            Fast::Alu3I { d, a, v, op } => self.direct_imm(d, a, v, op),
            Fast::Alu2I { d, v, op } => self.direct_imm(d, d, v, op),
            Fast::A4 { d, s, op, rk: 0, rv } => self.direct_binary(d, s, rv as u8, op),
            Fast::A4 { d, s, op, rk: 1, rv } => self.direct_imm(d, s, rv, op),
            _ => false,
        }
    }

    fn ld_reg(&mut self, d: Reg, r: u8) {
        #[cfg(feature = "x64-register-cache")]
        if let Some(i) = self.cache_index(r) {
            let slot = self.cache[i].as_mut().unwrap();
            let host = CACHE_HOSTS[i];
            debug_assert!(!CACHE_HOSTS.contains(&d));
            if !slot.valid {
                self.a.ld(host, m(CPU, off_reg(r) as i32));
                slot.valid = true;
                #[cfg(feature = "detail-profile")]
                { self.traffic.loads[(r & 15) as usize] += 1; }
            }
            self.a.mov_rr(d, host);
            return;
        }
        #[cfg(feature = "detail-profile")]
        { self.traffic.loads[(r & 15) as usize] += 1; }
        self.a.ld(d, m(CPU, off_reg(r) as i32));
    }
    fn st_reg(&mut self, s: Reg, r: u8) {
        #[cfg(feature = "x64-register-cache")]
        if let Some(i) = self.cache_index(r) {
            debug_assert!(!CACHE_HOSTS.contains(&s));
            let slot = self.cache[i].as_mut().unwrap();
            self.a.mov_rr(CACHE_HOSTS[i], s);
            slot.valid = true;
            slot.dirty = true;
            return;
        }
        #[cfg(feature = "detail-profile")]
        { self.traffic.stores[(r & 15) as usize] += 1; }
        self.a.st(m(CPU, off_reg(r) as i32), s);
    }
    fn st_reg_imm(&mut self, r: u8, v: u32) {
        #[cfg(feature = "x64-register-cache")]
        if let Some(i) = self.cache_index(r) {
            let slot = self.cache[i].as_mut().unwrap();
            self.a.mov_ri(CACHE_HOSTS[i], v);
            slot.valid = true;
            slot.dirty = true;
            return;
        }
        #[cfg(feature = "detail-profile")]
        {
            self.traffic.stores[(r & 15) as usize] += 1;
            self.traffic.immediate_stores += 1;
        }
        self.a.st_imm(m(CPU, off_reg(r) as i32), v);
    }
    fn ld_sp(&mut self, d: Reg) {
        self.a.ld(d, m(CPU, off_sp() as i32));
    }
    fn st_sp(&mut self, s: Reg) {
        self.a.st(m(CPU, off_sp() as i32), s);
    }
    /// r += imm (any 32-bit immediate)
    fn add_imm(&mut self, r: Reg, imm: u32) {
        if imm != 0 {
            self.a.alu_ri(Alu::Add, r, imm);
        }
    }
    /// eax = op(eax, ecx) (ecx and edx may be clobbered)
    fn alu(&mut self, op: Op) {
        let a = &mut self.a;
        match op {
            Op::Add => a.alu_rr(Alu::Add, RAX, RCX),
            Op::Sub => a.alu_rr(Alu::Sub, RAX, RCX),
            Op::RSub => {
                a.alu_rr(Alu::Sub, RCX, RAX);
                a.mov_rr(RAX, RCX);
            }
            Op::And => a.alu_rr(Alu::And, RAX, RCX),
            Op::AndNot => {
                a.not(RCX);
                a.alu_rr(Alu::And, RAX, RCX);
            }
            Op::Or => a.alu_rr(Alu::Or, RAX, RCX),
            Op::Xor => a.alu_rr(Alu::Xor, RAX, RCX),
            Op::Mul => a.imul(RAX, RCX),
            // the count is ecx's low 8 bits, and 32 and up shift everything out (`shift32`); x86
            // takes a 32-bit count mod 32, so a larger count gives 0, or for >>> shifts by 31
            // (edx clobbered)
            Op::Shl | Op::Shr => {
                a.alu_ri(Alu::And, RCX, 0xff);
                a.sh_cl(if matches!(op, Op::Shl) { Sh::Shl } else { Sh::Shr }, RAX);
                a.alu_rr(Alu::Xor, RDX, RDX);
                a.alu_ri(Alu::Cmp, RCX, 31);
                a.cmov(Cc::A, RAX, RDX);
            }
            Op::Sar => {
                a.alu_ri(Alu::And, RCX, 0xff);
                a.mov_ri(RDX, 31);
                a.alu_ri(Alu::Cmp, RCX, 31);
                a.cmov(Cc::A, RCX, RDX);
                a.sh_cl(Sh::Sar, RAX);
            }
        }
    }
    /// ecx = an A4/BitBr right-hand side: rk 0 register, 1 immediate, 2 `1 << reg` (edx clobbered)
    fn rhs(&mut self, rk: u8, rv: u32) {
        match rk {
            0 => self.ld_reg(RCX, rv as u8),
            1 => self.a.mov_ri(RCX, rv),
            _ => {
                self.ld_reg(RCX, rv as u8);
                self.a.mov_ri(RDX, 1);
                self.a.sh_cl(Sh::Shl, RDX);
                self.a.mov_rr(RCX, RDX);
            }
        }
    }
    fn call(&mut self, f: u64, argc: u8) {
        #[cfg(feature = "detail-profile")]
        { self.traffic.helper_sites += 1; }
        // Emitters prepare the existing logical argument registers:
        // rdi, rsi, rdx, rcx, r8. Move in reverse order to avoid overwriting
        // live arguments. h_write's width is the sole fifth argument.
        // Cache slow paths already write back BEFORE argument setup and
        // reload AFTER the call. R8/R9 remain volatile under both ABIs.
        if WIN64_JIT_ABI {
            debug_assert!((1..=5).contains(&argc));
            if argc >= 5 { self.a.st(m(RSP, 32), R8); }
            if argc >= 4 { self.a.mov_rr64(R9, RCX); }
            if argc >= 3 { self.a.mov_rr64(R8, RDX); }
            if argc >= 2 { self.a.mov_rr64(RDX, RSI); }
            self.a.mov_rr64(RCX, RDI);
        }
        self.a.mov_ri64(R11, f);
        self.a.call_r(R11);
    }
    /// eax = DONE + count, then leave
    fn leave(&mut self, count: u32) {
        self.a.lea(RAX, m(DONE, count as i32));
        self.a.jmp(self.exit);
    }
    /// Leave with pc = imm, `count` instructions of this block done.
    fn exit_imm(&mut self, pc: u32, count: u32) {
        self.a.st_imm(m(CPU, off_pc() as i32), pc);
        self.leave(count);
    }
    /// Continue at pc = eax, a computed target: straight into its compiled body when the table
    /// holds one for that pc, else back to Rust.
    fn ind(&mut self, count: u32) {
        self.ind_brk(count, false);
    }
    /// `ind` after an instruction that may have used the bus (`brk`): first leave if the next
    /// tick is due (or a code word was written), as `check_brk` does.
    fn ind_brk(&mut self, count: u32, brk: bool) {
        let back = self.a.label();
        self.add_imm(DONE, count);
        if brk {
            self.a.cmp_m_i8(m(CTX, OFF_BRK as i32), 0);
            self.a.jcc(Cc::Ne, back);
        }
        // the entry's byte offset: ((pc >> 1) & mask) * 16
        self.a.mov_rr(RCX, RAX);
        self.a.sh_i(Sh::Shr, RCX, 1);
        self.a.alu_ri(Alu::And, RCX, (1 << ITAB_BITS) - 1);
        self.a.sh_i(Sh::Shl, RCX, 4);
        self.a.mov_ri64(R10, self.itab);
        self.a.cmp_rm(RAX, mx(R10, RCX));
        self.a.jcc(Cc::Ne, back);
        self.a.ld64(R11, Mem { base: R10, index: Some((RCX, 1)), disp: 8 });
        self.a.jmp_r(R11);
        self.a.bind(back);
        self.a.st(m(CPU, off_pc() as i32), RAX);
        self.a.mov_rr(RAX, DONE);
        self.a.jmp(self.exit);
    }
    /// Continue at a fixed pc: straight into its compiled body when the slot holds one,
    /// else back to Rust, which fills the slot once that block is compiled.
    fn chain(&mut self, pc: u32, count: u32) {
        let slot = self.kept.slot();
        let back = self.a.label();
        self.add_imm(DONE, count);
        self.a.mov_ri64(R10, slot as u64);
        self.a.ld64(R11, m(R10, 0));
        self.a.test_rr64(R11, R11);
        self.a.jcc(Cc::E, back);
        self.a.jmp_r(R11);
        self.a.bind(back);
        self.a.st_imm(m(CPU, off_pc() as i32), pc);
        self.a.st64(m(CTX, OFF_SLOT as i32), R10);
        self.a.mov_rr(RAX, DONE);
        self.a.jmp(self.exit);
    }
    /// The helpers' instruction index of op `i` of this block: r = DONE + i.
    fn idx(&mut self, r: Reg, i: u32) {
        self.a.lea(r, m(DONE, i as i32));
    }

    /// eax = load(width, signed) at guest address eax. Inline RAM / XIP, else the bus.
    fn load(&mut self, w: u8, signed: bool, idx: u32) {
        let (xip, slow, done) = (self.a.label(), self.a.label(), self.a.label());
        let mem = *self.mem;
        for (base_reg, gbase, len, miss) in [(RAM, mem.ram_base, mem.ram_len, xip), (XIP, mem.xip_base, mem.xip_len, slow)] {
            if base_reg == XIP {
                self.a.bind(xip);
            }
            // off = addr - base; the word holding it must lie inside (as the Soc's fast paths)
            self.a.mov_rr(RSI, RAX);
            self.a.alu_ri(Alu::Sub, RSI, gbase);
            if w == 2 {
                self.a.alu_ri(Alu::And, RSI, !1u32); // a halfword is the one at addr & !1 (Soc read16)
            }
            // (a window shorter than the access holds none of it: every offset is at or above
            // the 0 the length less the width then gives, as the AArch64 code)
            self.a.alu_ri(Alu::Cmp, RSI, len.saturating_sub(w as u32));
            self.a.jcc(if len < w as u32 { Cc::Ae } else { Cc::A }, miss);
            // (esi was written as 32 bits: rsi is the zero-extended offset)
            match (w, signed) {
                (4, _) => self.a.ld(RAX, mx(base_reg, RSI)),
                (2, false) => self.a.ldzx16(RAX, mx(base_reg, RSI)),
                (2, true) => self.a.ldsx16(RAX, mx(base_reg, RSI)),
                (1, false) => self.a.ldzx8(RAX, mx(base_reg, RSI)),
                _ => self.a.ldsx8(RAX, mx(base_reg, RSI)),
            }
            self.a.jmp(done);
        }
        self.a.bind(slow);
        #[cfg(feature = "x64-register-cache")]
        self.cache_writeback();
        self.a.mov_rr(RSI, RAX);
        self.a.mov_rr64(RDI, CTX);
        self.idx(RDX, idx);
        self.a.mov_ri(RCX, w as u32);
        self.call(self.h_read, 4);
        #[cfg(feature = "x64-register-cache")]
        self.cache_reload();
        match (w, signed) {
            (2, true) => self.a.movsx16(RAX, RAX),
            (1, true) => self.a.movsx8(RAX, RAX),
            _ => {}
        }
        self.a.bind(done);
    }

    /// store(width) of ecx at guest address eax. Inline RAM, else the bus.
    fn store(&mut self, w: u8, idx: u32) {
        let (slow, done) = (self.a.label(), self.a.label());
        let mem = *self.mem;
        if w == 2 {
            self.a.test_ri(RAX, 1); // an odd halfword goes the Soc's merging way
            self.a.jcc(Cc::Ne, slow);
        }
        self.a.mov_rr(RSI, RAX);
        self.a.alu_ri(Alu::Sub, RSI, mem.ram_base);
        // (RAM shorter than the access: none of it inline, as `load`)
        self.a.alu_ri(Alu::Cmp, RSI, mem.ram_len.saturating_sub(w as u32));
        self.a.jcc(if mem.ram_len < w as u32 { Cc::Ae } else { Cc::A }, slow);
        if !mem.ram_code.is_null() {
            self.a.mov_rr(RDX, RSI);
            self.a.sh_i(Sh::Shr, RDX, 2);
            self.a.cmp_m8_i8(mx(FLAGS, RDX), 0);
            self.a.jcc(Cc::Ne, slow);
        }
        match w {
            4 => self.a.st(mx(RAM, RSI), RCX),
            2 => self.a.st16(mx(RAM, RSI), RCX),
            _ => self.a.st8(mx(RAM, RSI), RCX),
        }
        self.a.jmp(done);
        self.a.bind(slow);
        #[cfg(feature = "x64-register-cache")]
        self.cache_writeback();
        self.a.mov_rr(RDX, RCX);
        self.a.mov_rr(RSI, RAX);
        self.a.mov_rr64(RDI, CTX);
        self.idx(RCX, idx);
        self.a.mov_ri(R8, w as u32);
        self.call(self.h_write, 5);
        #[cfg(feature = "x64-register-cache")]
        self.cache_reload();
        self.a.bind(done);
    }

    /// Jump to `taken` when cond(eax, ecx) holds: integer, or the two as floats.
    fn branch(&mut self, cond: Cond, taken: Label) {
        if !cond.is_float() {
            self.a.alu_rr(Alu::Cmp, RAX, RCX);
            self.a.jcc(icond(cond), taken);
            return;
        }
        self.a.movd_xr(0, RAX);
        self.a.movd_xr(1, RCX);
        // ucomiss: unordered ZF PF CF all set, less CF, equal ZF, greater none
        let (x, y) = (0, 1);
        match cond {
            Cond::FEq => {
                let skip = self.a.label();
                self.a.ucomiss(x, y);
                self.a.jcc(Cc::P, skip);
                self.a.jcc(Cc::E, taken);
                self.a.bind(skip);
            }
            Cond::FUne => {
                self.a.ucomiss(x, y);
                self.a.jcc(Cc::P, taken);
                self.a.jcc(Cc::Ne, taken);
            }
            // x < y (ordered) is y > x; x <= y is y >= x
            Cond::FLt => { self.a.ucomiss(y, x); self.a.jcc(Cc::A, taken); }
            Cond::FUge => { self.a.ucomiss(y, x); self.a.jcc(Cc::Be, taken); }
            Cond::FLe => { self.a.ucomiss(y, x); self.a.jcc(Cc::Ae, taken); }
            Cond::FUgt => { self.a.ucomiss(y, x); self.a.jcc(Cc::B, taken); }
            Cond::FGe => { self.a.ucomiss(x, y); self.a.jcc(Cc::Ae, taken); }
            Cond::FUlt => { self.a.ucomiss(x, y); self.a.jcc(Cc::B, taken); }
            Cond::FGt => { self.a.ucomiss(x, y); self.a.jcc(Cc::A, taken); }
            _ => { self.a.ucomiss(x, y); self.a.jcc(Cc::Be, taken); } // FUle
        }
    }

    /// eax = the f32 in eax converted to i32 (signed) or u32, saturating as Rust's `as`.
    fn f2i(&mut self, signed: bool) {
        let (done, zero, max) = (self.a.label(), self.a.label(), self.a.label());
        self.a.movd_xr(0, RAX);
        // (a NaN goes as the infinity of its sign, `fpu`)
        if signed {
            // 0x8000_0000: out of range or NaN, or exactly -2^31
            self.a.cvttss2si(RAX, 0, false);
            self.a.alu_ri(Alu::Cmp, RAX, 0x8000_0000);
            self.a.jcc(Cc::Ne, done);
            self.a.movd_rx(RCX, 0);
            self.a.test_rr(RCX, RCX);
            self.a.jcc(Cc::S, done); // negative: i32::MIN
            self.a.mov_ri(RAX, 0x7fff_ffff);
            self.a.jmp(done);
        } else {
            // 64-bit: exact for 0 .. 2^63; NaN and out of range give a negative result
            self.a.cvttss2si(RAX, 0, true);
            self.a.test_rr64(RAX, RAX);
            let neg = self.a.label();
            self.a.jcc(Cc::S, neg);
            self.a.mov_rr64(RCX, RAX);
            self.a.sh_i64(Sh::Shr, RCX, 32);
            self.a.jcc(Cc::Ne, max);
            self.a.jmp(done);
            self.a.bind(neg);
            // below zero or a negative NaN: 0; 2^63 and up or a positive NaN: u32::MAX
            self.a.movd_rx(RCX, 0);
            self.a.test_rr(RCX, RCX);
            self.a.jcc(Cc::S, zero);
            self.a.bind(max);
            self.a.mov_ri(RAX, u32::MAX);
            self.a.jmp(done);
        }
        self.a.bind(zero);
        self.a.mov_ri(RAX, 0);
        self.a.bind(done);
    }

    /// After an instruction that may have called the bus: leave if the next tick is due (or
    /// code was written), `rest` instructions before the block's end (`Cpu::stop_rest`).
    fn check_brk(&mut self, next_pc: u32, count: u32, hold: bool, rest: u32) {
        let go = self.a.label();
        self.a.cmp_m_i8(m(CTX, OFF_BRK as i32), 0);
        self.a.jcc(Cc::E, go);
        #[cfg(feature = "x64-register-cache")]
        self.cache_writeback();
        if hold {
            self.a.st_imm(m(CPU, off_hold() as i32), 1);
        }
        self.rest(rest);
        self.exit_imm(next_pc, count);
        self.a.bind(go);
    }
    /// Leaving `rest` instructions before the block's end: a runner's stretch learns where the
    /// block's call ends (`Cpu::stop_rest`); in a probe copy, at the stop pc while it lies ahead.
    fn rest(&mut self, rest: u32) {
        if let (true, Some(total)) = (self.stops, self.probe_copy) {
            let (at_end, out) = (self.a.label(), self.a.label());
            self.a.ld(R11, m(RSP, STOPI));
            self.a.alu_ri(Alu::Sub, R11, total - rest); // (the stop less the instructions done)
            self.a.jcc(Cc::B, at_end);
            self.a.st(m(CPU, off_stop_rest() as i32), R11);
            self.a.jmp(out);
            self.a.bind(at_end);
            if rest > 0 {
                self.a.st_imm(m(CPU, off_stop_rest() as i32), rest);
            }
            self.a.bind(out);
        } else if self.stops && rest > 0 {
            self.a.st_imm(m(CPU, off_stop_rest() as i32), rest);
        }
    }
    /// A probe copy, before its instruction `ins` at pc: at the stop (`STOPI`), the runner's
    /// checks between its calls, as the AArch64 code makes them.
    fn probe_point(&mut self, pc: u32, ins: u32) {
        let (skip, on, out) = (self.a.label(), self.a.label(), self.a.label());
        self.a.cmp_m_i8(m(RSP, STOPI), ins as i8);
        self.a.jcc(Cc::Ne, skip);
        for r in 0..16u8 {
            #[cfg(feature = "detail-profile")]
            { self.traffic.probe_loads += 1; }
            self.a.ld(R10, m(CPU, off_reg(r) as i32));
            self.a.cmp_rm(R10, m(CPU, off_probe(r as u32) as i32));
            self.a.jcc(Cc::Ne, on);
        }
        self.a.ld(R10, m(CPU, off_sp() as i32));
        self.a.cmp_rm(R10, m(CPU, off_probe(16) as i32));
        self.a.jcc(Cc::Ne, on);
        self.a.jmp(out);
        self.a.bind(on);
        self.a.cmp_m_i8(m(CPU, off_stop_io() as i32), 0);
        self.a.jcc(Cc::Ne, out);
        self.a.lea(R11, m(DONE, (ins + crate::STRETCH_ROOM) as i32));
        self.a.cmp_rm(R11, m(RSP, LIMIT));
        self.a.jcc(Cc::B, skip);
        self.a.bind(out);
        self.exit_imm(pc, ins);
        self.a.bind(skip);
    }
    /// Inside an if-else block's then-part, after an op that may have used the bus: leave if
    /// the next tick is due, with the skip (te, ee, ts) for `Cpu::pred_skips` (`Ctx::pred`).
    fn check_brk_pred(&mut self, next_pc: u32, count: u32, te: u32, ee: u32, ts: u32) {
        let go = self.a.label();
        self.a.cmp_m_i8(m(CTX, OFF_BRK as i32), 0);
        self.a.jcc(Cc::E, go);
        self.a.st_imm(m(CTX, OFF_PRED as i32), te);
        self.a.st_imm(m(CTX, OFF_PRED as i32 + 4), ee);
        self.a.st_imm(m(CTX, OFF_PRED as i32 + 8), ts);
        self.exit_imm(next_pc, count);
        self.a.bind(go);
    }
    /// Jump to `taken` when a predicated block's condition holds (`exec_fast`'s IfBlk).
    fn if_jump(&mut self, a: u8, rk: u8, fam: u8, alt: bool, rv: u32, taken: Label) {
        self.rhs(rk, rv);
        self.ld_reg(RAX, a);
        if fam == 2 {
            self.a.test_rr(RAX, RCX);
            self.a.jcc(if alt { Cc::Ne } else { Cc::E }, taken);
        } else {
            self.branch(crate::cond_of_fam(fam as u64, alt), taken);
        }
    }
    /// After a swapped pair (or an if-else block's then-part): leave if the next tick is due
    /// (or a code word was written), or an interrupt is pending (then `run_fast` stops:
    /// `Ctx::stop`). Nothing to call while neither brk is set nor `Ctx::irq` (none pending,
    /// known since the last helper).
    /// (`rest`: instructions left in the block, as `check_brk`)
    fn check_pair(&mut self, next_pc: u32, count: u32, rest: u32) {
        let go = self.a.label();
        self.a.ld64(R11, m(CTX, OFF_BRK as i32)); // brk | irq << 32
        self.a.test_rr64(R11, R11);
        self.a.jcc(Cc::E, go);
        self.a.mov_rr64(RDI, CTX);
        self.call(self.h_pair, 1);
        self.a.test_rr(RAX, RAX);
        self.a.jcc(Cc::E, go);
        self.rest(rest);
        self.exit_imm(next_pc, count);
        self.a.bind(go);
    }
}

/// Native code for one plain micro-op, instruction `idx` of its block (the helpers' tick index),
/// `next_pc` after it; true: it may have used the bus.
fn emit_op<B: Bus>(g: &mut Gen, fast: Fast, idx: u32, next_pc: u32, profile: bool) -> bool {
    #[cfg(feature = "x64-direct-cache-alu")]
    if g.direct_emit(fast) { return false; }
    let count = idx + 1;
    let mut bus_used = false;
    match fast {
        Fast::Nop => {}
        Fast::MovI { d, v } => {
            g.st_reg_imm(d, v);
        }
        Fast::Mov { d, s } => {
            g.ld_reg(RAX, s);
            g.st_reg(RAX, d);
        }
        Fast::AddRI { d, s, v } => {
            g.ld_reg(RAX, s);
            g.add_imm(RAX, v);
            g.st_reg(RAX, d);
        }
        Fast::ShlI { d, s, n } => {
            g.ld_reg(RAX, s);
            if n & 31 != 0 {
                g.a.sh_i(Sh::Shl, RAX, n & 31);
            }
            g.st_reg(RAX, d);
        }
        Fast::SarI { d, s, n } => {
            g.ld_reg(RAX, s);
            if n & 31 != 0 {
                g.a.sh_i(Sh::Sar, RAX, n & 31);
            }
            g.st_reg(RAX, d);
        }
        Fast::Alu3 { d, a, b, op } => {
            g.ld_reg(RAX, a);
            g.ld_reg(RCX, b);
            g.alu(op);
            g.st_reg(RAX, d);
        }
        Fast::Alu3I { d, a, v, op } => {
            g.ld_reg(RAX, a);
            g.a.mov_ri(RCX, v);
            g.alu(op);
            g.st_reg(RAX, d);
        }
        Fast::Alu2 { d, b, op } => {
            g.ld_reg(RAX, d);
            g.ld_reg(RCX, b);
            g.alu(op);
            g.st_reg(RAX, d);
        }
        Fast::Alu2I { d, v, op } => {
            g.ld_reg(RAX, d);
            g.a.mov_ri(RCX, v);
            g.alu(op);
            g.st_reg(RAX, d);
        }
        Fast::A4 { d, s, op, rk, rv } => {
            g.rhs(rk, rv);
            g.ld_reg(RAX, s);
            g.alu(op);
            g.st_reg(RAX, d);
        }
        Fast::Ext { d, s, part, signed } => {
            g.ld_reg(RAX, s);
            match (part, signed) {
                (0, false) => g.a.movzx8(RAX, RAX),
                (0, true) => g.a.movsx8(RAX, RAX),
                (1, false) => g.a.movzx16(RAX, RAX),
                (1, true) => g.a.movsx16(RAX, RAX),
                (_, false) => g.a.sh_i(Sh::Shr, RAX, 16),
                (_, true) => g.a.sh_i(Sh::Sar, RAX, 16),
            }
            g.st_reg(RAX, d);
        }
        // CPU0-only experiment: division and remainder are pure register ops.
        // Leave CPU1's helper in place: it marks stop_io during the idle probe,
        // and removing that boundary could alter interleaving. Flag-live
        // instructions still use the existing careful path, as on AArch64.
        Fast::Div { d, a, b, k } if !g.stops => {
            let zero = g.a.label();
            let divide = g.a.label();
            let done = g.a.label();
            g.ld_reg(RAX, a);
            g.ld_reg(RCX, b);
            g.a.test_rr(RCX, RCX);
            g.a.jcc(Cc::E, zero);
            let signed = matches!(k, 0 | 2);
            if signed {
                // -1 is handled directly, so x86 IDIV never traps on MIN/-1.
                // The guest defines wrapping division and a zero remainder.
                g.a.alu_ri(Alu::Cmp, RCX, u32::MAX);
                g.a.jcc(Cc::Ne, divide);
                if k == 0 { g.a.neg(RAX); } else { g.a.mov_ri(RAX, 0); }
                g.a.jmp(done);
                g.a.bind(divide);
                g.a.cdq();
            } else {
                g.a.bind(divide);
                g.a.mov_ri(RDX, 0);
            }
            g.a.div32(RCX, signed);
            if k >= 2 { g.a.mov_rr(RAX, RDX); }
            g.a.jmp(done);
            g.a.bind(zero);
            g.a.mov_ri(RAX, 0);
            g.a.bind(done);
            g.st_reg(RAX, d);
        }
        Fast::MinMax { d, a, b, kind } => {
            g.ld_reg(RAX, a);
            g.ld_reg(RCX, b);
            g.a.alu_rr(Alu::Cmp, RAX, RCX);
            // b where a is not the one kept
            let c = match kind { 0 => Cc::Ge, 1 => Cc::Le, 2 => Cc::Ae, _ => Cc::Be };
            g.a.cmov(c, RAX, RCX);
            g.st_reg(RAX, d);
        }
        // ---- branches (always a block's last op)
        Fast::BrI { a, v, cond, target } => {
            let t = g.a.label();
            g.ld_reg(RAX, a);
            g.a.mov_ri(RCX, v);
            g.branch(cond, t);
            g.chain(next_pc, count);
            g.a.bind(t);
            g.chain(target, count);
        }
        Fast::BrIEq { a, v, target } | Fast::BrINe { a, v, target } => {
            let t = g.a.label();
            g.ld_reg(RAX, a);
            g.a.mov_ri(RCX, v);
            g.branch(if matches!(fast, Fast::BrIEq { .. }) { Cond::Eq } else { Cond::Ne }, t);
            g.chain(next_pc, count);
            g.a.bind(t);
            g.chain(target, count);
        }
        Fast::BrR { a, b, cond, target } => {
            let t = g.a.label();
            g.ld_reg(RAX, a);
            g.ld_reg(RCX, b);
            g.branch(cond, t);
            g.chain(next_pc, count);
            g.a.bind(t);
            g.chain(target, count);
        }
        Fast::BitBr { r, mk, ne, mv, target } => {
            let t = g.a.label();
            g.rhs(mk, mv);
            g.ld_reg(RAX, r);
            g.a.test_rr(RAX, RCX);
            g.a.jcc(if ne { Cc::Ne } else { Cc::E }, t);
            g.chain(next_pc, count);
            g.a.bind(t);
            g.chain(target, count);
        }
        Fast::DecBr { r, cond, v, target } => {
            let t = g.a.label();
            g.ld_reg(RAX, r);
            g.a.alu_ri(Alu::Sub, RAX, 1);
            g.st_reg(RAX, r);
            g.a.mov_ri(RCX, v);
            g.branch(cond, t);
            g.chain(next_pc, count);
            g.a.bind(t);
            g.chain(target, count);
        }
        Fast::Goto { target } => g.chain(target, count),
        Fast::Call { target } => {
            g.a.st_imm(m(CPU, off_rets() as i32), next_pc);
            g.chain(target, count);
        }
        Fast::IfBlk { a, rk, fam, alt, has_else: false, rv, then_d, .. } => {
            // without an else part a predicated block is a conditional jump over its then part
            let taken = g.a.label();
            g.if_jump(a, rk, fam, alt, rv, taken);
            g.chain(next_pc.wrapping_add(then_d as u32), count);
            g.a.bind(taken);
            g.chain(next_pc, count);
        }
        // (the multiply-accumulates 7 / 8 read d too, min / max are `fminmax`, and the rounding
        // conversions other than trunc have no single SSE instruction here: through the
        // interpreter's executor)
        Fast::FOp { d, a, b, op } if matches!(op, 0..=3 | 0x1f | 0x5f | 0x8f | 0x9f) => {
            g.ld_reg(RAX, a);
            match op {
                0..=3 => {
                    g.ld_reg(RCX, b);
                    g.a.movd_xr(0, RAX);
                    g.a.movd_xr(1, RCX);
                    let f = match op { 0 => Fop::Add, 1 => Fop::Sub, 2 => Fop::Mul, _ => Fop::Div };
                    g.a.fop(f, 0, 1);
                    g.a.movd_rx(RAX, 0);
                    // every NaN is 0x7f800001 (`fnan`)
                    g.a.mov_rr(RCX, RAX);
                    g.a.alu_ri(Alu::And, RCX, 0x7fff_ffff);
                    g.a.alu_ri(Alu::Cmp, RCX, 0x7f80_0000);
                    g.a.mov_ri(RCX, 0x7f80_0001);
                    g.a.cmov(Cc::A, RAX, RCX);
                }
                0x1f => g.f2i(true),
                0x5f => g.f2i(false),
                0x8f => {
                    g.a.cvtsi2ss(0, RAX, false);
                    g.a.movd_rx(RAX, 0);
                }
                _ => {
                    // u32 -> f32: the zero-extended rax as a signed 64-bit integer
                    g.a.cvtsi2ss(0, RAX, true);
                    g.a.movd_rx(RAX, 0);
                }
            }
            g.st_reg(RAX, d);
        }
        Fast::Rts => {
            g.a.ld(RAX, m(CPU, off_rets() as i32));
            g.ind(count);
        }
        Fast::CallR { r } => {
            g.a.st_imm(m(CPU, off_rets() as i32), next_pc);
            g.ld_reg(RAX, r);
            g.ind(count);
        }
        Fast::GotoR { r } => {
            g.ld_reg(RAX, r);
            g.ind(count);
        }
        // ---- memory
        Fast::Ld { d, b, off, w, signed } => {
            match b {
                Base::Reg(r) => g.ld_reg(RAX, r),
                Base::Sp => g.ld_sp(RAX),
            }
            g.add_imm(RAX, off);
            g.load(w, signed, idx);
            g.st_reg(RAX, d);
            bus_used = true;
        }
        Fast::LdW { d, b, off } => {
            g.ld_reg(RAX, b);
            g.add_imm(RAX, off);
            g.load(4, false, idx);
            g.st_reg(RAX, d);
            bus_used = true;
        }
        Fast::LdWSp { d, off } => {
            g.ld_sp(RAX);
            g.add_imm(RAX, off);
            g.load(4, false, idx);
            g.st_reg(RAX, d);
            bus_used = true;
        }
        Fast::LdBu { d, b, off } => {
            g.ld_reg(RAX, b);
            g.add_imm(RAX, off);
            g.load(1, false, idx);
            g.st_reg(RAX, d);
            bus_used = true;
        }
        Fast::St { s, b, off, w } => {
            match b {
                Base::Reg(r) => g.ld_reg(RAX, r),
                Base::Sp => g.ld_sp(RAX),
            }
            g.add_imm(RAX, off);
            g.ld_reg(RCX, s);
            g.store(w, idx);
            bus_used = true;
        }
        Fast::StW { s, b, off } => {
            g.ld_reg(RAX, b);
            g.add_imm(RAX, off);
            g.ld_reg(RCX, s);
            g.store(4, idx);
            bus_used = true;
        }
        Fast::StWSp { s, off } => {
            g.ld_sp(RAX);
            g.add_imm(RAX, off);
            g.ld_reg(RCX, s);
            g.store(4, idx);
            bus_used = true;
        }
        Fast::LdIdx { d, b, i, sh, w, signed } => {
            g.ld_reg(RAX, b);
            g.ld_reg(RCX, i);
            if sh & 31 != 0 {
                g.a.sh_i(Sh::Shl, RCX, sh & 31);
            }
            g.a.alu_rr(Alu::Add, RAX, RCX);
            g.load(w, signed, idx);
            g.st_reg(RAX, d);
            bus_used = true;
        }
        Fast::StIdx { s, b, i, sh, w } => {
            g.ld_reg(RAX, b);
            g.ld_reg(RCX, i);
            if sh & 31 != 0 {
                g.a.sh_i(Sh::Shl, RCX, sh & 31);
            }
            g.a.alu_rr(Alu::Add, RAX, RCX);
            g.ld_reg(RCX, s);
            g.store(w, idx);
            bus_used = true;
        }
        Fast::LdPost { d, b, w, signed, inc } => {
            g.ld_reg(RAX, b);
            g.load(w, signed, idx);
            g.st_reg(RAX, d);
            g.ld_reg(RAX, b); // (after the load wrote d, as the interpreter)
            g.add_imm(RAX, inc);
            g.st_reg(RAX, b);
            bus_used = true;
        }
        Fast::StPost { s, b, w, inc } => {
            g.ld_reg(RAX, b);
            g.ld_reg(RCX, s);
            g.store(w, idx);
            g.ld_reg(RAX, b);
            g.add_imm(RAX, inc);
            g.st_reg(RAX, b);
            bus_used = true;
        }
        // (i 16: the immediate increment; else register i's)
        Fast::LdPre { d, b, i, w, signed, inc } => {
            g.ld_reg(RAX, b);
            if i < 16 {
                g.ld_reg(RCX, i);
                g.a.alu_rr(Alu::Add, RAX, RCX);
            } else {
                g.add_imm(RAX, inc);
            }
            g.st_reg(RAX, b);
            g.load(w, signed, idx);
            g.st_reg(RAX, d);
            bus_used = true;
        }
        Fast::StPre { s, b, i, w, inc } => {
            g.ld_reg(RAX, b);
            if i < 16 {
                g.ld_reg(RCX, i);
                g.a.alu_rr(Alu::Add, RAX, RCX);
            } else {
                g.add_imm(RAX, inc);
            }
            g.st_reg(RAX, b);
            g.ld_reg(RCX, s);
            g.store(w, idx);
            bus_used = true;
        }
        Fast::LdPostR { d, b, i, w, signed } => {
            // (the increment as it was before the load wrote d, kept across a helper call)
            g.ld_reg(RCX, i);
            g.a.st(m(RSP, KEEP), RCX);
            g.ld_reg(RAX, b);
            g.load(w, signed, idx);
            g.st_reg(RAX, d);
            g.ld_reg(RAX, b);
            g.a.ld(RCX, m(RSP, KEEP));
            g.a.alu_rr(Alu::Add, RAX, RCX);
            g.st_reg(RAX, b);
            bus_used = true;
        }
        Fast::StPostR { s, b, i, w } => {
            g.ld_reg(RAX, b);
            g.ld_reg(RCX, s);
            g.store(w, idx);
            g.ld_reg(RAX, b);
            g.ld_reg(RCX, i);
            g.a.alu_rr(Alu::Add, RAX, RCX);
            g.st_reg(RAX, b);
            bus_used = true;
        }
        Fast::Rmw { b, w, op: rop, off, v } => {
            g.ld_reg(RAX, b);
            g.add_imm(RAX, off);
            g.a.st(m(RSP, KEEP), RAX);
            if let RmwOp::Mov = rop {
                g.a.mov_ri(RCX, v);
            } else {
                g.load(w, false, idx);
                g.a.mov_rr(RCX, RAX);
                let o = match rop {
                    RmwOp::Or => Alu::Or,
                    RmwOp::And => Alu::And,
                    RmwOp::Xor => Alu::Xor,
                    RmwOp::Add => Alu::Add,
                    RmwOp::Sub => Alu::Sub,
                    RmwOp::Mov => unreachable!(),
                };
                g.a.alu_ri(o, RCX, v);
            }
            g.a.ld(RAX, m(RSP, KEEP));
            g.store(w, idx);
            bus_used = true;
        }
        // a block move (as the AArch64 code): each word a plain load or store, RAM inline, in the
        // interpreter's order, the base written last; the start kept across the bus's calls
        Fast::BlockMove { base, mask, store, post, down } => {
            let n = mask.count_ones();
            g.ld_reg(RAX, base & 15);
            if down {
                g.add_imm(RAX, (4 * n).wrapping_neg());
            }
            g.a.st(m(RSP, KEEP), RAX);
            let mut k = 0;
            for i in 0..16u8 {
                if mask >> i & 1 == 0 {
                    continue;
                }
                g.a.ld(RAX, m(RSP, KEEP));
                g.add_imm(RAX, 4 * k);
                if store {
                    g.ld_reg(RCX, i);
                    g.store(4, idx);
                } else {
                    g.load(4, false, idx);
                    g.st_reg(RAX, i);
                }
                k += 1;
            }
            // (a load into its own base keeps the loaded word, as the interpreter)
            if post && (store || mask >> (base & 15) & 1 == 0) {
                g.a.ld(RAX, m(RSP, KEEP));
                if !down {
                    g.add_imm(RAX, 4 * n);
                }
                g.st_reg(RAX, base & 15);
            }
            bus_used = true;
        }
        Fast::MemA4 { b, off, op: aop, rk, rv } => {
            g.rhs(rk, rv);
            g.a.st(m(RSP, KEEP2), RCX);
            g.ld_reg(RAX, b);
            g.add_imm(RAX, off as u32);
            g.a.st(m(RSP, KEEP), RAX);
            g.load(4, false, idx);
            g.a.ld(RCX, m(RSP, KEEP2));
            g.alu(aop);
            g.a.mov_rr(RCX, RAX);
            g.a.ld(RAX, m(RSP, KEEP));
            g.store(4, idx);
            bus_used = true;
        }
        Fast::SpAdd { v } => {
            g.ld_sp(RAX);
            g.add_imm(RAX, v);
            g.st_sp(RAX);
        }
        Fast::RFromSp { d, v } => {
            g.ld_sp(RAX);
            g.add_imm(RAX, v);
            g.st_reg(RAX, d);
        }
        Fast::Mov2 { dh, dl, sh, sl } => {
            g.ld_reg(RAX, sh);
            g.ld_reg(RCX, sl);
            g.st_reg(RAX, dh);
            g.st_reg(RCX, dl);
        }
        Fast::Mov2I { dh, dl, v } => {
            g.st_reg_imm(dl, v);
            g.st_reg_imm(dh, ((v as i32) >> 31) as u32);
        }
        Fast::BitExt { d, s, p, l, signed } => {
            let (p, l) = (p & 31, l & 31);
            g.ld_reg(RAX, s);
            if p != 0 {
                g.a.sh_i(Sh::Shr, RAX, p);
            }
            if l == 0 {
                // (a width of 0 gives 0, `bit_extract`)
                g.a.mov_ri(RAX, 0);
            } else if signed {
                g.a.sh_i(Sh::Shl, RAX, 32 - l);
                g.a.sh_i(Sh::Sar, RAX, 32 - l);
            } else {
                g.a.alu_ri(Alu::And, RAX, (1u32 << l) - 1);
            }
            g.st_reg(RAX, d);
        }
        Fast::BitIns { d, s, p, l } => {
            // (a width of 0 changes nothing, `bit_insert`)
            let (p, l) = (p as u32 & 31, l as u32 & 31);
            let mask = (1u32 << l) - 1;
            g.ld_reg(RAX, s);
            g.ld_reg(RCX, d);
            g.a.alu_ri(Alu::And, RAX, mask);
            if p != 0 {
                g.a.sh_i(Sh::Shl, RAX, p as u8);
            }
            g.a.alu_ri(Alu::And, RCX, !(mask << p));
            g.a.alu_rr(Alu::Or, RAX, RCX);
            g.st_reg(RAX, d);
        }
        Fast::PushRets { n } => {
            let (top, bot) = ((n as i32).max(3), (n as i32).min(4));
            for r in std::iter::once(-1).chain((bot..=top).rev()) {
                g.ld_sp(RAX);
                g.a.alu_ri(Alu::Sub, RAX, 4);
                g.st_sp(RAX);
                if r < 0 {
                    g.a.ld(RCX, m(CPU, off_rets() as i32));
                } else {
                    g.ld_reg(RCX, r as u8);
                }
                g.store(4, idx);
            }
            bus_used = true;
        }
        Fast::PopPc { n } => {
            let (top, bot) = ((n as i32).max(3), (n as i32).min(4));
            for r in bot..=top {
                g.ld_sp(RAX);
                g.load(4, false, idx);
                g.st_reg(RAX, r as u8);
                g.ld_sp(RAX);
                g.a.alu_ri(Alu::Add, RAX, 4);
                g.st_sp(RAX);
            }
            g.ld_sp(RAX);
            g.load(4, false, idx);
            g.ld_sp(RDX);
            g.a.alu_ri(Alu::Add, RDX, 4);
            g.st_sp(RDX);
            g.ind_brk(count, true);
        }
        Fast::PopRets => {
            g.ld_sp(RAX);
            g.load(4, false, idx);
            g.a.alu_ri(Alu::And, RAX, crate::RETS_MASK);
            g.a.st(m(CPU, off_rets() as i32), RAX);
            g.ld_sp(RAX);
            g.a.alu_ri(Alu::Add, RAX, 4);
            g.st_sp(RAX);
            bus_used = true;
        }
        Fast::Tb { r, half } => {
            g.ld_reg(RAX, r);
            g.add_imm(RAX, next_pc);
            g.load(if half { 2 } else { 1 }, false, idx);
            g.a.sh_i(Sh::Shl, RAX, 1);
            g.add_imm(RAX, next_pc);
            g.ind_brk(count, true);
        }
        Fast::PushRet => {
            g.ld_sp(RAX);
            g.a.alu_ri(Alu::Sub, RAX, 4);
            g.st_sp(RAX);
            g.a.ld(RCX, m(CPU, off_rets() as i32));
            g.store(4, idx);
            bus_used = true;
        }
        Fast::PopRet => {
            g.ld_sp(RAX);
            g.load(4, false, idx);
            g.ld_sp(RDX);
            g.a.alu_ri(Alu::Add, RDX, 4);
            g.st_sp(RDX);
            g.ind_brk(count, true);
        }
        // R5E: native immediate 64-bit shifts, including signed saturation
        // and the original carry bit. Keep the sync/stop/IRQ boundary; the
        // general executor is no longer called on this path. Explicit helper
        // profiling continues through h_op so its counters stay meaningful.
        #[cfg(feature = "native-pair-shifts")]
        Fast::Raw { route: 21, raw } if raw & 0xff == 0xd0 && !profile => {
            let lo = (2 * ((raw >> 29) & 7)) as u8;
            let encoded_n = ((raw >> 16) & 15) | (((raw >> 24) & 3) << 4);
            let n = if encoded_n == 0 { 64 } else { encoded_n as u8 };
            let kind = (raw >> 26) & 3;
            let pair = m(CPU, off_reg(lo) as i32);
            let flags = m(CPU, std::mem::offset_of!(crate::Cpu, flags) as i32);
            g.a.mov_rr64(RDI, CTX);
            g.idx(RSI, idx);
            g.call(super::h_native_pair_shift_boundary::<B> as *const () as u64, 2);
            // The register array is contiguous, little endian, and x64 permits
            // an unaligned 64-bit access to the two u32 elements.
            #[cfg(feature = "detail-profile")]
            {
                for r in [lo, lo + 1] {
                    g.traffic.loads[r as usize] += 1;
                    g.traffic.stores[r as usize] += 1;
                }
            }
            g.a.ld64(RAX, pair);
            // Preserve all flags except guest C. Use the original unshifted
            // value, including immediate encoding 0 = 64 (not x86 count 0).
            g.a.ld(RCX, flags);
            g.a.alu_ri(Alu::And, RCX, !crate::F_C);
            g.a.mov_rr(RDX, RCX);
            g.a.alu_ri(Alu::Or, RDX, crate::F_C);
            g.a.bt64(RAX, if kind < 2 { 64 - n } else { n - 1 });
            g.a.cmov(Cc::B, RCX, RDX);
            g.a.st(flags, RCX);
            match kind {
                0 | 2 => {
                    if n == 64 {
                        g.a.mov_ri(RAX, 0);
                    } else {
                        g.a.sh_i64(if kind == 0 { Sh::Shl } else { Sh::Shr }, RAX, n);
                    }
                }
                1 => {
                    let negative = g.a.label();
                    let done = g.a.label();
                    if n == 64 {
                        // Only zero can be shifted left by 64 without saturation.
                        g.a.test_rr64(RAX, RAX);
                        g.a.jcc(Cc::E, done);
                    } else {
                        g.a.mov_rr64(RDX, RAX);
                        g.a.sh_i64(Sh::Shl, RAX, n);
                        g.a.mov_rr64(R10, RAX);
                        g.a.sh_i64(Sh::Sar, R10, n);
                        g.a.cmp_rm64(R10, pair);
                        g.a.jcc(Cc::E, done);
                        // Overflow: the original sign selects the saturation limit.
                        g.a.test_rr64(RDX, RDX);
                    }
                    g.a.jcc(Cc::S, negative);
                    g.a.mov_ri64(RAX, i64::MAX as u64);
                    g.a.jmp(done);
                    g.a.bind(negative);
                    g.a.mov_ri64(RAX, i64::MIN as u64);
                    g.a.bind(done);
                }
                _ => g.a.sh_i64(Sh::Sar, RAX, n.min(63)),
            }
            g.a.st64(pair, RAX);
            // Same post-op exits as h_op (including glued/swapped pairs).
            bus_used = true;
        }
        // ---- everything else: the interpreter's executor for this one op
        other => {
            let p = g.kept.op(other);
            g.a.mov_rr64(RDI, CTX);
            g.a.mov_ri64(RSI, p as u64);
            g.idx(RDX, idx);
            g.a.mov_ri(RCX, next_pc);
            g.call(op_helper::<B>(&other, profile), 4);
            let fall = g.a.label();
            g.a.bt64(RAX, 32); // bit 32: jumped (target in eax)
            g.a.jcc(Cc::Ae, fall);
            g.ind_brk(count, true);
            g.a.bind(fall);
            bus_used = true;
            if other.may_jump() {
                // a jump through the interpreter (`pop` with pc in its mask) that fell
                // through: leave first if the next tick is due, as after any bus access
                g.check_brk(next_pc, count, false, 0);
                g.chain(next_pc, count);
            }
        }
    }
    bus_used
}

/// The ops of a block (and an if-else block's then-part), and the chain off its end; `probe`:
/// the copy for a stop pc inside the block, as the AArch64 code's `emit_ops`.
#[allow(clippy::too_many_arguments)]
fn emit_ops<B: Bus>(g: &mut Gen, ops: &[crate::BOp], swaps: &[(Fast, Fast, u8)], then: &[crate::BOp], pc0: u32, profile: bool, probe: bool) {
    let mut pc = pc0;
    // instructions so far (a swapped pair is two)
    let mut ins = 0u32;
    #[cfg(feature = "x64-register-cache")]
    let mut cache_end = 0usize;
    for (_at, op) in ops.iter().enumerate() {
        #[cfg(feature = "x64-register-cache")]
        if !profile && !probe && _at >= cache_end {
            g.cache_finish();
            let mut uses = [CacheUse::default(); 16];
            let mut end = _at;
            while end < ops.len() {
                let b = &ops[end];
                if b.careful || b.glue || b.pair_head || !cache_accesses(b.fast, &mut uses) {
                    break;
                }
                end += 1;
            }
            if end > _at {
                g.cache = cache_plan(uses);
                cache_end = end;
            } else {
                cache_end = _at + 1;
            }
        }
        if probe && ins > 0 {
            g.probe_point(pc, ins);
        }
        let next_pc = pc + op.len as u32;
        if let Fast::Swap { idx: s } = op.fast {
            // a dual-issue pair run second instruction first (the pair rule's result, as
            // `exec_careful_op` runs it whole): the second with both ticks taken, then the head
            // (registers only); then leave if the next tick is due or an interrupt is pending,
            // as the careful path stops after a pair
            let (head, tail, hlen) = swaps[s as usize];
            let mid = pc + hlen as u32;
            emit_op::<B>(g, tail, ins + 1, next_pc, profile);
            emit_op::<B>(g, head, ins, mid, profile);
            g.check_pair(next_pc, ins + 2, insns(ops) - (ins + 2));
            ins += 2;
            pc = next_pc;
            continue;
        }
        if let Fast::IfBlk { a, rk, fam, alt, has_else: true, rv, then_d, else_d } = op.fast {
            // an if-else block with its then-part (`Jit::entry`: the block's last op): not taken,
            // on at the else part; taken, the then-part, then past the else part. Interrupts wait
            // through the then-part (an exit inside it leaves the skip in `Ctx::pred`, for
            // pred_skips) and after it the careful path stops if one is pending (`check_pair`).
            let te = next_pc.wrapping_add(then_d as u32);
            let ee = te.wrapping_add(else_d as u32);
            let taken = g.a.label();
            g.if_jump(a, rk, fam, alt, rv, taken);
            g.chain(te, ins + 1);
            g.a.bind(taken);
            let (mut tpc, mut j) = (next_pc, ins + 1);
            for (k, t) in then.iter().enumerate() {
                let tnext = tpc + t.len as u32;
                if emit_op::<B>(g, t.fast, j, tnext, profile) && k + 1 < then.len() {
                    g.check_brk_pred(tnext, j + 1, te, ee, next_pc);
                }
                (tpc, j) = (tnext, j + 1);
            }
            if !then.is_empty() {
                g.check_pair(ee, j, 0);
            }
            g.chain(ee, j);
            ins = j;
            break;
        }
        let bus_used = emit_op::<B>(g, op.fast, ins, next_pc, profile);
        if bus_used && !op.fast.may_jump() {
            // leaving between a glued pair's two instructions: interrupts wait for the second
            g.check_brk(next_pc, ins + 1, op.glue, insns(ops) - (ins + 1));
        }
        ins += 1;
        pc = next_pc;
        if op.fast.may_jump() {
            break; // (the block's last op)
        }
    }
    #[cfg(feature = "x64-register-cache")]
    g.cache_finish();
    // fell off the end of the prefix
    if !ops.last().is_some_and(|o| o.fast.may_jump()) {
        g.chain(pc, ins);
    }
}

/// Native code for a block prefix of plain micro-ops (none careful), and its body's offset.
#[allow(clippy::too_many_arguments, clippy::vec_box)]
pub(super) fn compile<B: Bus>(ops: &[crate::BOp], swaps: &[(Fast, Fast, u8)], then: &[crate::BOp], pc0: u32, mem: &JitMem, guards: &mut Vec<Box<RamGuard>>, kept: &mut Kept, profile: bool, itab: u64, stops: Option<bool>) -> Option<(Vec<u8>, usize)> {
    let mut a = Asm::new();
    let exit = a.label();
    let mut g = Gen {
        #[cfg(feature = "x64-register-cache")]
        cache: [None; 4],
        a,
        mem,
        exit,
        h_read: h_read::<B> as *const () as u64,
        h_write: h_write::<B> as *const () as u64,
        h_pair: h_pair::<B> as *const () as u64,
        itab,
        kept,
        stops: stops.is_some(),
        probe_copy: None,
        #[cfg(feature = "detail-profile")]
        traffic: crate::detail_profile::Traffic::default(),
    };
    // a block a probe copy can serve (as the AArch64 code): plain ops, one instruction each
    // and that ends where the runner's block from the stop would: at a jump, or short of the
    // 32 ops a block holds (`Cpu::build_block`), else the block from the stop runs on past
    // this one's end, and its checks come at another instruction
    let probe_ok = stops == Some(true) && ops.len() > 1 && then.is_empty()
        && ops.iter().all(|o| !o.glue && !o.pair_head && !matches!(o.fast, Fast::Swap { .. } | Fast::IfBlk { has_else: true, .. }))
        && (ops.len() < 32 || ops.last().is_some_and(|o| o.fast.may_jump()));
    let probe_l = probe_ok.then(|| g.a.label());
    // Six SysV or eight Win64 nonvolatile GPRs. The x64 emitter uses only
    // XMM0/XMM1 (volatile under both), and native-ABI Rust helpers preserve
    // every additional Win64 nonvolatile register themselves. No XMM6-15
    // save/restore is required at the generated-code boundary.
    for r in [RBX, RBP, R12, R13, R14, R15] {
        g.a.push(r);
    }
    if WIN64_JIT_ABI {
        g.a.push(RDI);
        g.a.push(RSI);
    }
    g.a.alu_ri64(Alu::Sub, RSP, FRAME as i8);
    if WIN64_JIT_ABI {
        g.a.mov_rr64(CPU, RCX);
        g.a.mov_rr64(CTX, RDX);
        g.a.mov_rr64(RAM, R8);
        g.a.mov_rr64(XIP, R9);
        g.a.ld(R10, m(RSP, WIN_ARG5));
        g.a.st(m(RSP, LIMIT), R10);
        g.a.ld64(FLAGS, m(RSP, WIN_ARG6));
    } else {
        g.a.mov_rr64(CPU, RDI);
        g.a.mov_rr64(CTX, RSI);
        g.a.mov_rr64(RAM, RDX);
        g.a.mov_rr64(XIP, RCX);
        g.a.st(m(RSP, LIMIT), R8);
        g.a.mov_rr64(FLAGS, R9);
    }
    g.a.mov_ri(DONE, 0);
    let body = g.a.here();
    if probe_ok {
        g.a.st_imm(m(RSP, STOPI), 0);
    }
    // (a runner's stretch, as the AArch64 code)
    if let Some(whole) = stops {
        let (go, stop) = (g.a.label(), g.a.label());
        g.a.test_rr(DONE, DONE);
        g.a.jcc(Cc::E, go);
        g.a.ld(R11, m(CPU, off_stop_pc() as i32));
        g.a.test_rr(R11, R11);
        g.a.jcc(Cc::E, go);
        if whole {
            let bytes: u32 = ops.iter().map(|o| o.len as u32).sum();
            let (inside, on) = (g.a.label(), g.a.label());
            // back at the stop pc, this block's start: the runner's polling test made here (as
            // the AArch64 code): the registers and sp as when the probe began leave, else on
            g.a.alu_ri(Alu::Cmp, R11, pc0);
            g.a.jcc(Cc::Ne, inside);
            for r in 0..16u8 {
                #[cfg(feature = "detail-profile")]
                { g.traffic.probe_loads += 1; }
                g.a.ld(R10, m(CPU, off_reg(r) as i32));
                g.a.cmp_rm(R10, m(CPU, off_probe(r as u32) as i32));
                g.a.jcc(Cc::Ne, on);
            }
            g.a.ld(R10, m(CPU, off_sp() as i32));
            g.a.cmp_rm(R10, m(CPU, off_probe(16) as i32));
            g.a.jcc(Cc::Ne, on);
            g.a.jmp(stop);
            // the stop pc inside the block, past its start: leave before it, or run the probe
            // copy where it serves the block, past the runner's checks here
            g.a.bind(inside);
            g.a.alu_ri(Alu::Sub, R11, pc0);
            g.a.alu_ri(Alu::Cmp, R11, bytes);
            if probe_ok {
                g.a.jcc(Cc::Ae, on);
                g.a.st_imm(m(RSP, STOPI), 1);
            } else {
                g.a.jcc(Cc::B, stop);
            }
            g.a.bind(on);
            g.a.cmp_m_i8(m(CPU, off_stop_io() as i32), 0);
            g.a.jcc(Cc::Ne, stop);
            g.a.lea(R11, m(DONE, crate::STRETCH_ROOM as i32));
            g.a.cmp_rm(R11, m(RSP, LIMIT));
            g.a.jcc(Cc::B, go);
        }
        g.a.bind(stop);
        g.exit_imm(pc0, 0);
        g.a.bind(go);
    }
    // the whole prefix must fit the call's limit, else back to Rust before running any of it
    {
        let fits = g.a.label();
        g.a.lea(R11, m(DONE, (insns(ops) + then.len() as u32) as i32));
        g.a.cmp_rm(R11, m(RSP, LIMIT));
        g.a.jcc(Cc::Be, fits);
        g.exit_imm(pc0, 0);
        g.a.bind(fits);
    }

    if !(0x0200_0000..0x0400_0000).contains(&pc0) {
        let off = pc0.wrapping_sub(mem.ram_base) as usize;
        let len = ops.iter().chain(then).map(|op| op.len as usize).sum::<usize>() + 6;
        let len = len.min((mem.ram_len as usize).checked_sub(off)?);
        // SAFETY: jit_mem provides a live RAM allocation, and the range is checked above.
        let bytes = unsafe { std::slice::from_raw_parts(mem.ram.add(off), len) }.into();
        guards.push(Box::new(RamGuard::new(pc0, bytes)));
        let guard = guards.last_mut().unwrap().as_mut() as *mut RamGuard as u64;
        let valid = g.a.label();
        // no code word written since the snapshot was last found current: no call
        g.a.ld64(R11, m(CTX, OFF_VER as i32));
        g.a.mov_ri64(RSI, guard);
        g.a.cmp_rm64(R11, m(RSI, 0));
        g.a.jcc(Cc::E, valid);
        g.a.mov_rr64(RDI, CTX);
        g.call(h_ram_ok::<B> as *const () as u64, 2);
        g.a.test_rr(RAX, RAX);
        g.a.jcc(Cc::Ne, valid);
        g.exit_imm(pc0, 0);
        g.a.bind(valid);
    }
    if let Some(l) = probe_l {
        g.a.cmp_m_i8(m(RSP, STOPI), 0);
        g.a.jcc(Cc::Ne, l);
    }

    emit_ops::<B>(&mut g, ops, swaps, then, pc0, profile, false);
    if let Some(l) = probe_l {
        // the copy for a stop pc inside the block: which instruction it is (`STOPI`), else
        // leave as before
        g.a.bind(l);
        g.probe_copy = Some(insns(ops));
        let start = g.a.label();
        g.a.ld(R11, m(CPU, off_stop_pc() as i32));
        let mut q = pc0;
        for (i, op) in ops.iter().enumerate() {
            if i > 0 {
                let next = g.a.label();
                g.a.alu_ri(Alu::Cmp, R11, q);
                g.a.jcc(Cc::Ne, next);
                g.a.st_imm(m(RSP, STOPI), i as u32);
                g.a.jmp(start);
                g.a.bind(next);
            }
            q += op.len as u32;
        }
        g.exit_imm(pc0, 0);
        g.a.bind(start);
        emit_ops::<B>(&mut g, ops, swaps, then, pc0, profile, true);
    }
    g.a.bind(exit);
    g.a.alu_ri64(Alu::Add, RSP, FRAME as i8);
    if WIN64_JIT_ABI {
        g.a.pop(RSI);
        g.a.pop(RDI);
    }
    for r in [R15, R14, R13, R12, RBP, RBX] {
        g.a.pop(r);
    }
    g.a.ret();
    #[cfg(feature = "detail-profile")]
    crate::detail_profile::emission(pc0, stops.is_some(), probe_ok, insns(ops) + then.len() as u32, g.a.here(), g.traffic);
    Some((g.a.finish(), body))
}
