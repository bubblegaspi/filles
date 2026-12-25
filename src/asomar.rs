//! Las carpetas que tienen fotos las enseñan asomando por arriba, para reconocerlas sin abrirlas.

use crate::miniaturas;
use crate::texto::Clave;
use crate::tipos::tipos;
use eframe::egui::{Color32, ColorImage};
use resvg::tiny_skia::{
    FillRule, FilterQuality, IntSize, Paint, Path as Trazo, PathBuilder, Pattern, Pixmap, PixmapPaint, SpreadMode,
    Stroke, Transform,
};
use resvg::usvg;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Lo que asoman, y lo que mide cada una, respecto al lado del dibujo.
const ASOMA: f32 = 0.2;
const ALTO: f32 = 0.31;
/// En una carpeta enorme basta con mirar las primeras.
const MIRAR: usize = 3000;
/// Más grandes tardarían mucho para salir tan pequeñas.
const PESA: u64 = 80_000_000;

/// Las primeras tres fotos por nombre; si no hay ninguna, los primeros vídeos.
fn fotos(carpeta: &Path) -> Vec<(PathBuf, Arc<str>)> {
    let mut v: Vec<_> = std::fs::read_dir(carpeta)
        .into_iter()
        .flatten()
        .take(MIRAR)
        .flatten()
        .filter_map(|e| {
            let nombre = e.file_name().to_string_lossy().into_owned();
            let tipo = tipos().de_nombre(&nombre).filter(|_| !nombre.starts_with('.'))?;
            let foto = tipo.starts_with("image/");
            (foto || tipo.starts_with("video/")).then(|| (!foto, Clave::nueva(&nombre), e.path(), tipo))
        })
        .collect();
    v.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let hay = v.iter().any(|x| !x.0);
    v.into_iter().filter(|x| !(hay && x.0)).take(3).map(|x| (x.2, x.3)).collect()
}

fn a_pixmap(i: &ColorImage) -> Option<Pixmap> {
    let [w, h] = i.resolution().map(|v| v as u32);
    Pixmap::from_vec(i.as_raw().to_vec(), IntSize::from_wh(w, h)?)
}

/// La primera y la última fila, y las columnas, donde el icono tiene algo.
pub fn ocupa(i: &ColorImage) -> Option<[usize; 4]> {
    let [w, h] = i.resolution();
    let fila = |y: &usize| (0..w).any(|x| i[(x, *y)].a() > 128);
    let columna = |x: &usize| (0..h).any(|y| i[(*x, y)].a() > 128);
    Some([(0..w).find(columna)?, (0..h).find(fila)?, (0..w).rev().find(columna)? + 1, (0..h).rev().find(fila)? + 1])
}

fn redondeado(w: f32, h: f32, r: f32) -> Option<Trazo> {
    let mut p = PathBuilder::new();
    p.move_to(r, 0.0);
    p.line_to(w - r, 0.0);
    p.quad_to(w, 0.0, w, r);
    p.line_to(w, h - r);
    p.quad_to(w, h, w - r, h);
    p.line_to(r, h);
    p.quad_to(0.0, h, 0.0, h - r);
    p.line_to(0.0, r);
    p.quad_to(0.0, 0.0, r, 0.0);
    p.close();
    p.finish()
}

/// El icono de la carpeta con sus fotos detrás. `None` si no tiene. Se llama desde otro hilo: puede tardar.
pub fn carpeta(ruta: &Path, icono: &ColorImage, lado: usize) -> Option<ColorImage> {
    let l = lado as f32;
    let alto = l * ALTO;
    let v: Vec<_> = fotos(ruta)
        .into_iter()
        .filter_map(|(r, tipo)| {
            let m = std::fs::metadata(&r).ok().filter(|m| m.is_file() && m.len() < PESA)?;
            a_pixmap(&miniaturas::hacer(&r, &tipo, m.modified().ok(), (alto * 2.0) as usize)?.0)
        })
        .collect();
    juntar(icono, &v, lado)
}

