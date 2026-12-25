//! Los iconos de los botones, dibujados con líneas en un cuadro de 20 × 20.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Debug)]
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
    Papelera,
    Descargas,
    Imagenes,
    Musica,
    Videos,
    Documentos,
}

pub fn dibujar(p: &Painter, icono: Icono, centro: Pos2, color: Color32) {
    let en = |x: f32, y: f32| centro + vec2(x - 10.0, y - 10.0);
    let trazo = Stroke::new(1.6, color);
    let linea = |puntos: &[(f32, f32)]| {
        p.add(Shape::line(puntos.iter().map(|(x, y)| en(*x, *y)).collect(), trazo));
        // Puntas redondas.
        for (x, y) in [puntos[0], puntos[puntos.len() - 1]] {
            p.circle_filled(en(x, y), trazo.width / 2.0, color);
        }
    };
    let caja = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(Rect::from_min_max(en(x0, y0), en(x1, y1)), r, trazo, StrokeKind::Middle);
    };
    let arco = |cx: f32, cy: f32, r: f32, de: f32, a: f32| {
        let v: Vec<_> = (0..=20)
            .map(|i| (de + (a - de) * i as f32 / 20.0) * TAU)
            .map(|g| (cx + r * g.cos(), cy + r * g.sin()))
            .collect();
        linea(&v);
    };
    match icono {
        Icono::Atras => linea(&[(12.0, 4.5), (6.5, 10.0), (12.0, 15.5)]),
        Icono::Adelante => linea(&[(8.0, 4.5), (13.5, 10.0), (8.0, 15.5)]),
        Icono::Arriba => linea(&[(4.5, 12.5), (10.0, 7.0), (15.5, 12.5)]),
        Icono::Abajo => linea(&[(4.5, 7.5), (10.0, 13.0), (15.5, 7.5)]),
        Icono::Buscar => {
            arco(8.7, 8.7, 5.0, 0.0, 1.0);
            linea(&[(12.4, 12.4), (16.5, 16.5)]);
        }
        Icono::Lista => [5.0, 10.0, 15.0].into_iter().for_each(|y| {
            p.circle_filled(en(4.0, y), 1.3, color);
            linea(&[(7.5, y), (16.5, y)]);
        }),
        Icono::Cuadricula => {
            [(3.5, 3.5), (11.5, 3.5), (3.5, 11.5), (11.5, 11.5)]
                .into_iter()
                .for_each(|(x, y)| caja(x, y, x + 5.0, y + 5.0, 1.2));
        }
        Icono::Menu => [5.5, 10.0, 14.5].into_iter().for_each(|y| linea(&[(4.0, y), (16.0, y)])),
        Icono::Mas => {
            linea(&[(4.5, 10.0), (15.5, 10.0)]);
            linea(&[(10.0, 4.5), (10.0, 15.5)]);
        }
        Icono::Cerrar => {
            linea(&[(6.0, 6.0), (14.0, 14.0)]);
            linea(&[(14.0, 6.0), (6.0, 14.0)]);
        }
        Icono::Hecho => linea(&[(4.5, 10.5), (8.5, 14.5), (15.5, 6.0)]),
        Icono::Casa => {
            linea(&[(3.0, 10.0), (10.0, 3.8), (17.0, 10.0)]);
            linea(&[(5.0, 8.8), (5.0, 16.2), (15.0, 16.2), (15.0, 8.8)]);
        }
        Icono::Carpeta => {
            linea(&[
                (3.0, 6.0),
                (3.0, 15.5),
                (17.0, 15.5),
                (17.0, 6.5),
                (10.0, 6.5),
                (8.3, 4.5),
                (3.0, 4.5),
                (3.0, 6.0),
            ]);
        }
        Icono::Disco => {
            caja(3.0, 5.0, 17.0, 15.0, 2.0);
            linea(&[(3.5, 11.0), (16.5, 11.0)]);
            p.circle_filled(en(14.0, 13.0), 0.9, color);
        }
        Icono::Papelera => {
            linea(&[(3.5, 5.5), (16.5, 5.5)]);
            linea(&[(7.5, 5.0), (7.5, 3.0), (12.5, 3.0), (12.5, 5.0)]);
            linea(&[(5.0, 6.0), (5.8, 17.0), (14.2, 17.0), (15.0, 6.0)]);
        }
        Icono::Descargas => {
            linea(&[(10.0, 3.5), (10.0, 12.0)]);
            linea(&[(6.0, 8.5), (10.0, 12.5), (14.0, 8.5)]);
            linea(&[(3.5, 13.0), (3.5, 16.3), (16.5, 16.3), (16.5, 13.0)]);
        }
        Icono::Imagenes => {
            caja(3.0, 4.0, 17.0, 16.0, 2.0);
            p.circle_filled(en(7.2, 8.0), 1.5, color);
            linea(&[(4.0, 14.8), (8.5, 11.0), (10.5, 12.8), (13.2, 9.5), (16.3, 13.0)]);
        }
        Icono::Musica => {
            linea(&[(7.8, 14.5), (7.8, 4.8), (15.8, 3.5), (15.8, 13.0)]);
            p.circle_filled(en(5.8, 14.6), 2.4, color);
            p.circle_filled(en(13.8, 13.2), 2.4, color);
        }
        Icono::Videos => {
            caja(3.0, 4.5, 17.0, 15.5, 2.0);
            let v = vec![en(8.2, 7.2), en(12.8, 10.0), en(8.2, 12.8)];
            p.add(Shape::convex_polygon(v, color, Stroke::new(0.8, color)));
        }
        Icono::Documentos => {
            linea(&[(12.0, 3.0), (5.0, 3.0), (5.0, 17.0), (15.0, 17.0), (15.0, 6.0), (12.0, 3.0)]);
            [(9.0, 12.0), (12.0, 12.0), (14.0, 10.0)].into_iter().take(2).for_each(|(y, x)| linea(&[(8.0, y), (x, y)]));
        }
    }
}
