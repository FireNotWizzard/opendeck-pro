//! Time-stretch et transposition stéréo basés sur Signalsmith Stretch 1.3.2 (MIT, sources dans `vendor/`).
//!
//! Après construction, aucune méthode n'alloue : les tampons C++ sont dimensionnés une fois
//! pour des vitesses de lecture allant jusqu'à [`MAX_RATE`].

use std::ffi::c_int;
use std::ptr::NonNull;

/// Vitesse de lecture maximale prise en charge sans réallocation interne.
pub const MAX_RATE: f32 = 4.0;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn odp_stretch_new(block: c_int, interval: c_int, split: c_int) -> *mut Raw;
    fn odp_stretch_free(s: *mut Raw);
    fn odp_stretch_reset(s: *mut Raw);
    fn odp_stretch_input_latency(s: *const Raw) -> c_int;
    fn odp_stretch_output_latency(s: *const Raw) -> c_int;
    fn odp_stretch_seek_length(s: *const Raw, rate: f32) -> c_int;
    fn odp_stretch_transpose(s: *mut Raw, factor: f32, tonality_limit: f32);
    fn odp_stretch_formant(s: *mut Raw, factor: f32, compensate: c_int);
    fn odp_stretch_output_seek(s: *mut Raw, l: *const f32, r: *const f32, len: c_int);
    fn odp_stretch_process(
        s: *mut Raw,
        il: *const f32,
        ir: *const f32,
        in_len: c_int,
        ol: *mut f32,
        or: *mut f32,
        out_len: c_int,
    );
}

/// Processeur stéréo de time-stretch.
pub struct Stretch {
    raw: NonNull<Raw>,
    input_latency: usize,
    output_latency: usize,
}

// SAFETY: l'objet C++ ne possède que ses propres tampons et n'utilise aucun état de thread ;
// l'accès exclusif est garanti par `&mut self`.
unsafe impl Send for Stretch {}

impl Stretch {
    /// Crée un processeur. `sample_rate` fixe la taille d'analyse (100 ms / 25 ms) ;
    /// le calcul est réparti sur l'intervalle pour lisser la charge du thread audio.
    pub fn new(sample_rate: u32) -> Option<Self> {
        let sr = sample_rate.clamp(8_000, 384_000) as f32;
        let block = (sr * 0.10) as c_int;
        let interval = (sr * 0.025) as c_int;
        // SAFETY: paramètres strictement positifs ; un échec renvoie un pointeur nul.
        let raw = NonNull::new(unsafe { odp_stretch_new(block, interval, 1) })?;
        // SAFETY: `raw` vient d'être créé et est valide.
        let (i, o) = unsafe { (odp_stretch_input_latency(raw.as_ptr()), odp_stretch_output_latency(raw.as_ptr())) };
        Some(Self { raw, input_latency: i.max(0) as usize, output_latency: o.max(0) as usize })
    }

    pub fn input_latency(&self) -> usize {
        self.input_latency
    }

    pub fn output_latency(&self) -> usize {
        self.output_latency
    }

    /// Nombre d'échantillons source à fournir à [`Self::seek`] pour la vitesse donnée.
    pub fn seek_length(&self, rate: f32) -> usize {
        let rate = rate.clamp(0.0, MAX_RATE);
        // SAFETY: `raw` est valide pendant toute la vie de `self`.
        unsafe { odp_stretch_seek_length(self.raw.as_ptr(), rate).max(0) as usize }
    }

    /// Longueur maximale renvoyée par [`Self::seek_length`], pour dimensionner les tampons.
    pub fn max_seek_length(&self) -> usize {
        self.seek_length(MAX_RATE)
    }

    pub fn reset(&mut self) {
        // SAFETY: `raw` est valide.
        unsafe { odp_stretch_reset(self.raw.as_ptr()) }
    }

