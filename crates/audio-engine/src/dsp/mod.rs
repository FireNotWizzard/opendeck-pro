//! Briques DSP élémentaires, toutes sans allocation pendant le traitement.

pub mod eq;
pub mod filter;
pub mod interp;
pub mod limiter;
pub mod loudness;
pub mod reverb;
pub mod smooth;

pub use eq::{Biquad, BiquadCoef, Isolator3};
pub use filter::{Svf, SvfMode};
pub use smooth::Smoothed;

/// Remplace toute valeur non finie ou démesurée pour qu'un NaN ne se propage jamais.
#[inline(always)]
pub fn sane(x: f32) -> f32 {
    if x.is_finite() { x.clamp(-16.0, 16.0) } else { 0.0 }
}

#[inline(always)]
pub fn sane_frame(f: [f32; 2]) -> [f32; 2] {
    [sane(f[0]), sane(f[1])]
}

#[inline(always)]
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[inline(always)]
pub fn lin_to_db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// Saturation douce bornée à ±1, transparente à faible niveau.
#[inline(always)]
pub fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Met à zéro les nombres dénormalisés le temps d'un rappel audio : sans cela, les queues de
/// réverbération et de filtre peuvent multiplier par dix le coût d'un bloc.
pub struct FlushDenormals {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    saved: u64,
}

impl FlushDenormals {
    #[inline]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let mut saved: u32 = 0;
            // SAFETY: lecture puis écriture de MXCSR, restauré à la sortie ; bits 15 (FTZ) et 6 (DAZ).
            unsafe {
                std::arch::asm!("stmxcsr [{}]", in(reg) &mut saved, options(nostack, preserves_flags));
                let on = saved | 0x8040;
                std::arch::asm!("ldmxcsr [{}]", in(reg) &on, options(nostack, preserves_flags, readonly));
            }
            Self { saved: saved as u64 }
        }
        #[cfg(target_arch = "aarch64")]
        {
            let saved: u64;
            // SAFETY: FPCR est propre au fil courant et restauré à la sortie ; bit 24 = FZ.
            unsafe {
                std::arch::asm!("mrs {}, fpcr", out(reg) saved, options(nomem, nostack, preserves_flags));
                std::arch::asm!("msr fpcr, {}", in(reg) saved | (1 << 24), options(nomem, nostack, preserves_flags));
            }
            Self { saved }
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        Self {}
    }
}

impl Drop for FlushDenormals {
    #[inline]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        {
            let v = self.saved as u32;
            // SAFETY: restaure la valeur lue dans `new`.
            unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &v, options(nostack, preserves_flags, readonly)) };
        }
        #[cfg(target_arch = "aarch64")]
        // SAFETY: restaure la valeur lue dans `new`.
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) self.saved, options(nomem, nostack, preserves_flags))
        };
    }
}
