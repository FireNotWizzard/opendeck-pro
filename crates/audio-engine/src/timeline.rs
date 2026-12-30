//! Studio timeline : rendu hors ligne d'un mix multi-pistes avec automation.

use std::sync::Arc;

use opendeck_stretch::Stretch;
use serde::{Deserialize, Serialize};

use crate::buffer::TrackBuffer;
use crate::dsp::interp::{Interp, TAPS};
use crate::dsp::limiter::Limiter;
use crate::dsp::{Isolator3, Svf, db_to_lin};
use crate::fx::{FxCtx, FxSetup, FxUnit, color_filter};
use crate::recorder::Marker;
use crate::stemset::StemSet;
use crate::{Frame, NUM_STEMS};

/// Point d'automation : `t` en secondes depuis le début du clip sur la timeline.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub t: f64,
    pub v: f32,
}

/// Courbe d'automation linéaire par morceaux ; vide = valeur par défaut.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Curve(pub Vec<Point>);

impl Curve {
    pub fn at(&self, t: f64, default: f32) -> f32 {
        let p = &self.0;
        match p.partition_point(|x| x.t <= t) {
            0 => p.first().map_or(default, |x| x.v),
            i if i == p.len() => p[i - 1].v,
            i => {
                let (a, b) = (p[i - 1], p[i]);
                let d = b.t - a.t;
                if d <= 1e-9 { b.v } else { a.v + (b.v - a.v) * ((t - a.t) / d) as f32 }
            }
        }
    }

