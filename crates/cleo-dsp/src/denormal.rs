#![expect(
    unsafe_code,
    reason = "flush-to-zero is set in the floating-point control register by asm"
)]

use std::arch::asm;
use std::marker::PhantomData;

/// Flush-to-zero and denormals-are-zero on this thread while it lives: the control register as it
/// was comes back when it drops.
#[derive(Debug)]
pub struct DenormalGuard {
    saved: Register,
    // The register is the thread's: the guard must drop on the thread that made it.
    not_send: PhantomData<*const ()>,
}

impl Default for DenormalGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl DenormalGuard {
    pub fn new() -> Self {
        let saved = read();
        write(saved | FLUSH_BITS);
        Self {
            saved,
            not_send: PhantomData,
        }
    }
}

impl Drop for DenormalGuard {
    fn drop(&mut self) {
        write(self.saved);
    }
}

#[cfg(target_arch = "x86_64")]
type Register = u32;
// MXCSR's FTZ (bit 15) and DAZ (bit 6).
#[cfg(target_arch = "x86_64")]
const FLUSH_BITS: Register = (1 << 15) | (1 << 6);

#[cfg(target_arch = "x86_64")]
fn read() -> Register {
    let mut csr: Register = 0;
    // SAFETY: stmxcsr stores the register to the local it is given and changes nothing else.
    unsafe { asm!("stmxcsr [{}]", in(reg) &raw mut csr, options(nostack, preserves_flags)) };
    csr
}

#[cfg(target_arch = "x86_64")]
fn write(csr: Register) {
    // SAFETY: ldmxcsr loads a value read from the register with only its flush bits changed.
    unsafe {
        asm!("ldmxcsr [{}]", in(reg) &raw const csr, options(nostack, preserves_flags, readonly));
    }
}

#[cfg(target_arch = "aarch64")]
type Register = u64;
// FPCR's FZ (bit 24), which flushes inputs and outputs alike.
#[cfg(target_arch = "aarch64")]
const FLUSH_BITS: Register = 1 << 24;

#[cfg(target_arch = "aarch64")]
fn read() -> Register {
    let fpcr: Register;
    // SAFETY: reading FPCR has no effect.
    unsafe { asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack, preserves_flags)) };
    fpcr
}

#[cfg(target_arch = "aarch64")]
fn write(fpcr: Register) {
    // SAFETY: the value was read from FPCR with only its flush bit changed.
    unsafe { asm!("msr fpcr, {}", in(reg) fpcr, options(nomem, nostack, preserves_flags)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;

    fn products() -> (f32, f64) {
        (
            black_box(1e-30_f32) * black_box(1e-10_f32),
            black_box(1e-300) * black_box(1e-10),
        )
    }

    #[test]
    fn a_denormal_product_is_zero_while_the_guard_lives() {
        assert_ne!(products(), (0.0, 0.0), "denormals already flushed");
        let guard = DenormalGuard::new();
        assert_eq!(products(), (0.0, 0.0));
        drop(guard);
        let (single, double) = products();
        assert!(
            single.is_subnormal() && double.is_subnormal(),
            "{single:e} {double:e}"
        );
    }
}