fn juntar(icono: &ColorImage, fotos: &[Pixmap], lado: usize) -> Option<ColorImage> {
    let l = lado as f32;
    let [x0, y0, x1, y1] = ocupa(icono)?.map(|v| v as f32);
    let ancho = x1 - x0;
    // Si arriba ya hay sitio, la carpeta no se mueve: queda a la altura de las que no tienen fotos. Si no, baja o se encoge.
    let asoma = if y0 > l * 0.12 { (y0 - 1.0).min(l * ASOMA) } else { l * ASOMA };
    let escala = ((l * 0.99 - asoma) / (y1 - y0)).min(1.0);
    let arriba = y0.max(asoma + 1.0).min(l * 0.995 - (y1 - y0) * escala);
    let mut m = Pixmap::new(lado as u32, lado as u32)?;
    let (w, h) = (l * ALTO * 1.3, l * ALTO);
    // Dónde va el centro de cada una, y cuánto se inclina. La última es la que queda delante.
    let sitios: &[(usize, f32, f32, f32)] = match fotos.len() {
        0 => return None,
        1 => &[(0, 0.5, 0.0, 0.0)],
        2 => &[(1, 0.68, 0.02, 6.0), (0, 0.33, 0.0, -5.0)],
        _ => &[(1, 0.24, 0.035, -9.0), (2, 0.76, 0.035, 9.0), (0, 0.5, 0.0, 0.0)],
    };
    let trazo = redondeado(w, h, l * 0.025)?;
    for (n, x, baja, giro) in sitios {
        let f = &fotos[*n];
        let (fw, fh) = (f.width() as f32, f.height() as f32);
        // Llena la tarjeta y sobra por donde sobre.
        let e = (w / fw).max(h / fh);
        let dentro = Transform::from_scale(e, e).post_translate((w - fw * e) / 2.0, (h - fh * e) / 2.0);
        let (cx, cy) = (x0 + ancho * x, arriba - asoma + l * baja + h / 2.0);
        let pone = Transform::from_translate(cx - w / 2.0, cy - h / 2.0).post_rotate_at(*giro, cx, cy);
        let mut pintura = Paint {
            shader: Pattern::new(f.as_ref(), SpreadMode::Pad, FilterQuality::Bicubic, 1.0, dentro),
            anti_alias: true,
            ..Paint::default()
        };
        m.fill_path(&trazo, &pintura, FillRule::Winding, pone, None);
        // Un borde claro las separa cuando se montan una sobre otra.
        pintura = Paint { anti_alias: true, ..Paint::default() };
        pintura.set_color_rgba8(255, 255, 255, 120);
        let raya = Stroke { width: (l / 110.0).max(1.0), ..Stroke::default() };
        m.stroke_path(&trazo, &pintura, &raya, pone, None);
    }
    let como = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    let dx = x0 + ancho * (1.0 - escala) / 2.0;
    // En píxeles enteros si no se encoge: que no salga borrosa.
    let pone = match escala < 1.0 {
        true => Transform::from_row(escala, 0.0, 0.0, escala, dx - x0 * escala, arriba - y0 * escala),
        false => Transform::from_translate(0.0, (arriba - y0).round()),
    };
    m.draw_pixmap(0, 0, a_pixmap(icono)?.as_ref(), &como, pone, None);
    Some(ColorImage::from_rgba_premultiplied([lado, lado], m.data()))
}