    /// Facteur de transposition fréquentielle ; `tonality_limit_hz` préserve le timbre au-delà.
    pub fn set_transpose(&mut self, factor: f32, tonality_limit_hz: f32, sample_rate: f32) {
        let factor = if factor.is_finite() { factor.clamp(0.125, 8.0) } else { 1.0 };
        // SAFETY: `raw` est valide.
        unsafe { odp_stretch_transpose(self.raw.as_ptr(), factor, tonality_limit_hz / sample_rate) }
    }

    /// Correction de formants (voix plus naturelle lors d'une transposition).
    pub fn set_formant(&mut self, factor: f32, compensate_pitch: bool) {
        // SAFETY: `raw` est valide.
        unsafe { odp_stretch_formant(self.raw.as_ptr(), factor.clamp(0.25, 4.0), compensate_pitch as c_int) }
    }

    /// Repositionne la lecture : la prochaine sortie sera alignée sur le début de l'entrée fournie.
    /// L'entrée doit contenir [`Self::seek_length`] échantillons par canal.
    pub fn seek(&mut self, left: &[f32], right: &[f32]) {
        let len = left.len().min(right.len()).min(self.max_seek_length());
        // SAFETY: les deux tranches contiennent au moins `len` échantillons.
        unsafe { odp_stretch_output_seek(self.raw.as_ptr(), left.as_ptr(), right.as_ptr(), len as c_int) }
    }

    /// Transforme `in_l/in_r` en `out_l/out_r` ; le rapport des longueurs fixe la vitesse.
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        let n_in = in_l.len().min(in_r.len());
        let n_out = out_l.len().min(out_r.len());
        if n_out == 0 {
            return;
        }
        // SAFETY: toutes les longueurs passées sont bornées par celles des tranches.
        unsafe {
            odp_stretch_process(
                self.raw.as_ptr(),
                in_l.as_ptr(),
                in_r.as_ptr(),
                n_in as c_int,
                out_l.as_mut_ptr(),
                out_r.as_mut_ptr(),
                n_out as c_int,
            )
        }
    }
}

impl Drop for Stretch {
    fn drop(&mut self) {
        // SAFETY: `raw` n'est libéré qu'une fois, ici.
        unsafe { odp_stretch_free(self.raw.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, sr: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (std::f32::consts::TAU * freq * i as f32 / sr).sin() * 0.5).collect()
    }

    /// Puissance à une fréquence donnée (Goertzel), normalisée en amplitude.
    fn amp_at(x: &[f32], freq: f64, sr: f64) -> f64 {
        let w = std::f64::consts::TAU * freq / sr;
        let (mut re, mut im, mut norm) = (0.0, 0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
            re += v as f64 * h * (w * i as f64).cos();
            im += v as f64 * h * (w * i as f64).sin();
            norm += h;
        }
        2.0 * (re * re + im * im).sqrt() / norm
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Fréquence moyenne par passages à zéro interpolés.
    fn zero_cross_freq(x: &[f32], sr: f64) -> f64 {
        let mut crossings = Vec::new();
        for i in 1..x.len() {
            if x[i - 1] <= 0.0 && x[i] > 0.0 {
                crossings.push(i as f64 - 1.0 + (-x[i - 1] / (x[i] - x[i - 1])) as f64);
            }
        }
        (crossings.len() - 1) as f64 * sr / (crossings[crossings.len() - 1] - crossings[0])
    }

    fn stretch_all(rate: f32, transpose: f32) -> Vec<f32> {
        let sr = 48_000.0;
        let src = sine(440.0, sr, 48_000 * 4);
        let mut s = Stretch::new(sr as u32).unwrap();
        s.set_transpose(transpose, 0.0, sr);
        let seek = s.seek_length(rate);
        s.seek(&src[..seek], &src[..seek]);
        let mut pos = seek as f64;
        let mut out = Vec::new();
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        while pos + 1024.0 < src.len() as f64 && out.len() < 96_000 {
            let next = pos + 256.0 * rate as f64;
            let (a, b) = (pos as usize, next as usize);
            s.process(&src[a..b], &src[a..b], &mut l, &mut r);
            let drift = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(drift < 0.01, "l'image stéréo doit rester centrée (écart {drift})");
            out.extend_from_slice(&l);
            pos = next;
        }
        out
    }

    #[test]
    fn keylock_keeps_pitch_at_every_tempo() {
        for rate in [0.5, 0.84, 1.0, 1.08, 1.5, 2.0] {
            let out = stretch_all(rate, 1.0);
            let y = &out[8192..out.len().min(8192 + 48_000)];
            let (f, level) =
                (zero_cross_freq(y, 48_000.0), 20.0 * (rms(y) / rms(&sine(440.0, 48_000.0, 48_000))).log10());
            println!("tempo x{rate}: {f:.2} Hz, {level:+.2} dB");
            assert!((1200.0 * (f / 440.0).log2()).abs() < 3.0, "tempo x{rate}: {f} Hz");
            assert!(level.abs() < 1.0, "tempo x{rate}: niveau {level:+.2} dB");
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 0.75));
        }
    }