    fn sanitize(&mut self, lo: f32, hi: f32) {
        self.0.retain(|p| p.t.is_finite() && p.v.is_finite());
        self.0.truncate(10_000);
        self.0.sort_by(|a, b| a.t.total_cmp(&b.t));
        self.0.iter_mut().for_each(|p| p.v = p.v.clamp(lo, hi));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Automation {
    /// 0..1,5 (1 = 0 dB).
    pub volume: Curve,
    /// Isolateur : 0 = coupé, 1 = neutre, 2 = +6 dB.
    pub low: Curve,
    pub mid: Curve,
    pub high: Curve,
    /// -1 coupe-haut, +1 coupe-bas.
    pub filter: Curve,
    pub fx_wet: Curve,
    /// Gains des stems (voix, batterie, basse, mélodie, autre).
    pub stems: [Curve; NUM_STEMS],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    /// Identifiant du morceau dans la bibliothèque.
    pub track_id: i64,
    pub title: String,
    pub artist: String,
    pub lane: u8,
    /// Début sur la timeline, en secondes.
    pub start: f64,
    /// Portion du morceau, en secondes source.
    pub source_in: f64,
    pub source_out: f64,
    /// Vitesse de lecture (1 = tempo d'origine).
    pub rate: f64,
    pub key_shift: f32,
    pub gain_db: f32,
    /// Tempo d'origine, pour les effets synchronisés.
    pub bpm: f64,
    #[serde(default)]
    pub automation: Automation,
    #[serde(default)]
    pub fx: Option<FxSetup>,
}

impl Clip {
    /// Durée occupée sur la timeline.
    pub fn duration(&self) -> f64 {
        (self.source_out - self.source_in) / self.rate
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub name: String,
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub master_db: f32,
}

impl Project {
    /// Borne toutes les valeurs venant de l'interface ou d'un fichier.
    pub fn sanitized(mut self) -> Result<Self, String> {
        if self.clips.len() > 500 {
            return Err("trop de clips (500 maximum)".into());
        }
        self.master_db = if self.master_db.is_finite() { self.master_db.clamp(-24.0, 12.0) } else { 0.0 };
        for c in &mut self.clips {
            let ok = [c.start, c.source_in, c.source_out, c.rate, c.bpm].iter().all(|v| v.is_finite())
                && c.start >= 0.0
                && c.source_in >= 0.0
                && c.source_out > c.source_in;
            if !ok || c.start > 86_400.0 || c.source_out - c.source_in > 14_400.0 {
                return Err(format!("clip « {} » : position ou durée invalide", c.title));
            }
            c.rate = c.rate.clamp(0.25, 4.0);
            c.key_shift = if c.key_shift.is_finite() { c.key_shift.clamp(-12.0, 12.0) } else { 0.0 };
            c.gain_db = if c.gain_db.is_finite() { c.gain_db.clamp(-40.0, 18.0) } else { 0.0 };
            let a = &mut c.automation;
            a.volume.sanitize(0.0, 1.5);
            for k in [&mut a.low, &mut a.mid, &mut a.high] {
                k.sanitize(0.0, 2.0);
            }
            a.filter.sanitize(-1.0, 1.0);
            a.fx_wet.sanitize(0.0, 1.0);
            a.stems.iter_mut().for_each(|s| s.sanitize(0.0, 2.0));
        }
        self.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        Ok(self)
    }

    pub fn duration(&self) -> f64 {
        self.clips.iter().map(Clip::end).fold(0.0, f64::max)
    }

    /// Tracklist horodatée, dans l'ordre d'apparition.
    pub fn markers(&self) -> Vec<Marker> {
        let mut m: Vec<Marker> = self
            .clips
            .iter()
            .map(|c| Marker { sec: c.start, title: c.title.clone(), artist: c.artist.clone() })
            .collect();
        m.sort_by(|a, b| a.sec.total_cmp(&b.sec));
        m
    }

    /// Enchaîne deux clips : cale le tempo du second sur le premier, aligne le recouvrement sur
    /// `beats` temps et dessine une transition.
    pub fn auto_transition(&mut self, a: usize, b: usize, beats: f64, style: TransitionStyle) -> bool {
        if a == b || a >= self.clips.len() || b >= self.clips.len() || self.clips[a].bpm <= 0.0 {
            return false;
        }
        let (end_a, bpm) = (self.clips[a].end(), self.clips[a].bpm * self.clips[a].rate);
        let c = &mut self.clips[b];
        if c.bpm > 0.0 {
            let mut r = bpm / c.bpm;
            while r > std::f64::consts::SQRT_2 {
                r /= 2.0;
            }
            while r < std::f64::consts::FRAC_1_SQRT_2 {
                r *= 2.0;
            }
            c.rate = r;
        }
        let len = beats.clamp(1.0, 256.0) * 60.0 / bpm;
        let len = len.min(c.duration() * 0.9).min(self.clips[a].duration() * 0.9);
        let start = end_a - len;
        self.clips[b].start = start.max(self.clips[a].start);
        let from = self.clips[b].start - self.clips[a].start;
        let da = self.clips[a].duration();
        let pt = |t: f64, v: f32| Point { t, v };
        let keep_before = |c: &mut Curve, t: f64, v: f32| {
            c.0.retain(|p| p.t < t);
            if c.0.is_empty() {
                c.0.push(Point { t: 0.0, v });
            }
        };
        {
            let o = &mut self.clips[a].automation;
            keep_before(&mut o.volume, from, 1.0);
            match style {
                TransitionStyle::Crossfade => o.volume.0.extend([pt(from, 1.0), pt(da, 0.0)]),
                TransitionStyle::BassSwap => {
                    keep_before(&mut o.low, from, 1.0);
                    let mid = from + len * 0.5;
                    o.low.0.extend([pt(from, 1.0), pt(mid - 0.02, 1.0), pt(mid, 0.0), pt(da, 0.0)]);
                    o.volume.0.extend([pt(from + len * 0.75, 1.0), pt(da, 0.0)]);
                }
                TransitionStyle::Filter => {
                    keep_before(&mut o.filter, from, 0.0);
                    o.filter.0.extend([pt(from, 0.0), pt(da, 0.85)]);
                    o.volume.0.extend([pt(from + len * 0.6, 1.0), pt(da, 0.0)]);
                }
                TransitionStyle::StemBlend => {
                    for s in &mut o.stems {
                        keep_before(s, from, 1.0);
                    }
                    let q = |k: f64| from + len * k;
                    o.stems[crate::stemset::VOCALS].0.extend([pt(q(0.0), 1.0), pt(q(0.25), 0.0)]);
                    o.stems[crate::stemset::BASS].0.extend([pt(q(0.45), 1.0), pt(q(0.5), 0.0)]);
                    o.stems[crate::stemset::DRUMS].0.extend([pt(q(0.7), 1.0), pt(q(0.75), 0.0)]);
                    o.volume.0.extend([pt(q(0.75), 1.0), pt(da, 0.0)]);
                }
            }
        }
        let i = &mut self.clips[b].automation;
        let after = |c: &mut Curve, t: f64| c.0.retain(|p| p.t > t);
        after(&mut i.volume, len);
        match style {
            TransitionStyle::Crossfade => i.volume.0.splice(0..0, [pt(0.0, 0.0), pt(len, 1.0)]).for_each(drop),
            TransitionStyle::BassSwap => {
                after(&mut i.low, len);
                i.volume.0.splice(0..0, [pt(0.0, 0.0), pt(len * 0.25, 1.0)]).for_each(drop);
                i.low.0.splice(0..0, [pt(0.0, 0.0), pt(len * 0.5 - 0.02, 0.0), pt(len * 0.5, 1.0)]).for_each(drop);
            }
            TransitionStyle::Filter => {
                after(&mut i.filter, len);
                i.volume.0.splice(0..0, [pt(0.0, 0.0), pt(len * 0.3, 1.0)]).for_each(drop);
                i.filter.0.splice(0..0, [pt(0.0, -0.8), pt(len * 0.8, 0.0)]).for_each(drop);
            }
            TransitionStyle::StemBlend => {
                for s in &mut i.stems {
                    after(s, len);
                }
                i.volume.0.splice(0..0, [pt(0.0, 0.0), pt(len * 0.1, 1.0)]).for_each(drop);
                for (s, at) in [(crate::stemset::BASS, 0.5), (crate::stemset::VOCALS, 0.75)] {
                    i.stems[s]
                        .0
                        .splice(0..0, [pt(0.0, 0.0), pt(len * (at - 0.05), 0.0), pt(len * at, 1.0)])
                        .for_each(drop);
                }
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionStyle {
    Crossfade,
    BassSwap,
    Filter,
    StemBlend,
}

/// Audio d'un clip fourni au moteur de rendu.
#[derive(Clone)]
pub struct ClipAudio {
    pub audio: Arc<TrackBuffer>,
    pub stems: Option<Arc<StemSet>>,
}

struct Voice {
    clip: Clip,
    src: ClipAudio,
    interp: Interp,
    stretch: Option<Stretch>,
    feed: i64,
    consumed: f64,
    seeked: bool,
    eq: Isolator3,
    svf: Svf,
    fx: Option<FxUnit>,
    last: [f32; 5],
    stem_last: [f32; NUM_STEMS],
    tick: u64,
}

const BLOCK: usize = 128;

/// Rendu hors ligne, bloc par bloc. Les morceaux ne sont chargés que lorsque la tête s'approche.
pub struct Renderer<'a> {
    sr: u32,
    project: Project,
    loader: Box<dyn FnMut(&Clip) -> Result<ClipAudio, String> + Send + 'a>,
    pos: u64,
    next_clip: usize,
    voices: Vec<Voice>,
    limiter: Limiter,
    end: u64,
}

impl<'a> Renderer<'a> {
    pub fn new(
        project: Project,
        sr: u32,
        start_sec: f64,
        loader: impl FnMut(&Clip) -> Result<ClipAudio, String> + Send + 'a,
    ) -> Result<Self, String> {
        let project = project.sanitized()?;
        let limiter = Limiter::new(sr as f32, -0.3);
        let end = (project.duration() * sr as f64).ceil() as u64 + limiter.latency() as u64;
        Ok(Self {
            sr,
            project,
            loader: Box::new(loader),
            pos: (start_sec.max(0.0) * sr as f64) as u64,
            next_clip: 0,
            voices: Vec::new(),
            limiter,
            end,
        })
    }

    pub fn total_frames(&self) -> u64 {
        self.end
    }

    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Rend jusqu'à `out.len()` trames ; renvoie 0 à la fin du mix.
    pub fn render(&mut self, out: &mut [Frame]) -> Result<usize, String> {
        let total = (self.end.saturating_sub(self.pos) as usize).min(out.len());
        let mut done = 0;
        while done < total {
            let n = (total - done).min(BLOCK);
            self.block(&mut out[done..done + n])?;
            done += n;
        }
        Ok(total)
    }

    fn block(&mut self, out: &mut [Frame]) -> Result<(), String> {
        let sr = self.sr as f64;
        let n = out.len();
        let t0 = self.pos as f64 / sr;
        let t1 = (self.pos + n as u64) as f64 / sr;
        while self.next_clip < self.project.clips.len() && self.project.clips[self.next_clip].start < t1 {
            let clip = self.project.clips[self.next_clip].clone();
            self.next_clip += 1;
            if clip.end() > t0 {
                let src = (self.loader)(&clip)?;
                self.voices.push(Voice::new(clip, src, self.sr));
            }
        }
        out.fill([0.0; 2]);
        for v in &mut self.voices {
            v.render(out, self.pos, sr);
        }
        self.voices.retain(|v| v.clip.end() > t1);
        let g = db_to_lin(self.project.master_db);
        for f in out.iter_mut() {
            *f = self.limiter.process([f[0] * g, f[1] * g]);
        }
        self.pos += n as u64;
        Ok(())
    }
}

impl Voice {
    fn new(clip: Clip, src: ClipAudio, sr: u32) -> Self {
        let srf = sr as f32;
        let needs = (clip.rate - 1.0).abs() > 1e-6 || clip.key_shift != 0.0;
        let stretch = if needs { Stretch::new(sr) } else { None }.map(|mut s| {
            s.set_transpose(2f32.powf(clip.key_shift / 12.0), 8_000.0, srf);
            s.set_formant(1.0, clip.key_shift != 0.0);
            s
        });
        let fx = clip.fx.map(|f| {
            let mut u = FxUnit::new(srf);
            u.load(f);
            u.set_enabled(true);
            u
        });
        let a = &clip.automation;
        let last =
            [a.volume.at(0.0, 1.0), a.low.at(0.0, 1.0), a.mid.at(0.0, 1.0), a.high.at(0.0, 1.0), a.filter.at(0.0, 0.0)];
        let stem_last = std::array::from_fn(|i| a.stems[i].at(0.0, 1.0));
        Self {
            clip,
            src,
            interp: Interp::new(),
            stretch,
            feed: 0,
            consumed: 0.0,
            seeked: false,
            eq: Isolator3::new(srf),
            svf: Svf::new(srf),
            fx,
            last,
            stem_last,
            tick: 0,
        }
    }

    /// Lit une trame source en appliquant les gains de stems.
    fn source(&self, pos: f64, stems: &[f32; NUM_STEMS]) -> Frame {
        let i = pos.floor();
        let frac = (pos - i) as f32;
        let fetch = |b: &TrackBuffer| {
            if frac == 0.0 {
                b.frame(i as isize)
            } else {
                let mut w = [[0.0; 2]; TAPS];
                b.window(i as isize, &mut w);
                self.interp.eval(&w, frac, 0)
            }
        };
        match &self.src.stems {
            Some(set) if stems.iter().any(|g| *g != 1.0) && set.is_ready_at(i as isize) => {
                let mut y = [0.0; 2];
                for (s, g) in set.stems.iter().zip(stems) {
                    if *g > 0.0 {
                        let f = fetch(s);
                        y[0] += f[0] * g;
                        y[1] += f[1] * g;
                    }
                }
                y
            }
            _ => fetch(&self.src.audio),
        }
    }

    fn render(&mut self, out: &mut [Frame], pos: u64, sr: f64) {
        let start = (self.clip.start * sr).round() as i64;
        let end = (self.clip.end() * sr).round() as i64;
        let p = pos as i64;
        let from = (start - p).clamp(0, out.len() as i64) as usize;
        let to = (end - p).clamp(0, out.len() as i64) as usize;
        if to <= from {
            return;
        }
        let n = to - from;
        // Temps local au début et à la fin du bloc, pour interpoler l'automation.
        let local = (p + from as i64 - start) as f64;
        let t1 = (local + n as f64) / sr;
        let a = &self.clip.automation;
        let next =
            [a.volume.at(t1, 1.0), a.low.at(t1, 1.0), a.mid.at(t1, 1.0), a.high.at(t1, 1.0), a.filter.at(t1, 0.0)];
        let stems: [f32; NUM_STEMS] = std::array::from_fn(|i| a.stems[i].at(t1, 1.0));
        if let Some(fx) = self.fx.as_mut().filter(|_| !a.fx_wet.0.is_empty()) {
            fx.set_wet(a.fx_wet.at(t1, 0.5));
        }
        let stem_mid: [f32; NUM_STEMS] = std::array::from_fn(|i| (self.stem_last[i] + stems[i]) * 0.5);
        let rate = self.clip.rate;
        let base = self.clip.source_in * sr;
        let mut buf = [[0.0f32; 2]; BLOCK];
        if let Some(mut st) = self.stretch.take() {
            let read = |v: &Voice, at: i64, k: usize| -> (Vec<f32>, Vec<f32>) {
                (0..k).map(|i| v.source((at + i as i64) as f64, &stem_mid)).map(|f| (f[0], f[1])).unzip()
            };
            if !self.seeked {
                self.seeked = true;
                let at = (base + local * rate).round() as i64;
                let len = st.seek_length(rate as f32);
                let (l, r) = read(self, at, len);
                st.seek(&l, &r);
                self.feed = at + len as i64;
                self.consumed = 0.0;
            }
            self.consumed += n as f64 * rate;
            let k = self.consumed.floor() as usize;
            self.consumed -= k as f64;
            let (l, r) = read(self, self.feed, k);
            self.feed += k as i64;
            let (mut ol, mut or) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
            st.process(&l, &r, &mut ol[..n], &mut or[..n]);
            for i in 0..n {
                buf[i] = [ol[i], or[i]];
            }
            self.stretch = Some(st);
        } else {
            for (i, b) in buf[..n].iter_mut().enumerate() {
                *b = self.source(base.round() + local + i as f64, &stem_mid);
            }
        }
        let g = db_to_lin(self.clip.gain_db);
        let fade = (sr * 0.004) as i64;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let v: [f32; 5] = std::array::from_fn(|k| self.last[k] + (next[k] - self.last[k]) * t);
            let x = [buf[i][0] * g, buf[i][1] * g];
            let x = self.eq.process(x, [v[1], v[2], v[3]]);
            self.tick += 1;
            let x = color_filter(&mut self.svf, x, v[4], 1.6, self.tick);
            // Micro-fondus aux bords du clip.
            let k = local as i64 + i as i64;
            let edge = ((k.min(end - start - k)) as f32 / fade as f32).clamp(0.0, 1.0);
            buf[i] = [x[0] * v[0] * edge, x[1] * v[0] * edge];
        }
        if let Some(fx) = &mut self.fx {
            let bpm = (self.clip.bpm * rate).max(20.0);
            let ctx = FxCtx { bpm: bpm as f32, beat: local / sr * bpm / 60.0, beats_per_sample: bpm / 60.0 / sr };
            fx.process(&mut buf[..n], &ctx);
        }
        for (o, b) in out[from..to].iter_mut().zip(&buf[..n]) {
            o[0] += b[0];
            o[1] += b[1];
        }
        self.last = next;
        self.stem_last = stems;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::groove;

    fn clip(id: i64, start: f64, secs: f64, bpm: f64) -> Clip {
        Clip {
            id: format!("c{id}"),
            track_id: id,
            title: format!("T{id}"),
            artist: "A".into(),
            lane: (id % 2) as u8,
            start,
            source_in: 0.0,
            source_out: secs,
            rate: 1.0,
            key_shift: 0.0,
            gain_db: 0.0,
            bpm,
            automation: Automation::default(),
            fx: None,
        }
    }

    fn render(p: Project) -> Vec<Frame> {
        let mut r = Renderer::new(p, 48_000, 0.0, |c| {
            Ok(ClipAudio {
                audio: Arc::new(TrackBuffer::from_frames(48_000, &groove(c.bpm, c.source_out, 48_000, 0.0, None))),
                stems: None,
            })
        })
        .unwrap();
        let mut out = vec![[0.0; 2]; r.total_frames() as usize + 500];
        let n = r.render(&mut out).unwrap();
        out.truncate(n);
        assert_eq!(r.render(&mut [[0.0; 2]; 64]).unwrap(), 0);
        out
    }

    fn rms(f: &[Frame]) -> f32 {
        (f.iter().map(|x| x[0] * x[0]).sum::<f32>() / f.len() as f32).sqrt()
    }

    #[test]
    fn curves_interpolate_and_clamp_at_the_edges() {
        let c = Curve(vec![Point { t: 1.0, v: 0.0 }, Point { t: 3.0, v: 1.0 }]);
        assert_eq!(c.at(0.0, 9.0), 0.0);
        assert_eq!(c.at(2.0, 9.0), 0.5);
        assert_eq!(c.at(8.0, 9.0), 1.0);
        assert_eq!(Curve::default().at(1.0, 0.7), 0.7);
    }

    #[test]
    fn volume_automation_is_applied() {
        let mut c = clip(1, 0.0, 8.0, 120.0);
        c.automation.volume =
            Curve(vec![Point { t: 0.0, v: 1.0 }, Point { t: 4.0, v: 1.0 }, Point { t: 4.01, v: 0.0 }]);
        let out = render(Project { name: "x".into(), clips: vec![c], master_db: 0.0 });
        assert!(rms(&out[..180_000]) > 0.05);
        assert!(rms(&out[200_000..380_000]) < 1e-5);
    }

    /// Égaliseur, filtre, effet et stems : chaque courbe laisse le début intact et change la suite dans le bon sens.
    #[test]
    fn every_automation_curve_reaches_the_sound() {
        const SR: u32 = 48_000;
        let n = SR as usize * 6;
        let tone = |f: f64| -> Vec<Frame> {
            (0..n).map(|i| [(std::f64::consts::TAU * f * i as f64 / SR as f64).sin() as f32 * 0.1; 2]).collect()
        };
        // Un son par stem, dans l'ordre voix, batterie, basse, mélodie, autre.
        let tones = [700.0, 1_000.0, 80.0, 1_500.0, 9_000.0];
        let set = Arc::new(StemSet::new(SR, n));
        let mut mix = vec![[0.0f32; 2]; n];
        for (s, f) in set.stems.iter().zip(tones) {
            let t = tone(f);
            for (i, c) in t.chunks(crate::buffer::CHUNK).enumerate() {
                s.publish(i, c);
            }
            s.finish(n);
            mix.iter_mut().zip(&t).for_each(|(m, x)| *m = [m[0] + x[0], m[1] + x[1]]);
        }
        let audio = Arc::new(TrackBuffer::from_frames(SR, &mix));
        let play = |a: Automation, fx: Option<FxSetup>| {
            let c = Clip { automation: a, fx, ..clip(1, 0.0, 6.0, 120.0) };
            let p = Project { name: "x".into(), clips: vec![c], master_db: 0.0 };
            let src = ClipAudio { audio: audio.clone(), stems: Some(set.clone()) };
            let mut r = Renderer::new(p, SR, 0.0, move |_| Ok(src.clone())).unwrap();
            let mut out = vec![[0.0; 2]; r.total_frames() as usize];
            r.render(&mut out).unwrap();
            out
        };
        // Niveau d'une fréquence sur une seconde.
        let level = |x: &[Frame], f: f64| {
            let (mut a, mut b) = (0.0, 0.0);
            for (i, v) in x[..SR as usize].iter().enumerate() {
                let w = std::f64::consts::TAU * f * i as f64 / SR as f64;
                a += v[0] as f64 * w.sin();
                b += v[0] as f64 * w.cos();
            }
            a.hypot(b)
        };
        let step = |from: f32, to: f32| Curve(vec![Point { t: 2.9, v: from }, Point { t: 3.0, v: to }]);
        let base = play(Automation::default(), None);
        let (early, late) = (SR as usize..SR as usize * 2, SR as usize * 4..SR as usize * 5);
        let check = |name: &str, out: &[Frame], tone: f64, kept: f64| {
            let ratio = |f: f64, r: &std::ops::Range<usize>| level(&out[r.clone()], f) / level(&base[r.clone()], f);
            assert!((0.9..1.1).contains(&ratio(tone, &early)), "{name} : début changé, {}", ratio(tone, &early));
            assert!(ratio(tone, &late) < 0.15, "{name} : {tone} Hz toujours là, {}", ratio(tone, &late));
            assert!(ratio(kept, &late) > 0.7, "{name} : {kept} Hz perdu, {}", ratio(kept, &late));
        };
        let cut = || step(1.0, 0.0);
        check("graves", &play(Automation { low: cut(), ..Default::default() }, None), 80.0, 1_000.0);
        check("médiums", &play(Automation { mid: cut(), ..Default::default() }, None), 1_000.0, 80.0);
        check("aigus", &play(Automation { high: cut(), ..Default::default() }, None), 9_000.0, 1_000.0);
        check("filtre", &play(Automation { filter: step(0.0, -0.8), ..Default::default() }, None), 9_000.0, 80.0);
        for (i, f) in tones.into_iter().enumerate() {
            let mut a = Automation::default();
            a.stems[i] = cut();
            check(&format!("stem {i}"), &play(a, None), f, tones[(i + 1) % 5]);
        }
        let low_pass = FxSetup { kind: crate::fx::FxKind::LowPass, params: [0.3, 0.2, 0.5], wet: 1.0, beats: 1.0 };
        check(
            "effet",
            &play(Automation { fx_wet: step(0.0, 1.0), ..Default::default() }, Some(low_pass)),
            9_000.0,
            80.0,
        );
    }

    #[test]
    fn transitions_beatmatch_and_overlap() {
        for style in
            [TransitionStyle::Crossfade, TransitionStyle::BassSwap, TransitionStyle::Filter, TransitionStyle::StemBlend]
        {
            let mut p = Project {
                name: "mix".into(),
                clips: vec![clip(1, 0.0, 16.0, 120.0), clip(2, 0.0, 16.0, 126.0)],
                master_db: 0.0,
            };
            assert!(p.auto_transition(0, 1, 8.0, style));
            assert!((p.clips[1].rate - 120.0 / 126.0).abs() < 1e-9);
            assert!((p.clips[1].start - 12.0).abs() < 1e-9);
            let total = p.duration();
            let out = render(p);
            assert!((out.len() as f64 / 48_000.0 - total).abs() < 0.02);
            // Ni trou ni saturation pendant la transition.
            for w in out[48_000 * 11..48_000 * 17].chunks(24_000) {
                assert!(rms(w) > 0.02, "{style:?}");
            }
            assert!(out.iter().flatten().all(|v| v.abs() <= 0.97));
        }
    }

    #[test]
    fn invalid_projects_are_rejected() {
        let mut c = clip(1, 0.0, 8.0, 120.0);
        c.start = f64::NAN;
        assert!(Project { name: String::new(), clips: vec![c], master_db: 0.0 }.sanitized().is_err());
    }
}
