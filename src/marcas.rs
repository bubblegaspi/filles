//! Lo que se dibuja encima de las miniaturas para saber qué son sin leer el nombre: el borde de las fotos, el triángulo y
//! lo que dura un vídeo, y la esquina doblada de un PDF.

use crate::dibujos::Dibujo;
use crate::leer::Entrada;
use crate::tema::Tema;
use crate::vistazo::reloj;
use eframe::egui::{
    Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, epaint::RectShape, pos2, vec2,
};

/// Con menos de esto no caben letras.
const CON_LETRAS: f32 = 74.0;

fn todo() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
}

/// Una foto llena su rectángulo; un dibujo con el fondo transparente no, y un borde lo encerraría en una caja.
fn llena(d: &Dibujo) -> bool {
    let [w, h] = d.imagen.resolution();
    [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].iter().all(|x| d.imagen[*x].a() == 255)
}

/// La miniatura de un archivo, con lo que diga qué es. `fuerza` va de 0 a 1.
pub fn miniatura(p: &Painter, r: Rect, e: &Entrada, d: &Dibujo, tema: &Tema, fuerza: f32) {
    let blanco = Color32::WHITE.gamma_multiply(fuerza);
    let raya = Stroke::new(1.0, tema.texto.gamma_multiply(0.16 * fuerza));
    if &*e.tipo == "application/pdf" {
        hoja(p, r, d, raya, fuerza);
        if r.width() >= CON_LETRAS {
            etiqueta(p, r, "PDF", false, fuerza);
        }
        return;
    }
    let redondeo = CornerRadius::same(if r.width().max(r.height()) > 60.0 { 6 } else { 3 });
    p.add(RectShape::filled(r, redondeo, blanco).with_texture(d.textura.id(), todo()));
    if llena(d) {
        p.rect_stroke(r, redondeo, raya, StrokeKind::Inside);
    }
    if e.tipo.starts_with("video/") {
        match d.dura {
            Some(s) if r.width() >= CON_LETRAS => etiqueta(p, r, &reloj(s as f64), true, fuerza),
            _ => {
                let radio = (r.width().min(r.height()) * 0.3).clamp(5.0, 16.0);
                p.circle_filled(r.center(), radio, Color32::from_black_alpha(150).gamma_multiply(fuerza));
                triangulo(p, r.center(), radio * 0.5, blanco);
            }
        }
    }
}

fn triangulo(p: &Painter, c: Pos2, radio: f32, color: Color32) {
    // Un poco a la derecha: su centro no es el de la caja.
    let v = [vec2(-0.7, -1.0), vec2(1.1, 0.0), vec2(-0.7, 1.0)].map(|x| c + x * radio);
    p.add(Shape::convex_polygon(v.to_vec(), color, Stroke::NONE));
}

/// Abajo a la derecha, siempre en oscuro: va encima de cualquier foto.
fn etiqueta(p: &Painter, r: Rect, texto: &str, video: bool, fuerza: f32) {
    let blanco = Color32::WHITE.gamma_multiply(fuerza);
    let g = p.layout_no_wrap(texto.to_owned(), FontId::proportional(11.0), blanco);
    let antes = if video { 12.0 } else { 0.0 };
    let m = g.size() + vec2(10.0 + antes, 3.0);
    let caja = Rect::from_min_size(r.max - m - vec2(5.0, 5.0), m);
    p.rect_filled(caja, 5.0, Color32::from_black_alpha(165).gamma_multiply(fuerza));
    if video {
        triangulo(p, pos2(caja.left() + 9.5, caja.center().y), 3.6, blanco);
    }
    let y = caja.center().y - g.size().y / 2.0;
    p.galley(pos2(caja.left() + 5.0 + antes, y), g, blanco);
}

/// Una página: esquinas rectas, y la de arriba a la derecha doblada.
fn hoja(p: &Painter, r: Rect, d: &Dibujo, raya: Stroke, fuerza: f32) {
    let c = (r.width().min(r.height()) * 0.2).clamp(5.0, 20.0);
    let borde = |c: f32| {
        [r.left_top(), pos2(r.right() - c, r.top()), pos2(r.right(), r.top() + c), r.right_bottom(), r.left_bottom()]
    };
    let mut malla = Mesh::with_texture(d.textura.id());
    // La malla no suaviza los bordes: el corte queda debajo del doblez, que sí.
    for x in borde(c + 0.6) {
        let uv = ((x - r.min) / r.size()).to_pos2();
        let color = Color32::WHITE.gamma_multiply(fuerza);
        malla.vertices.push(eframe::egui::epaint::Vertex { pos: x, uv, color });
    }
    malla.indices = vec![0, 1, 2, 0, 2, 3, 0, 3, 4];
    p.add(Shape::mesh(malla));
    p.add(Shape::closed_line(borde(c).to_vec(), raya));
    let doblez = vec![pos2(r.right() - c, r.top()), pos2(r.right(), r.top() + c), pos2(r.right() - c, r.top() + c)];
    let raya = Stroke::new(1.0, Color32::from_black_alpha(60).gamma_multiply(fuerza));
    p.add(Shape::convex_polygon(doblez, Color32::from_gray(214).gamma_multiply(fuerza), raya));
}