/// Lo que va con el ratón al arrastrar: hasta tres, una sobre otra, y cuántas son si hay más de una.
pub fn monton(v: &[ColorImage], cuantas: usize, fondo: Color32, letra: Color32) -> Option<ColorImage> {
    const LADO: usize = 72;
    const PASO: f32 = 6.0;
    let v: Vec<_> = v
        .iter()
        .take(3)
        .filter_map(|i| {
            let m = miniaturas::caber(i.resolution(), LADO);
            a_pixmap(&if m == i.resolution() { i.clone() } else { crate::imagen::reducir(i, m)? })
        })
        .collect();
    let corre = PASO * (v.len().checked_sub(1)?) as f32;
    let hueco = if cuantas > 1 { 12.0 } else { 0.0 };
    let mide = |de: fn(&Pixmap) -> u32| v.iter().map(de).max().unwrap_or(1) as f32 + corre + hueco;
    let mut m = Pixmap::new(mide(Pixmap::width) as u32, mide(Pixmap::height) as u32)?;
    for (n, i) in v.iter().enumerate().rev() {
        let en = (PASO * n as f32) as i32;
        m.draw_pixmap(en, en, i.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    if cuantas > 1 {
        let texto = if cuantas > 999 { "999+".to_owned() } else { cuantas.to_string() };
        let ancho = 14.0 + 8.0 * texto.len() as f32;
        let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        let (w, h) = (m.width() as f32, m.height() as f32);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}"><rect x="{}" y="{}"
            width="{ancho}" height="22" rx="11" fill="{}"/><text x="{}" y="{}" font-family="Inter" font-size="13"
            font-weight="600" text-anchor="middle" fill="{}">{texto}</text></svg>"##,
            w - ancho,
            h - 22.0,
            hex(fondo),
            w - ancho / 2.0,
            h - 6.4,
            hex(letra)
        );
        let letras = usvg::FontdbResolver::new(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_font_source(usvg::fontdb::Source::Binary(std::sync::Arc::new(crate::tema::INTER)));
            db
        });
        let con = usvg::Resolvers { font: &letras, ..Default::default() };
        let svg = usvg::Tree::from_str(&svg, &usvg::Options::default(), &con).ok()?;
        resvg::render(&svg, Transform::identity(), &mut m.as_mut());
    }
    Some(ColorImage::from_rgba_premultiplied([m.width() as usize, m.height() as usize], m.data()))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::leer::pruebas::con;

    #[test]
    fn se_eligen_las_primeras_fotos_y_si_no_los_videos() {
        let de = |d: &Path| -> Vec<String> {
            fotos(d).iter().map(|x| x.0.file_name().unwrap().to_string_lossy().into_owned()).collect()
        };
        let d = con("asomar", &["b10.png", "b9.jpg", "a.mp4", "z.webp", "c.png", ".0.png", "nota.txt", "x/a.png"]);
        assert_eq!(de(&d), ["b9.jpg", "b10.png", "c.png"]);
        std::fs::remove_dir_all(&d).unwrap();
        let d = con("asomar2", &["a.mp4", "nota.txt"]);
        assert_eq!(de(&d), ["a.mp4"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn asoman_por_arriba_y_la_carpeta_no_se_sale() {
        let foto = || a_pixmap(&ColorImage::filled([60, 40], Color32::RED)).unwrap();
        // Una carpeta que deja sitio arriba, y otra que lo llena todo.
        for (desde, hasta) in [(22, 106), (0, 128)] {
            let mut icono = ColorImage::filled([128, 128], Color32::TRANSPARENT);
            for y in desde..hasta {
                (6..122).for_each(|x| icono[(x, y)] = Color32::BLUE);
            }
            for n in 1..=3 {
                let v: Vec<_> = (0..n).map(|_| foto()).collect();
                let i = juntar(&icono, &v, 128).unwrap();
                let es = |c: Color32| i.pixels().iter().filter(|p| **p == c).count();
                assert!(es(Color32::RED) > 300 && es(Color32::BLUE) > 5000, "{n} {desde}");
                let [_, arriba, _, abajo] = ocupa(&i).unwrap();
                assert!(desde == 0 || i[(64, desde)] == Color32::BLUE && i[(64, desde - 1)] != Color32::BLUE);
                assert!(arriba <= 4 && abajo <= 128 && abajo > 100, "{n} {desde}: {arriba} {abajo}");
            }
            assert!(juntar(&icono, &[], 128).is_none());
        }
    }

    #[test]
    fn el_monton_dice_cuantas_lleva() {
        let v = vec![ColorImage::filled([200, 100], Color32::RED); 5];
        let de = |v: &[ColorImage], n| monton(v, n, Color32::BLUE, Color32::WHITE).unwrap();
        let una = de(&v[..1], 1);
        assert_eq!((una.resolution(), una.pixels().iter().all(|p| *p == Color32::RED)), ([72, 36], true));
        let i = de(&v, 5);
        assert_eq!(i.resolution(), [72 + 12 + 12, 36 + 12 + 12]);
        let hay = |c| i.pixels().iter().filter(|p| **p == c).count();
        // El fondo del número, y el número.
        assert!(hay(Color32::BLUE) > 200 && hay(Color32::WHITE) > 5);
        assert!(monton(&[], 0, Color32::BLUE, Color32::WHITE).is_none());
    }
}
