//! Los cambios de color y lo que aparece y desaparece. Todo dura lo justo para verse y nada espera a que acabe.

use eframe::egui::{Color32, Context, Id, LayerId, Order, Shape, emath::easing::cubic_out, epaint::ClippedShape};
use std::collections::HashMap;

/// Lo que tarda un color en cambiar.
const COLOR: f32 = 0.13;
/// Lo que tarda algo en aparecer.
const LLEGAR: f32 = 0.15;
/// Lo que tarda algo en cambiar de sitio.
const DESLIZAR: f32 = 0.2;
/// Y en irse, que es menos: ya no interesa.
const IRSE: f32 = 0.11;

/// De 0 a 1 según se cumpla algo, sin saltos.
pub fn suave(ctx: &Context, id: Id, si: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id.with("suave"), si, COLOR, cubic_out)
}

pub fn mezcla(de: Color32, a: Color32, cuanto: f32) -> Color32 {
    de.lerp_to_gamma(a, cuanto)
}

/// De 0 a 1 desde que algo se empezó a dibujar. Si deja de dibujarse, la próxima vez empieza otra vez.
pub fn aparecer(ctx: &Context, id: Id) -> f32 {
    let (cuadro, ahora) = (ctx.cumulative_frame_nr(), ctx.input(|i| i.time));
    let desde = ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_insert_with(id.with("aparecer"), || (cuadro, ahora));
        if cuadro > v.0 + 1 {
            v.1 = ahora;
        }
        v.0 = cuadro;
        v.1
    });
    llegado(ctx, desde)
}

/// De 0 a 1 desde un momento.
pub fn llegado(ctx: &Context, desde: f64) -> f32 {
    let va = ((ctx.input(|i| i.time) - desde) as f32 / LLEGAR).clamp(0.0, 1.0);
    if va < 1.0 {
        ctx.request_repaint();
    }
    cubic_out(va)
}

/// Un número que cambia de sitio sin saltos: sale deprisa y llega despacio. La primera vez ya está en él.
pub fn deslizar(ctx: &Context, id: Id, a: f32) -> f32 {
    let ahora = ctx.input(|i| i.time);
    let (de, hasta, desde) = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id)).unwrap_or((a, a, 0.0));
    let va = ((ahora - desde) as f32 / DESLIZAR).clamp(0.0, 1.0);
    let aqui = de + (hasta - de) * cubic_out(va);
    let sigue = if hasta != a { (aqui, a, ahora) } else { (de, hasta, desde) };
    ctx.data_mut(|d| d.insert_temp(id, sigue));
    if hasta != a || va < 1.0 {
        ctx.request_repaint();
    }
    aqui
}

/// Los menús y los cuadros que se acaban de cerrar: se vuelve a dibujar lo último que se vio, cada vez más tenue.
#[derive(Default)]
pub struct Ecos {
    abiertos: HashMap<Id, Vec<ClippedShape>>,
    idos: Vec<(Vec<ClippedShape>, f64)>,
}

impl Ecos {
    /// Después de dibujar todo. `capas` son las que pueden estar abiertas.
    pub fn dibujar(&mut self, ctx: &Context, capas: &[&str]) {
        let ahora = ctx.input(|i| i.time);
        for capa in capas {
            let id = Id::unique(*capa);
            let formas = ctx.graphics(|g| {
                let l = g.get(LayerId::new(Order::Foreground, id))?;
                // El desenfoque no sabe irse poco a poco; se nota menos si se quita de una vez.
                let v: Vec<_> = l.all_entries().filter_map(sin_desenfoque).collect();
                (!v.is_empty()).then_some(v)
            });
            match formas {
                Some(v) => _ = self.abiertos.insert(id, v),
                None => self.idos.extend(self.abiertos.remove(&id).map(|v| (v, ahora))),
            }
        }
        self.idos.retain(|x| ahora - x.1 < IRSE as f64);
        if self.idos.is_empty() {
            return;
        }
        ctx.request_repaint();
        let mut p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("ecos")));
        for (formas, desde) in &self.idos {
            p.set_opacity(1.0 - (ahora - desde) as f32 / IRSE);
            formas.iter().for_each(|f| _ = p.with_clip_rect(f.clip_rect).add(f.shape.clone()));
        }
    }
}

fn sin_desenfoque(f: &ClippedShape) -> Option<ClippedShape> {
    let shape = match &f.shape {
        Shape::Noop | Shape::Callback(_) => return None,
        Shape::Vec(v) => Shape::Vec(v.iter().filter(|s| !matches!(s, Shape::Callback(_))).cloned().collect()),
        s => s.clone(),
    };
    Some(ClippedShape { shape, ..f.clone() })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use eframe::egui::RawInput;

    #[test]
    fn lo_que_se_desliza_sale_de_donde_estaba_y_llega() {
        let ctx = Context::default();
        let en = |time: f64, a: f32| {
            let mut v = 0.0;
            let i = RawInput { time: Some(time), ..RawInput::default() };
            _ = ctx.run_ui(i, |ui| v = deslizar(ui.ctx(), Id::unique("x"), a));
            v
        };
        assert_eq!((en(1.0, 10.0), en(1.1, 50.0)), (10.0, 10.0));
        let medio = en(1.15, 50.0);
        assert!(medio > 30.0 && medio < 50.0);
        // A medio camino cambia de idea: sigue desde donde va.
        assert_eq!(en(1.15, 0.0), medio);
        assert_eq!(en(2.0, 0.0), 0.0);
    }
}
