//! SDR transport. The sound card clocks forward review, the monotonic clock
//! clocks silent and reverse review. Never queue new frames behind a slow decode.
use super::*;
use std::time::Instant;
#[derive(Clone, Copy)]
pub(super) enum Control {
    Play,
    Reverse,
    Stop,
    Toggle,
}
pub(super) struct Player {
    start: u64,
    reverse: bool,
    since: Instant,
    range: ReviewRange,
    #[cfg(feature = "native-audio")]
    sound: Option<Sound>,
}
/// Half-open review range. Audio block boundaries and picture boundaries
/// have to agree, including for a one-frame selection.
#[derive(Debug, PartialEq, Clone, Copy)]
struct ReviewRange {
    first: u64,
    end: u64,
    looping: bool,
}
impl ReviewRange {
    fn new(total: u64, start: u64, end: u64, looping: bool) -> Self {
        let total = total.max(1);
        if !looping {
            return Self {
                first: 0,
                end: total,
                looping,
            };
        }
        let first = start.min(total - 1);
        Self {
            first,
            end: end.clamp(first + 1, total),
            looping,
        }
    }
    fn cue(self, frame: u64, reverse: bool) -> u64 {
        if reverse && (frame <= self.first || frame >= self.end) {
            return self.end - 1;
        }
        if !reverse && (frame < self.first || frame >= self.end - 1) {
            return self.first;
        }
        frame
    }
    fn frame(self, start: u64, elapsed: u64, reverse: bool, has_sound: bool) -> u64 {
        if !self.looping || has_sound {
            return if reverse {
                start.saturating_sub(elapsed).max(self.first)
            } else {
                start.saturating_add(elapsed).min(self.end - 1)
            };
        }
        let n = self.end - self.first;
        let offset = if reverse {
            n - elapsed % n
        } else {
            elapsed % n
        };
        self.first + (start - self.first + offset) % n
    }
    #[cfg(feature = "native-audio")]
    fn resume(self, at: u64) -> Option<u64> {
        continuation(at, self.end).or_else(|| self.looping.then_some(self.first))
    }
}
#[cfg(feature = "native-audio")]
struct Sound {
    cancel: Runner,
    meter: std::sync::Arc<studio::audio_meter::Meter>,
    rx: mpsc::Receiver<std::result::Result<(), String>>,
    end: u64,
}
#[cfg(feature = "native-audio")]
impl Drop for Sound {
    fn drop(&mut self) {
        self.cancel.cancel.store(true, Ordering::Release);
    }
}
pub(super) fn time(n: u64, rate: f64) -> String {
    let base = rate.round().max(1.) as u64;
    let s = n / base;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        n % base
    )
}
// Use the same non-drop frame counter as the program monitor.
// Validate fields before arithmetic so a typo never jumps to the last frame.
fn parse_frame(text: &str, rate: f64, total: u64) -> Option<u64> {
    let parse = |s: &str| {
        if s.bytes().all(|n| n.is_ascii_digit()) {
            s.parse::<u64>().ok()
        } else {
            None
        }
    };
    let text = text.trim();
    if !text.contains(':') {
        return parse(text).filter(|&n| n < total);
    }
    let base = rate.round().max(1.) as u64;
    let mut parts = text.split(':');
    let h = parse(parts.next()?)?;
    let m = parse(parts.next()?)?;
    let s = parse(parts.next()?)?;
    let f = parse(parts.next()?)?;
    if parts.next().is_some() || m >= 60 || s >= 60 || f >= base {
        return None;
    }
    h.checked_mul(3600)?
        .checked_add(m * 60 + s)?
        .checked_mul(base)?
        .checked_add(f)
        .filter(|&n| n < total)
}

#[test]
fn program_counter_roundtrips_and_rejects_invalid_locations() {
    for fps in [24., 25., 30000. / 1001., 30., 60.] {
        for n in [0, 1, 23, 54_321, 220_090] {
            assert_eq!(parse_frame(&time(n, fps), fps, 220_091), Some(n));
        }
    }
    assert_eq!(parse_frame(" 164 ", 30., 300), Some(164));
    for text in [
        "300",
        "00:00:00:30",
        "0:60:0:0",
        "00:00:60:00",
        "00:10:20",
        "-1",
        "18446744073709551615:00:00:00",
    ] {
        assert_eq!(parse_frame(text, 30., 300), None);
    }
}

