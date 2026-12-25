//! Los colores: grises neutros o, si está, los del tema de Quickshell.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
pub struct Tema {
    /// Lo de alrededor.
    pub barra: Color32,
    pub panel: Color32,
    pub texto: Color32,
    pub tenue: Color32,
    pub acento: Color32,
    /// Lo que se escribe sobre el acento.
    pub en_acento: Color32,
}

impl Default for Tema {
    fn default() -> Self {
        let g = Color32::from_gray;
        let acento = Color32::from_rgb(120, 170, 255);
        Self { barra: g(22), panel: g(30), texto: g(240), tenue: g(165), acento, en_acento: g(16) }
    }
}

fn archivo() -> Option<PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME").filter(|c| !c.is_empty()).map(PathBuf::from);
    Some(cache.or_else(|| Some(std::env::home_dir()?.join(".cache")))?.join("osd-theme/colors.json"))
}

fn leer(texto: &str) -> Option<Tema> {
    let v: serde_json::Value = serde_json::from_str(texto).ok()?;
    let color = |k: &str| Color32::from_hex(v.get(k)?.as_str()?).ok();
    let (barra, panel, texto, tenue) = (color("bar")?, color("panel")?, color("fg")?, color("dim")?);
    Some(Tema { barra, panel, texto, tenue, acento: color("accent")?, en_acento: color("onAccent")? })
}

/// El tema, y cuándo se escribió: solo se vuelve a leer si cambia.
#[derive(Default)]
pub struct Vigia {
    pub tema: Tema,
    leido: Option<SystemTime>,
}

impl Vigia {
    pub fn mirar(&mut self) {
        let Some(ruta) = archivo() else { return };
        let cuando = std::fs::metadata(&ruta).and_then(|m| m.modified()).ok();
        if cuando != self.leido {
            self.leido = cuando;
            self.tema = std::fs::read_to_string(ruta).ok().and_then(|t| leer(&t)).unwrap_or_default();
        }
    }
}

/// La letra de la interfaz.
pub static INTER: &[u8] = include_bytes!("../assets/Inter.ttf");

pub fn preparar(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    f.font_data.insert("Inter".into(), FontData::from_static(INTER).into());
    f.families.entry(FontFamily::Proportional).or_default().insert(0, "Inter".into());
    ctx.set_fonts(f);
    // Ctrl + y Ctrl - son para los iconos, no para la interfaz.
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        o.input_options.max_double_click_delay = 0.4;
    });
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn lee_los_colores_y_si_falta_alguno_no_mezcla() {
        let t = super::leer(
            r##"{"bar": "#061a1c", "panel": "#0d3336", "fg": "#eef8f9", "dim": "#abc7c9", "accent": "#ff8f70",
            "onAccent": "#200800"}"##,
        )
        .unwrap();
        assert_eq!(t.acento.to_array(), [0xff, 0x8f, 0x70, 255]);
        assert!(super::leer(r##"{"panel": "#0d3336"}"##).is_none());
        assert!(super::leer("").is_none());
    }
}
