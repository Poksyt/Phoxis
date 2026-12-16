//! Red text for MessageLogger's deleted messages, without a code block. Phoenix strips invisible characters before
//! drawing, so the marker is a style instead: each deleted line is sent to Discord's renderer as `__~~line~~__`
//! (underline + strikethrough, which nobody uses together). GPUI's line shaper (found by the installer) gets the
//! line's TextRuns as (ptr, len) in stack args 5 and 6, 0x90 bytes each: colour (Hsla, four f32) at 0, then
//! `underline: Option<..>` and `strikethrough: Option<..>` whose None is the byte 2 at 0x48 and 0x60. A run with both
//! set loses them and turns red. A small asm stub at the shaper's entry keeps all registers and stack arguments.
use std::sync::atomic::{AtomicUsize, Ordering};

const RUN_SIZE: usize = 0x90;
const RED: [f32; 4] = [0.0, 0.85, 0.6, 1.0]; // Vencord's deleted-message red, as Hsla
const UNDERLINE: usize = 0x48;
const STRIKE: usize = 0x60;
const NONE: u8 = 2;

/// One deleted line, marked for `colour`.
pub fn mark(line: &str) -> String {
    if line.trim().is_empty() { line.to_string() } else { format!("__~~{line}~~__") }
}

#[no_mangle]
static mut PHOXIS_SHAPE_TRAMP: usize = 0;
static ARMED: AtomicUsize = AtomicUsize::new(0);

std::arch::global_asm!(
    ".globl phoxis_shape_stub",
    "phoxis_shape_stub:",
    "push rcx", "push rdx", "push r8", "push r9",
    "sub rsp, 0x68",
    "movdqu [rsp+0x20], xmm0", "movdqu [rsp+0x30], xmm1", "movdqu [rsp+0x40], xmm2", "movdqu [rsp+0x50], xmm3",
    "lea rcx, [rsp+0x88]", // the caller's stack at entry: return address, shadow space, then args 5, 6
    "call {colour}",
    "movdqu xmm0, [rsp+0x20]", "movdqu xmm1, [rsp+0x30]", "movdqu xmm2, [rsp+0x40]", "movdqu xmm3, [rsp+0x50]",
    "add rsp, 0x68",
    "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + PHOXIS_SHAPE_TRAMP]",
    colour = sym colour,
);

extern "C" {
    fn phoxis_shape_stub();
}

extern "C" fn colour(entry: *const usize) {
    unsafe {
        let (runs, n) = (*entry.add(5) as *mut u8, *entry.add(6));
        if runs.is_null() || n > 4096 {
            return;
        }
        for i in 0..n {
            let r = runs.add(i * RUN_SIZE);
            if *r.add(UNDERLINE) != NONE && *r.add(STRIKE) != NONE {
                std::ptr::copy_nonoverlapping(RED.as_ptr(), r as *mut f32, 4);
                *r.add(UNDERLINE) = NONE;
                *r.add(STRIKE) = NONE;
            }
        }
    }
}

pub fn install(func: usize) {
    let p = unsafe { std::slice::from_raw_parts(func as *const u8, 27) };
    // push rbp, r15, r14, r13, r12, rsi, rdi, rbx; sub rsp, imm32; lea rbp, [rsp+imm32]
    let expected = [0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec];
    if p[..15] != expected || p[19..23] != [0x48, 0x8d, 0xac, 0x24] || ARMED.swap(1, Ordering::SeqCst) == 1 {
        crate::log("redtext: line shaper not recognised; deleted messages stay unmarked");
        return;
    }
    if let Some(t) = unsafe { crate::frames::hook_prologue(func, phoxis_shape_stub as *const () as usize, 27) } {
        unsafe { PHOXIS_SHAPE_TRAMP = t };
    }
}