pub(super) fn shortcuts(ctx: &egui::Context) -> Option<Control> {
    use egui::{Key as K, Modifiers as M};
    ctx.input_mut(|i| {
        for (key, cmd) in [
            (K::K, Control::Stop),
            (K::Escape, Control::Stop),
            (K::L, Control::Play),
            (K::J, Control::Reverse),
            (K::Space, Control::Toggle),
        ] {
            if i.consume_key(M::NONE, key) {
                return Some(cmd);
            }
        }
        None
    })
}
impl Workspace {
    #[cfg(feature = "native-audio")]
    fn sound(&mut self, ctx: &egui::Context, limit: u64) -> Option<Sound> {
        let v = self.view.as_ref()?;
        let j = self.opened.clone()?;
        let seq = &v.document.sequence;
        if self.room.silent
            || !seq
                .tracks
                .iter()
                .any(|t| matches!(t.role, Role::Music | Role::Dialogue) && !t.items.is_empty())
        {
            return None;
        }
        let start = self.frame;
        let end = (start + 30 * seq.profile.fps.num as u64 / seq.profile.fps.den as u64).min(limit);
        let mut mix = self.mix.clone();
        mix.expected_revision = Some(v.status.revision);
        mix.expected_document_sha256 = Some(v.status.document_sha256.clone());
        let cache = self.cache.clone();
        let meter = std::sync::Arc::new(studio::audio_meter::Meter::default());
        self.live_meter = Some(meter.clone());
        let (tx, rx) = mpsc::channel();
        let cancel = Runner::default();
        let r = cancel.clone();
        let m = meter.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result =
                studio::assistant_edit::audition_native(&j, &cache, &mix, start, end, &r, m)
                    .map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        Some(Sound {
            cancel,
            meter,
            rx,
            end,
        })
    }
    pub(super) fn control(&mut self, ctx: &egui::Context, cmd: Control) {
        let playing = self.room.player.take().is_some();
        if matches!(cmd, Control::Stop) || playing && matches!(cmd, Control::Toggle) {
            return;
        }
        let Some(v) = &self.view else { return };
        if studio::cut_room::end(v) == 0 {
            return;
        }
        let range = ReviewRange::new(
            v.document.sequence.frames as u64,
            self.audio_start,
            self.audio_end,
            self.room.review.looping,
        );
        let reverse = matches!(cmd, Control::Reverse);
        let old = self.frame;
        self.frame = range.cue(old, reverse);
        self.start_transport(ctx, reverse, range);
        if old != self.frame {
            self.request(ctx);
        }
    }
    // Internal continuation must not apply the user-facing restart-at-end rule.
    fn start_transport(&mut self, ctx: &egui::Context, reverse: bool, range: ReviewRange) {
        self.saltados = 0;
        self.panel.desk.playing = None;
        self.panel.desk.live = false;
        #[cfg(feature = "native-audio")]
        {
            self.scrub = None;
        }
        self.room.player = Some(Player {
            start: self.frame,
            reverse,
            since: Instant::now(),
            range,
            #[cfg(feature = "native-audio")]
            sound: if reverse {
                None
            } else {
                self.sound(ctx, range.end)
            },
        });
        ctx.request_repaint();
    }
    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        let (Some(p), Some(v)) = (&mut self.room.player, &self.view) else {
            return;
        };
        let seq = &v.document.sequence;
        let rate = seq.profile.fps.num as f64 / seq.profile.fps.den as f64;
        let range = p.range;
        let last = range.end - 1;
        #[allow(unused_mut)]
        let mut elapsed = p.since.elapsed().as_secs_f64();
        #[cfg(feature = "native-audio")]
        if let Some(s) = &p.sound {
            match s.rx.try_recv() {
                Ok(Ok(())) => {
                    let next = range.resume(s.end);
                    self.frame = next.unwrap_or(last);
                    self.room.player = None;
                    if next.is_some() {
                        self.start_transport(ctx, false, range);
                    }
                    self.request(ctx);
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    elapsed = s
                        .meter
                        .submitted()
                        .saturating_sub(s.meter.diagnostics().2.unwrap_or(0))
                        as f64
                        / 48000.;
                }
                failure => {
                    self.room.error = Some(format!(
                        "Reproducción sin audio · {}",
                        failure
                            .ok()
                            .and_then(|r| r.err())
                            .unwrap_or_else(|| "Falló el dispositivo".into())
                    ));
                    p.start = self.frame;
                    p.since = Instant::now();
                    p.sound = None;
                    elapsed = 0.;
                }
            }
        }
        let delta = (elapsed * rate) as u64;
        // Reaching the last picture is not proof that the last audio samples
        // have played. Let the audio worker report completion or failure.
        #[cfg(feature = "native-audio")]
        let audio_active = p.sound.is_some();
        #[cfg(not(feature = "native-audio"))]
        let audio_active = false;
        let frame = range.frame(p.start, delta, p.reverse, audio_active);
        let done = !range.looping && transport_done(p.reverse, frame, last, audio_active);
        // El cursor sigue al reloj (audio/monotónico) aunque la
        // decodificación tarde: nunca se congela tras un cuadro
        // lento ni se encolan fotogramas viejos; se pide el actual
        // y los saltados se cuentan y se declaran.
        let decision = decidir_tick(frame, self.shown, self.waiting, done);
        self.saltados = self.saltados.saturating_add(decision.saltados);
        self.frame = decision.frame_ui;
        if decision.pedir.is_some() && v.document.has_picture() {
            self.request(ctx);
        }
        if decision.terminado {
            self.room.player = None;
        }
        ctx.request_repaint_after(Duration::from_millis(10));
    }
    pub(super) fn transport(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        seek: &mut bool,
        cmd: &mut Option<Control>,
    ) {
        // Transporte mínimo: timecode tabular a la izquierda, iconos
        // centrados y duración a la derecha. Sin cajas en reposo.
        // LUMA respira; DOUNO es denso. Siempre visible: sin proyecto
        // se pinta la misma barra deshabilitada, para que el visor no
        // cambie de sitio al abrir el primer montaje.
        let luma = self.espacio == douno_session::busqueda::Espacio::Luma;
        let Some(v) = &self.view else {
            ui.add_enabled_ui(false, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if luma { 8. } else { 4. };
                    ui.set_min_height(shell::ALTO_TRANSPORTE - 8.);
                    let ancho = ui.available_width();
                    ui.label(
                        RichText::new("--:--:--:--")
                            .font(crate::desktop_ui::tabular(15.))
                            .color(crate::desktop_ui::tokens::DISABLED),
                    );
                    ui.add_space((ancho * 0.5 - 168.).max(0.));
                    let _ = frame_button(ui, false, luma);
                    let _ = play_button(ui, false, luma);
                    let _ = frame_button(ui, true, luma);
                });
            });
            return;
        };
        let seq = &v.document.sequence;
        let rate = seq.profile.fps.num as f64 / seq.profile.fps.den as f64;
        let total = seq.frames as u64;
        ui.add_enabled_ui(!busy && studio::cut_room::end(v) > 0, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = if luma { 8. } else { 4. };
                ui.set_min_height(shell::ALTO_TRANSPORTE - 8.);
                let ancho = ui.available_width();
                let tc = ui.scope(|ui| {
                    // Timecode tabular sin caja: cifras de ancho fijo
                    // en azul legible, editable al arrastrar/escribir.
                    ui.visuals_mut().override_text_color =
                        Some(crate::desktop_ui::tokens::ACCENT_TEXT);
                    let fondo = crate::desktop_ui::tokens::APP;
                    let widgets = &mut ui.visuals_mut().widgets;
                    for estado in [
                        &mut widgets.inactive,
                        &mut widgets.hovered,
                        &mut widgets.active,
                    ] {
                        estado.bg_fill = fondo;
                        estado.weak_bg_fill = fondo;
                        estado.bg_stroke = Stroke::NONE;
                    }
                    ui.style_mut().text_styles.insert(
                        egui::TextStyle::Button,
                        crate::desktop_ui::tabular(15.),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.frame)
                            .range(0..=total.saturating_sub(1))
                            .speed(0.25)
                            .update_while_editing(false)
                            .custom_formatter(|n, _| time(n as u64, rate))
                            .custom_parser(|s| parse_frame(s, rate, total).map(|n| n as f64)),
                    )
                    .on_hover_text(
                        "Arrastra para buscar o escribe HH:MM:SS:FF o un número de cuadro. Confirma con Intro.",
                    )
                });
                *seek |= tc.inner.changed();
                // Iconos centrados sobre el visor, no sobre el hueco
                // que deja el timecode.
                let grupo = if luma { 112. } else { 100. };
                ui.add_space((ancho * 0.5 - grupo * 0.5 - 118.).max(0.));
                if frame_button(ui, false, luma)
                    .on_hover_text("Fotograma anterior · ←")
                    .clicked()
                {
                    self.frame = self.frame.saturating_sub(1);
                    *seek = true;
                }
                if play_button(ui, self.room.player.is_some(), luma)
                    .on_hover_text("Reproducir / pausar · Espacio · J atrás, K pausa, L adelante")
                    .clicked()
                {
                    *cmd = Some(Control::Toggle);
                }
                if frame_button(ui, true, luma)
                    .on_hover_text("Siguiente fotograma · →")
                    .clicked()
                {
                    self.frame = (self.frame + 1).min(total - 1);
                    *seek = true;
                }
                if ui.available_width() > 121. {
                    ui.label(
                        RichText::new(time(total, rate))
                            .font(crate::desktop_ui::tabular(12.))
                            .color(crate::desktop_ui::tokens::MUTED),
                    );
                }
                if self.saltados > 0 {
                    ui.small(format!("{} saltados", self.saltados)).on_hover_text(
                        "La decodificación no siguió al reloj; el cursor no se congeló y no se encolaron cuadros viejos.",
                    );
                }
                #[cfg(feature = "native-audio")]
                {
                    let mudo = components::pestana_texto(
                        ui,
                        self.room.silent,
                        "Mudo",
                        if luma { 32. } else { 28. },
                        12.5,
                        false,
                    )
                    .on_hover_text("Reproducir sin audio");
                    if mudo.clicked() {
                        self.room.silent = !self.room.silent;
                        if self.room.player.is_some() {
                            *cmd = Some(Control::Play);
                        }
                    }
                }
                #[cfg(not(feature = "native-audio"))]
                ui.small("Sin audio");
            });
        });
    }
}

