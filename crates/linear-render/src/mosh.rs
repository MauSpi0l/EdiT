//! One rolling accumulation plus one bounded rewind checkpoint per engine.
//! Always rebuild from the clip origin on cold seeks. A cancelled step never commits.
use crate::{clip_fx::Fx, compositor::Pixel, flow_bridge::MotionGrid};
use douno_core::Result;
#[derive(Clone, Default)]
struct State {
    key: Option<(u64, u64)>,
    source: Vec<Pixel>,
    echo: Vec<Pixel>,
}
#[derive(Default)]
pub(super) struct History {
    live: State,
    saved: State,
    next: Vec<Pixel>,
    grid: MotionGrid,
}
impl History {
    pub(super) fn render(
        &mut self,
        id: u64,
        local: u64,
        w: usize,
        h: usize,
        fx: Fx,
        buf: &mut Vec<Pixel>,
        mut read: impl FnMut(u64, &mut Vec<Pixel>) -> Result<()>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        let usable = |s: &State| s.key.is_some_and(|(clip, t)| clip == id && t <= local);
        if !usable(&self.live) {
            if usable(&self.saved) {
                self.live.source.clone_from(&self.saved.source);
                self.live.echo.clone_from(&self.saved.echo);
                self.live.key = self.saved.key;
            } else {
                read(0, buf)?;
                self.live.source.clone_from(buf);
                self.live.echo.clone_from(buf);
                self.live.key = Some((id, 0));
            }
        }
        let start = self.live.key.unwrap().1;
        for t in start + 1..=local {
            if cancel() {
                return Err("Datamosh cancelado".into());
            }
            read(t, buf)?;
            self.grid
                .estimate((id, t - 1, t), &self.live.source, buf, w, h, cancel)?;
            self.next.clone_from(&self.live.echo);
            self.grid.advect(
                &self.live.echo,
                buf,
                w,
                h,
                fx.amount.unsigned_abs() as f32 / 1000.,
                &mut self.next,
                cancel,
            )?;
            std::mem::swap(&mut self.next, &mut self.live.echo);
            std::mem::swap(buf, &mut self.live.source);
            self.live.key = Some((id, t));
            if t % 24 == 0 {
                self.saved.source.clone_from(&self.live.source);
                self.saved.echo.clone_from(&self.live.echo);
                self.saved.key = self.live.key;
            }
        }
        buf.clone_from(&self.live.source);
        for (j, p) in buf.iter_mut().enumerate() {
            let weight = fx.weight(
                crate::clip_fx::lum(*p),
                (j % w) as f32 / w as f32,
                (j / w) as f32 / h as f32,
            );
            *p = p.mix(self.live.echo[j], weight);
        }
        Ok(())
    }
}
#[test]
fn checkpoint_seek() {
    let mut h = History::default();
    let mut buf = vec![];
    let run = |h: &mut History, buf: &mut Vec<Pixel>, t| {
        h.render(
            1,
            t,
            8,
            8,
            Fx {
                amount: 250,
                ..Default::default()
            },
            buf,
            |n, p| {
                p.clear();
                p.resize(64, Pixel::from_straight([n as f32 / 32.; 3], 1.));
                Ok(())
            },
            &|| false,
        )
        .unwrap()
    };
    run(&mut h, &mut buf, 29);
    run(&mut h, &mut buf, 25);
    let expected = buf.clone();
    assert!(expected[0].rgb[0] < 25. / 32.);
    run(&mut History::default(), &mut buf, 25);
    assert_eq!(expected, buf);
    run(&mut h, &mut buf, 2);
    run(&mut h, &mut buf, 25);
    assert_eq!(expected, buf);
}