    #[test]
    fn transpose_moves_pitch_not_tempo() {
        for semis in [-12.0f32, -5.0, 3.0, 7.0, 12.0] {
            let f = 2f32.powf(semis / 12.0);
            let out = stretch_all(1.0, f);
            let y = &out[8192..8192 + 48_000];
            let target = 440.0 * f as f64;
            let (got, level) =
                (zero_cross_freq(y, 48_000.0), 20.0 * (rms(y) / rms(&sine(440.0, 48_000.0, 48_000))).log10());
            println!("{semis:+} demi-tons: {got:.2} Hz (cible {target:.2}), {level:+.2} dB");
            assert!((1200.0 * (got / target).log2()).abs() < 10.0, "{semis} demi-tons: {got} Hz");
            assert!(level.abs() < 1.5, "{semis} demi-tons: niveau {level:+.2} dB");
            assert!(amp_at(y, 440.0, 48_000.0) < 0.02);
        }
    }

    #[test]
    fn total_harmonic_distortion_is_low() {
        let out = stretch_all(1.06, 1.0);
        let y = &out[8192..8192 + 48_000];
        let fund = amp_at(y, 440.0, 48_000.0);
        let harm: f64 = (2..=10).map(|k| amp_at(y, 440.0 * k as f64, 48_000.0).powi(2)).sum::<f64>().sqrt();
        let thd = harm / fund;
        assert!(thd < 0.005, "THD = {:.4} %", thd * 100.0);
    }

    #[test]
    fn seek_aligns_output_with_input() {
        let sr = 48_000.0;
        let mut src = vec![0.0f32; 48_000];
        for (i, v) in src.iter_mut().enumerate().skip(9_600).take(2_400) {
            *v = (std::f32::consts::TAU * 1_000.0 * i as f32 / sr).sin() * 0.8;
        }
        let mut s = Stretch::new(48_000).unwrap();
        let seek = s.seek_length(1.0);
        s.seek(&src[..seek], &src[..seek]);
        let mut out = Vec::new();
        let (mut l, mut r) = ([0.0f32; 128], [0.0f32; 128]);
        let mut p = seek;
        while p + 128 < src.len() {
            s.process(&src[p..p + 128], &src[p..p + 128], &mut l, &mut r);
            out.extend_from_slice(&l);
            p += 128;
        }
        // Le centre d'énergie de la salve doit rester à ±3 ms de sa position source.
        let (mut e, mut m) = (0.0f64, 0.0f64);
        for (i, v) in out.iter().enumerate() {
            let p = (*v as f64).powi(2);
            e += p;
            m += p * i as f64;
        }
        let centre = m / e;
        assert!((centre - 10_800.0).abs() < 144.0, "centre = {centre}");
    }
}