/// Botón de fotograma anterior/siguiente: barra + triángulo, sin
/// caja en reposo y sin depender de glifos de fuente.
fn frame_button(ui: &mut egui::Ui, siguiente: bool, luma: bool) -> egui::Response {
    let etiqueta = if siguiente {
        "Siguiente fotograma"
    } else {
        "Fotograma anterior"
    };
    let lado = if luma { 32. } else { 28. };
    let (r, res) = ui.allocate_exact_size(
        egui::vec2(lado, lado),
        if ui.is_enabled() {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    res.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), etiqueta));
    let p = ui.painter();
    if res.hovered() && ui.is_enabled() {
        p.rect_filled(r, 4., crate::desktop_ui::tokens::HOVER);
    }
    let ink = if ui.is_enabled() {
        crate::desktop_ui::tokens::MUTED
    } else {
        crate::desktop_ui::tokens::DISABLED
    };
    let c = r.center();
    let dir = if siguiente { 1. } else { -1. };
    p.line_segment(
        [
            c + Vec2::new(6. * dir, -6.),
            c + Vec2::new(6. * dir, 6.),
        ],
        Stroke::new(2., ink),
    );
    p.add(egui::Shape::convex_polygon(
        vec![
            c + Vec2::new(-5. * dir, -6.),
            c + Vec2::new(-5. * dir, 6.),
            c + Vec2::new(4. * dir, 0.),
        ],
        ink,
        Stroke::NONE,
    ));
    res
}

