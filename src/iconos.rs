//! Los iconos de los botones: líneas en un cuadro de 20 × 20. Cada uno se dibuja entero una vez y luego se tiñe, para
//! que con un color transparente no se noten los cruces ni las puntas.

use eframe::egui::{Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icono {
    Atras,
    Adelante,
    Arriba,
    Abajo,
    Buscar,
    Lista,
    Cuadricula,
    Menu,
    Mas,
    Cerrar,
    Hecho,
    Casa,
    Carpeta,
    Disco,
    Expulsar,
    Abrir,
    Seguir,
    Pausa,
    Volumen,
    Mudo,
    Papelera,
    Cuidado,
}

const LADO: f32 = 20.0;
const GROSOR: f32 = 1.6;

impl Icono {
    /// Las líneas, y lo que va relleno.
    fn trazos(self) -> (&'static str, &'static str) {
        match self {
            Self::Atras => ("M12 4.5 6.5 10 12 15.5", ""),
            Self::Adelante => ("M8 4.5 13.5 10 8 15.5", ""),
            Self::Arriba => ("M4.5 12.75 10 7.25 15.5 12.75", ""),
            Self::Abajo => ("M4.5 7.25 10 12.75 15.5 7.25", ""),
            Self::Buscar => ("M13.7 8.7a5 5 0 1 1-10 0a5 5 0 1 1 10 0ZM12.4 12.4 16.5 16.5", ""),
            Self::Lista => (
                "M7.5 5H16.5M7.5 10H16.5M7.5 15H16.5",
                "M2.7 5a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0ZM2.7 10a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0Z\
                 M2.7 15a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0-2.6 0Z",
            ),
            Self::Cuadricula => ("M3.5 3.5h5v5h-5ZM11.5 3.5h5v5h-5ZM3.5 11.5h5v5h-5ZM11.5 11.5h5v5h-5Z", ""),
            Self::Menu => ("M4 5.5H16M4 10H16M4 14.5H16", ""),
            Self::Mas => ("M4.5 10H15.5M10 4.5V15.5", ""),
            Self::Cerrar => ("M6 6 14 14M14 6 6 14", ""),
            Self::Hecho => ("M4.5 10.5 8.5 14.5 15.5 6", ""),
            Self::Casa => ("M3.5 9.6 10 3.6 16.5 9.6M5.3 8.2V16.4H14.7V8.2", ""),
            Self::Carpeta => ("M3 15.5V4.5H8.3L10 6.5H17V15.5Z", ""),
            Self::Abrir => ("M8 4.5H4.5V15.5H15.5V12M11.5 4.5H15.5V8.5M15.2 4.8 9.5 10.5", ""),
            Self::Seguir => ("M7 5 14.5 10 7 15Z", "M7 5 14.5 10 7 15Z"),
            Self::Pausa => ("M7.3 5.5V14.5M12.7 5.5V14.5", ""),
            Self::Volumen => {
                ("M3.5 8H6L9.5 5V15L6 12H3.5ZM12.3 7.7a3.3 3.3 0 0 1 0 4.6M14.6 5.6a6.2 6.2 0 0 1 0 8.8", "")
            }
            Self::Mudo => ("M3.5 8H6L9.5 5V15L6 12H3.5ZM12.5 8 16.5 12M16.5 8 12.5 12", ""),
            Self::Papelera => {
                ("M4 5.5H16M8 5.5V3.5H12V5.5M5.5 5.5 6.3 16.5H13.7L14.5 5.5M8.5 8.5V13.5M11.5 8.5V13.5", "")
            }
            Self::Cuidado => ("M10 3.5 17 16H3ZM10 8V11.5", "M9.2 13.6a.8 .8 0 1 0 1.6 0a.8 .8 0 1 0-1.6 0Z"),
            Self::Expulsar => ("M5 11.5 10 5.5 15 11.5ZM5 15H15", ""),
            Self::Disco => (
                "M5 5H15a2 2 0 0 1 2 2V13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2ZM3 11H17",
                "M13.1 13a.9 .9 0 1 0 1.8 0a.9 .9 0 1 0-1.8 0Z",
            ),
        }
    }

    fn imagen(self, lado: u32, grosor: f32) -> Option<ColorImage> {
        let (lineas, relleno) = self.trazos();
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {LADO} {LADO}"><path d="{lineas}" fill="none"
            stroke="#fff" stroke-width="{grosor}" stroke-linecap="round" stroke-linejoin="round"/><path d="{relleno}"
            fill="#fff"/></svg>"##
        );
        let svg = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
        let mut m = tiny_skia::Pixmap::new(lado, lado)?;
        let e = lado as f32 / LADO;
        resvg::render(&svg, tiny_skia::Transform::from_scale(e, e), &mut m.as_mut());
        Some(ColorImage::from_rgba_premultiplied([lado as usize; 2], m.data()))
    }
}

type Hechos = HashMap<(Icono, u32), TextureHandle>;

pub fn dibujar(p: &Painter, icono: Icono, centro: Pos2, color: Color32) {
    dibujar_a(p, icono, centro, LADO, color);
}

/// A otro tamaño. Las líneas engordan mucho menos que el dibujo.
pub fn dibujar_a(p: &Painter, icono: Icono, centro: Pos2, mide: f32, color: Color32) {
    let (ctx, id) = (p.ctx(), Id::unique("iconos"));
    let ppp = ctx.pixels_per_point();
    let lado = (mide * ppp).round() as u32;
    let hecho = ctx.data(|d| d.get_temp::<std::sync::Arc<Hechos>>(id)).unwrap_or_default();
    let t = match hecho.get(&(icono, lado)) {
        Some(t) => t.clone(),
        None => {
            let Some(i) = icono.imagen(lado, GROSOR * (LADO / mide).powf(0.7)) else { return };
            let t = ctx.load_texture("icono", i, TextureOptions::LINEAR);
            let mut nuevos = (*hecho).clone();
            nuevos.insert((icono, lado), t.clone());
            ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::new(nuevos)));
            t
        }
    };
    // En píxeles enteros, para que no salga borroso.
    let min = ((centro - Vec2::splat(mide / 2.0)).to_vec2() * ppp).round() / ppp;
    let r = Rect::from_min_size(min.to_pos2(), Vec2::splat(lado as f32 / ppp));
    p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), color);
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn todos_se_dibujan_y_ninguno_se_sale() {
        use Icono::*;
        for i in [
            Atras, Adelante, Arriba, Abajo, Buscar, Lista, Cuadricula, Menu, Mas, Cerrar, Hecho, Casa, Carpeta, Disco,
            Expulsar, Abrir, Seguir, Pausa, Volumen, Mudo, Papelera, Cuidado,
        ] {
            let m = i.imagen(40, GROSOR).unwrap();
            let hay = |x: usize, y: usize| m[(x, y)].a() > 0;
            assert!((0..1600).filter(|n| hay(n % 40, n / 40)).count() > 60, "{i:?}");
            assert!((0..40).all(|n| !hay(n, 0) && !hay(0, n) && !hay(n, 39) && !hay(39, n)), "{i:?}");
        }
    }
}
