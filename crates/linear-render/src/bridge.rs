//! Resident pair workspace shared by preview and delivery. Keep edit coordinates immutable.
use super::*;
use crate::{
    compositor::Pixel,
    dissolve::{self, Bridge, Fields, Kind},
};
#[derive(Default)]
pub(super) struct Workspace {
    fx: crate::clip_fx::Scratch,
    history: crate::mosh::History,
    a: Vec<Pixel>,
    b: Vec<Pixel>,
    mix: Vec<Pixel>,
    fields: Fields,
    flow: crate::flow_bridge::MotionGrid,
}
impl Engine<'_> {
    pub(super) fn active_bridge(&self, f: u64) -> bool {
        self.style.bridges.iter().any(|b| b.active(b.a, f))
            || self.has_fx
                && self.tracks.iter().any(|track| {
                    let i = track.partition_point(|c| c.start_frame <= f);
                    i > 0 && {
                        let c = track[i - 1];
                        f < c.start_frame + c.frames
                            && self
                                .style
                                .layers
                                .get(&c.id)
                                .is_some_and(|l| l.stack.iter().any(|fx| fx.active()))
                    }
                })
    }
    pub(super) fn pair_frame(&mut self, f: u64, cancel: &dyn Fn() -> bool) -> Result<&Canvas> {
        let mut active = self.active_clips(f)?;
        for b in &self.style.bridges {
            if b.active(b.a, f) {
                for c in self
                    .tracks
                    .iter()
                    .flatten()
                    .filter(|c| c.id == b.a || c.id == b.b)
                {
                    if !active.iter().any(|v| v.id == c.id) {
                        active.push(c);
                    }
                }
            }
        }
        self.retain(&active);
        let (w, h) = (self.width as usize, self.height as usize);
        if self.canvas.is_none() {
            self.canvas = Some(Canvas::new(w, h)?)
        }
        let canvas = self.canvas.as_mut().unwrap();
        canvas.clear();
        let ws = &mut self.pair;
        for track in &self.tracks {
            let i = track.partition_point(|c| c.start_frame <= f);
            if i == 0 {
                continue;
            }
            let c = track[i - 1];
            if f >= c.start_frame + c.frames {
                continue;
            }
            let tr = self.style.bridges.iter().find(|b| b.active(c.id, f));
            let mut draw = |c: &Clip, at: u64, target: &mut Canvas, isolated: bool| -> Result<()> {
                if cancel() {
                    return Err("Frame cancelled".into());
                }
                let s = &self.sources[&c.asset_id];
                let profile = &self.p.profile;
                let local = at.saturating_sub(c.start_frame).min(c.frames - 1);
                let ticks = if at >= c.start_frame && at - c.start_frame < c.frames {
                    crate::retime::sample(profile, c, self.style.retime.get(&c.id), local)?
                } else {
                    u64::try_from(
                        c.source_start as i128 + profile.checked_samples_at(at)? as i128
                            - profile.checked_samples_at(c.start_frame)? as i128,
                    )?
                };
                let ordinal = s.ordinal(ticks)?;
                let l = self.style.layers.get(&c.id).unwrap_or(&self.default_layer);
                if compositor::animated(
                    &l.opacity_keys,
                    local.saturating_add(l.key_offsets[4]),
                    l.opacity,
                ) <= 0.
                {
                    return Ok(());
                }
                if isolated && (!matches!(l.blend, compositor::Blend::Normal) || l.optics.gamma) {
                    return Err("Transition requires normal linear layer blend".into());
                }
                let table = if s.color_authority.raster.sdr_transfer() == Some(Transfer::Srgb) {
                    &self.srgb
                } else {
                    &self.bt
                };
                let raw = if let Some(side) = self.proxy_side {
                    if !self.proxies.contains_key(&c.id) {
                        self.proxies.insert(
                            c.id,
                            proxy::Reader::open(
                                s,
                                self.style
                                    .render
                                    .proxy_dir
                                    .as_deref()
                                    .ok_or("proxy root missing")?,
                                side,
                            )?,
                        );
                    }
                    let d = self.proxies.get_mut(&c.id).unwrap();
                    d.load(ordinal, s.bytes())?;
                    self.proxy_reads += 1;
                    &d.raw
                } else {
                    source::load_at(
                        &mut self.decoders,
                        c.id,
                        s,
                        ordinal,
                        &mut self.opens,
                        cancel,
                    )?;
                    &self.decoders[&c.id].raw
                };
                let group = self
                    .style
                    .clip_groups
                    .get(&c.id)
                    .and_then(|g| self.style.groups.get(g))
                    .map_or(&[][..], Vec::as_slice);
                target.layer_group(
                    Image {
                        raw,
                        width: s.w,
                        height: s.h,
                        transfer: table,
                    },
                    l,
                    local,
                    group,
                );
                Ok(())
            };
            let mut layer = |clip: &Clip, time: u64, buf: &mut Vec<Pixel>| -> Result<()> {
                let mut read = |at: u64, buf: &mut Vec<Pixel>| {
                    buf.resize(w * h, Pixel::default());
                    buf.fill(Pixel::default());
                    std::mem::swap(&mut canvas.pixels, buf);
                    let r = draw(clip, at, canvas, true);
                    std::mem::swap(&mut canvas.pixels, buf);
                    r
                };
                let local = time.saturating_sub(clip.start_frame).min(clip.frames - 1);
                let mosh = self
                    .style
                    .layers
                    .get(&clip.id)
                    .and_then(|l| l.stack.first())
                    .filter(|f| f.active() && f.kind == crate::clip_fx::Kind::Mosh);
                if let Some(fx) = mosh
                    .filter(|_| time >= clip.start_frame && time < clip.start_frame + clip.frames)
                {
                    ws.history.render(
                        clip.id,
                        local,
                        w,
                        h,
                        *fx,
                        buf,
                        |t, b| read(clip.start_frame + t, b),
                        cancel,
                    )?;
                } else {
                    read(time, buf)?;
                }
                if let Some(l) = self.style.layers.get(&clip.id) {
                    let local = time.saturating_sub(clip.start_frame).min(clip.frames - 1);
                    if l.stack.iter().any(|fx| fx.active())
                        && compositor::animated(
                            &l.opacity_keys,
                            local.saturating_add(l.key_offsets[4]),
                            l.opacity,
                        ) > 0.
                    {
                        let fps = &self.p.profile.fps;
                        ws.fx.apply(
                            &l.stack[usize::from(mosh.is_some())..],
                            buf,
                            w,
                            h,
                            local,
                            local as f32 * fps.den as f32 / fps.num as f32,
                            cancel,
                        )?;
                    }
                }
                Ok(())
            };
            let Some(Bridge { a, b, start, spec, morph }) = tr else {
                if self
                    .style
                    .layers
                    .get(&c.id)
                    .is_some_and(|l| l.stack.iter().any(|fx| fx.active()))
                {
                    layer(c, f, &mut ws.a)?;
                    for (p, d) in ws.a.iter().zip(&mut canvas.pixels) {
                        *d = p.over(*d, compositor::Blend::Normal);
                    }
                } else {
                    draw(c, f, canvas, false)?;
                }
                continue;
            };
            let left = track
                .iter()
                .find(|c| c.id == *a)
                .ok_or("Missing outgoing clip")?;
            let right = track
                .iter()
                .find(|c| c.id == *b)
                .ok_or("Missing incoming clip")?;
            let index = f - start;
            let len = (spec.duration - 1) as f64;
            let (fa, fb) = if spec.kind == Kind::Ramp {
                let t = index as f64 / len;
                (
                    start + ((t - t * t * 0.5) * len).round() as u64,
                    start + ((0.5 + t * t * 0.5) * len).round() as u64,
                )
            } else {
                (f, f)
            };
            if spec.kind == Kind::Flow && ws.flow.key != Some((*a, *b, *start)) {
                layer(left, right.start_frame - 1, &mut ws.a)?;
                layer(right, right.start_frame, &mut ws.b)?;
                ws.flow
                    .estimate((*a, *b, *start), &ws.a, &ws.b, w, h, cancel)?;
            }
            layer(left, fa, &mut ws.a)?;
            layer(right, fb, &mut ws.b)?;
            if matches!(spec.kind, Kind::Slit | Kind::Echo)
                && index > 0
                && index + 1 < spec.duration as u64
            {
                let e = spec.progress(index);
                let taps = u64::from(spec.requirements().neighbors[0]);
                if spec.kind == Kind::Slit {
                    for (side, clip, target) in
                        [(false, *left, &mut ws.a), (true, *right, &mut ws.b)]
                    {
                        for k in 1..=taps {
                            let at = if side {
                                (f + k).min(clip.start_frame + clip.frames - 1)
                            } else {
                                f.saturating_sub(k).max(clip.start_frame)
                            };
                            layer(clip, at, &mut ws.mix)?;
                            for x in 0..w {
                                let mut u = (x as f32 + 0.5) / w as f32;
                                if spec.mirror ^ spec.reverse {
                                    u = 1. - u
                                }
                                let delay = (u - e).abs() * taps as f32 * spec.power as f32 / 1000.
                                    * (std::f32::consts::PI * e).sin();
                                let t = (delay - (k - 1) as f32).clamp(0., 1.);
                                if t > 0. {
                                    for j in (x..w * h).step_by(w) {
                                        target[j] = target[j].mix(ws.mix[j], t);
                                    }
                                }
                            }
                        }
                    }
                } else {
                    let mut sum = 1.;
                    for k in 1..=taps {
                        let at = f.saturating_sub(k).max(left.start_frame);
                        layer(left, at, &mut ws.mix)?;
                        let weight = (0.35 + spec.power as f32 * 0.0006).powi(k as i32)
                            * (std::f32::consts::PI * e).sin();
                        sum += weight;
                        for (p, q) in ws.a.iter_mut().zip(&ws.mix) {
                            *p = p.mix(*q, weight / sum);
                        }
                    }
                }
            }
            ws.mix.resize(w * h, Pixel::default());
            if spec.kind == Kind::Morphing {
                // Morphing con malla: sin payload se abstiene, no
                // se disuelve en silencio como si fuera otra cosa.
                let morph = morph.as_deref().ok_or(
                    "Morphing sin malla aprobada: coloca la correspondencia o cambia la transición",
                )?;
                let progreso = if spec.duration > 1 {
                    index as f32 / (spec.duration - 1) as f32
                } else {
                    1.
                };
                let (saliente, entrante, progreso) = if spec.reverse {
                    (&ws.b, &ws.a, 1. - progreso)
                } else {
                    (&ws.a, &ws.b, progreso)
                };
                crate::morphing::componer_morph(
                    morph, progreso, w, h, saliente, entrante, &mut ws.mix, cancel,
                )?;
            } else {
                dissolve::compose(
                    *spec,
                    index,
                    w,
                    h,
                    &ws.a,
                    &ws.b,
                    &mut ws.mix,
                    &mut ws.fields,
                    cancel,
                )?;
            }
            if spec.kind == Kind::Flow {
                ws.flow.warp(
                    &ws.a,
                    &ws.b,
                    w,
                    h,
                    spec.progress(index),
                    &mut ws.mix,
                    cancel,
                )?;
            }
            for (p, d) in ws.mix.iter().zip(&mut canvas.pixels) {
                *d = p.over(*d, compositor::Blend::Normal);
            }
        }
        canvas.effects(&self.style, self.lut.as_ref(), f);
        if let Some(p) = &self.style.scene_program {
            canvas.apply_scene_program(&p.prepare(f)?)?;
        }
        canvas.motion_style(&self.style, f, cancel)?;
        if let Some(r) = &mut self.graphic_resident {
            r.frame = None;
            if let Some(d) = &mut r.display {
                d.clear();
            }
        }
        self.etapas_finales(f)?;
        Ok(self.canvas.as_ref().ok_or("Canvas missing")?)
    }
}