/// Reproducir/pausar: solo el icono, en acento, sin texto ni caja.
/// El nombre vive en el tooltip y en la etiqueta accesible.
fn play_button(ui: &mut egui::Ui, playing: bool, luma: bool) -> egui::Response {
    let text = if playing { "Pausa" } else { "Reproducir" };
    let lado = if luma { 36. } else { 32. };
    let (r, res) = ui.allocate_exact_size(
        egui::vec2(lado, lado),
        if ui.is_enabled() {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    res.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), text));
    let p = ui.painter();
    if res.hovered() && ui.is_enabled() {
        p.rect_filled(r, 4., crate::desktop_ui::tokens::HOVER);
    }
    let ink = if ui.is_enabled() {
        crate::desktop_ui::tokens::ACCENT_TEXT
    } else {
        crate::desktop_ui::tokens::DISABLED
    };
    let center = r.center();
    if playing {
        for dx in [-3.5, 3.5] {
            p.rect_filled(
                Rect::from_center_size(center + Vec2::new(dx, 0.), Vec2::new(3.5, 13.)),
                1.,
                ink,
            );
        }
    } else {
        p.add(egui::Shape::convex_polygon(
            vec![
                center + egui::vec2(-5., -7.),
                center + egui::vec2(7., 0.),
                center + egui::vec2(-5., 7.),
            ],
            ink,
            Stroke::NONE,
        ));
    }
    res
}
#[cfg(feature = "native-audio")]
fn continuation(end_exclusive: u64, total: u64) -> Option<u64> {
    (end_exclusive < total).then_some(end_exclusive)
}

