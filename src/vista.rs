//! Dónde cae la imagen en su hueco. Todo en píxeles de la pantalla: al 100 %, uno de la imagen es uno de ella.

use eframe::egui::{Rect, Vec2, vec2};

pub const MAX: f32 = 64.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vista {
    /// `None` = ajustada a la ventana.
    pub zoom: Option<f32>,
    /// Del centro de la ventana al de la imagen.
    pub corrida: Vec2,
}

/// La escala para que quepa entera. Una imagen pequeña no se agranda.
pub fn encaje(imagen: Vec2, ventana: Vec2) -> f32 {
    (ventana.x / imagen.x).min(ventana.y / imagen.y).clamp(1e-4, 1.0)
}

/// El tamaño al que se dibuja a esa escala, en píxeles enteros.
pub fn a_escala(imagen: Vec2, escala: f32) -> [usize; 2] {
    [imagen.x, imagen.y].map(|v| (v * escala).round().max(1.0) as usize)
}

impl Vista {
    pub fn escala(&self, imagen: Vec2, ventana: Vec2) -> f32 {
        self.zoom.unwrap_or_else(|| encaje(imagen, ventana))
    }

    /// Respecto a la esquina de la ventana.
    pub fn sitio(&self, imagen: Vec2, ventana: Vec2) -> Rect {
        let [w, h] = a_escala(imagen, self.escala(imagen, ventana));
        let medida = vec2(w as f32, h as f32);
        // En píxeles enteros, o se vería borrosa.
        Rect::from_min_size(((ventana - medida) / 2.0 + self.corrida).round().to_pos2(), medida)
    }

    /// Cambia la escala sin que se mueva lo que hay en `punto` (desde el centro de la ventana).
    pub fn acercar(&mut self, por: f32, punto: Vec2, imagen: Vec2, ventana: Vec2) {
        let (antes, minima) = (self.escala(imagen, ventana), encaje(imagen, ventana));
        let ahora = (antes * por).min(MAX);
        if ahora <= minima && por <= 1.0 {
            (self.zoom, self.corrida) = (None, Vec2::ZERO);
            return;
        }
        self.zoom = Some(ahora);
        self.corrida = punto - (punto - self.corrida) * (ahora / antes);
        self.limitar(imagen, ventana);
    }

    /// Deja la imagen centrada si cabe, y si no, sin huecos a los lados.
    pub fn limitar(&mut self, imagen: Vec2, ventana: Vec2) {
        let sobra = ((imagen * self.escala(imagen, ventana) - ventana) / 2.0).max(Vec2::ZERO);
        self.corrida = self.corrida.clamp(-sobra, sobra);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const VENTANA: Vec2 = Vec2::new(1000.0, 500.0);

    #[test]
    fn se_ajusta_sin_agrandar() {
        let v = Vista::default();
        assert_eq!(
            v.sitio(vec2(4000.0, 1000.0), VENTANA),
            Rect::from_min_size([0.0, 125.0].into(), vec2(1000.0, 250.0))
        );
        assert_eq!(v.sitio(vec2(100.0, 50.0), VENTANA), Rect::from_min_size([450.0, 225.0].into(), vec2(100.0, 50.0)));
    }

    #[test]
    fn acercar_deja_quieto_lo_que_hay_bajo_el_raton() {
        let (mut v, img, punto) = (Vista::default(), vec2(4000.0, 2000.0), vec2(200.0, -100.0));
        let donde = |v: &Vista| (punto - v.corrida) / v.escala(img, VENTANA);
        let antes = donde(&v);
        for por in [1.5, 2.0, 0.8] {
            v.acercar(por, punto, img, VENTANA);
            assert!((donde(&v) - antes).length() < 0.01);
        }
        v.acercar(0.01, punto, img, VENTANA);
        assert_eq!(v, Vista::default());
        v.acercar(1e9, punto, img, VENTANA);
        assert_eq!(v.zoom, Some(MAX));
    }

    #[test]
    fn no_se_puede_sacar_de_la_ventana() {
        let mut v = Vista { zoom: Some(0.5), corrida: vec2(9999.0, 9999.0) };
        v.limitar(vec2(4000.0, 800.0), VENTANA);
        assert_eq!(v.corrida, vec2(500.0, 0.0));
    }

    #[test]
    fn lo_pequeno_se_puede_agrandar_y_volver() {
        let (mut v, img) = (Vista::default(), vec2(20.0, 20.0));
        v.acercar(2.0, Vec2::ZERO, img, VENTANA);
        assert_eq!(v.zoom, Some(2.0));
        v.acercar(0.4, Vec2::ZERO, img, VENTANA);
        assert_eq!(v.zoom, None);
    }
}