/// Decisión pura de un tick de transporte: el cursor de la
/// interfaz siempre es el del reloj; solo se pide fotograma si no
/// hay uno en vuelo y el mostrado no es ya el actual.
#[derive(Debug, PartialEq, Eq)]
struct TickDecision {
    frame_ui: u64,
    pedir: Option<u64>,
    saltados: u64,
    terminado: bool,
}

fn decidir_tick(
    frame_reloj: u64,
    mostrado: Option<u64>,
    esperando: bool,
    fin_reloj: bool,
) -> TickDecision {
    let pedir = (!esperando && mostrado != Some(frame_reloj)).then_some(frame_reloj);
    let saltados = match (pedir, mostrado) {
        (Some(actual), Some(previo)) => actual.abs_diff(previo).saturating_sub(1),
        _ => 0,
    };
    TickDecision {
        frame_ui: frame_reloj,
        pedir,
        saltados,
        terminado: fin_reloj && !esperando,
    }
}

fn transport_done(reverse: bool, frame: u64, last: u64, audio_active: bool) -> bool {
    if reverse {
        frame == 0
    } else {
        frame == last && !audio_active
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;

    #[test]
    fn loop_repeats_only_after_every_frame_in_either_direction() {
        let r = ReviewRange::new(100, 13, 16, true);
        assert_eq!(r.cue(0, false), 13);
        assert_eq!(r.cue(13, true), 15);
        assert_eq!(
            (0..7)
                .map(|n| r.frame(13, n, false, false))
                .collect::<Vec<_>>(),
            [13, 14, 15, 13, 14, 15, 13]
        );
        assert_eq!(
            (0..7)
                .map(|n| r.frame(15, n, true, false))
                .collect::<Vec<_>>(),
            [15, 14, 13, 15, 14, 13, 15]
        );
        assert_eq!(r.frame(14, 3, false, true), 15);
        assert_eq!(
            ReviewRange::new(10, 24, 0, true).frame(9, 75, true, false),
            9
        );
        assert_eq!(
            ReviewRange::new(100, 13, 16, false).frame(14, 10, false, false),
            24
        );
    }
    #[cfg(feature = "native-audio")]
    #[test]
    fn loop_respects_partial_audio_blocks_and_exclusive_out() {
        let r = ReviewRange::new(4000, 30, 931, true);
        assert_eq!(r.resume(930), Some(930));
        assert_eq!(r.resume(931), Some(30));
        assert_eq!(ReviewRange::new(931, 30, 931, false).resume(931), None);
    }
    #[test]
    fn tick_no_congela_cursor_tras_decodificacion_lenta() {
        // Esperando el cuadro 10, el reloj va por el 14: el cursor
        // avanza a 14 y no se pide nada encolado.
        let d = decidir_tick(14, Some(9), true, false);
        assert_eq!(d.frame_ui, 14);
        assert_eq!(d.pedir, None);
        // Al liberarse se pide el actual (15) y se cuentan los
        // saltados 10..14 con denominador.
        let d = decidir_tick(15, Some(9), false, false);
        assert_eq!(d.pedir, Some(15));
        assert_eq!(d.saltados, 5);
        // Sin salto en reproducción fluida ni en reversa.
        assert_eq!(decidir_tick(10, Some(9), false, false).saltados, 0);
        assert_eq!(decidir_tick(8, Some(9), false, false).saltados, 0);
        assert_eq!(decidir_tick(5, Some(9), false, false).saltados, 3);
        // Ya mostrado: no se repide. Fin solo sin vuelo.
        assert_eq!(decidir_tick(9, Some(9), false, false).pedir, None);
        assert!(!decidir_tick(99, Some(9), true, true).terminado);
        assert!(decidir_tick(99, Some(9), false, true).terminado);
    }

    #[test]
    fn last_picture_does_not_cancel_active_audio() {
        assert!(!transport_done(false, 900, 900, true));
        assert!(transport_done(false, 900, 900, false));
        assert!(!transport_done(false, 899, 900, false));
        assert!(transport_done(true, 0, 900, false));
    }

    #[cfg(feature = "native-audio")]
    #[test]
    fn exclusive_segment_end_preserves_single_frame_tail() {
        assert_eq!(continuation(900, 901), Some(900));
        assert_eq!(continuation(900, 900), None);
        assert_eq!(continuation(900, 1800), Some(900));
    }
}
