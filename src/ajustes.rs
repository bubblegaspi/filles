//! Lo que se recuerda de una vez para otra: la vista, los tamaños y el orden de cada carpeta.

use crate::leer::{Orden, Por};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const TAMANOS: [f32; 8] = [48.0, 64.0, 80.0, 96.0, 128.0, 160.0, 200.0, 256.0];
pub const FILAS: [f32; 4] = [30.0, 38.0, 52.0, 72.0];

#[derive(Clone, PartialEq, Debug)]
pub struct Ajustes {
    pub lista: bool,
    /// Cuál de `TAMANOS`, y cuál de `FILAS`.
    pub tam: usize,
    pub fila: usize,
    pub ocultas: bool,
    pub barra: bool,
    /// Dejar uno esperando, para abrir al instante. Es de todas las ventanas: manda lo que diga el archivo.
    pub fondo: bool,
    /// El de la vista rápida, de 0 a 100.
    pub volumen: f32,
    /// Solo las carpetas que no van por nombre.
    ordenes: BTreeMap<PathBuf, (Por, bool)>,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            lista: false,
            tam: 4,
            fila: 1,
            ocultas: false,
            barra: true,
            fondo: false,
            volumen: 80.0,
            ordenes: BTreeMap::new(),
        }
    }
}

const NOMBRES: [(&str, Por); 4] =
    [("nombre", Por::Nombre), ("fecha", Por::Fecha), ("tam", Por::Tam), ("tipo", Por::Tipo)];

fn archivo() -> Option<PathBuf> {
    let estado = std::env::var_os("XDG_STATE_HOME").filter(|c| !c.is_empty()).map(PathBuf::from);
    Some(estado.or_else(|| Some(std::env::home_dir()?.join(".local/state")))?.join("filles/ajustes.json"))
}

impl Ajustes {
    pub fn leer() -> Self {
        archivo().and_then(|r| std::fs::read_to_string(r).ok()).map(|t| Self::de_texto(&t)).unwrap_or_default()
    }

    fn de_texto(texto: &str) -> Self {
        let mut s = Self::default();
        let Ok(v) = serde_json::from_str::<Value>(texto) else { return s };
        let si = |k: &str, antes: bool| v[k].as_bool().unwrap_or(antes);
        let n = |k: &str, antes: usize, max: usize| v[k].as_u64().map_or(antes, |n| (n as usize).min(max - 1));
        (s.lista, s.ocultas, s.barra) = (si("lista", s.lista), si("ocultas", s.ocultas), si("barra", s.barra));
        s.fondo = si("fondo", s.fondo);
        (s.tam, s.fila) = (n("tam", s.tam, TAMANOS.len()), n("fila", s.fila, FILAS.len()));
        s.volumen = v["volumen"].as_f64().map_or(s.volumen, |n| (n as f32).clamp(0.0, 100.0));
        for (k, o) in v["ordenes"].as_object().into_iter().flatten() {
            if let Some((_, por)) = NOMBRES.iter().find(|x| o[0] == x.0) {
                s.ordenes.insert(k.into(), (*por, o[1] == true));
            }
        }
        s
    }

    fn a_texto(&self) -> String {
        let nombre = |p: Por| NOMBRES.iter().find(|x| x.1 == p).map_or("", |x| x.0);
        let ordenes: serde_json::Map<String, Value> = self
            .ordenes
            .iter()
            .filter_map(|(r, o)| Some((r.to_str()?.to_owned(), json!([nombre(o.0), o.1]))))
            .collect();
        json!({ "lista": self.lista, "tam": self.tam, "fila": self.fila, "ocultas": self.ocultas,
                "barra": self.barra, "fondo": self.fondo, "volumen": self.volumen, "ordenes": ordenes })
        .to_string()
    }

    pub fn guardar(&self) {
        let Some(r) = archivo() else { return };
        _ = std::fs::create_dir_all(r.parent().unwrap_or(&r)).and_then(|()| std::fs::write(&r, self.a_texto()));
    }

    /// Se guarda ya, sin tocar lo demás.
    pub fn poner_fondo(&mut self, si: bool) {
        self.fondo = si;
        Self { fondo: si, ..Self::leer() }.guardar();
    }

    pub fn orden(&self, carpeta: &Path) -> Orden {
        self.ordenes
            .get(carpeta)
            .map_or_else(Orden::default, |(por, al_reves)| Orden { por: *por, al_reves: *al_reves })
    }

    pub fn poner_orden(&mut self, carpeta: &Path, o: Orden) {
        if o == Orden::default() {
            self.ordenes.remove(carpeta);
        } else {
            self.ordenes.insert(carpeta.to_owned(), (o.por, o.al_reves));
        }
    }

    pub fn acercar(&mut self, pasos: isize) {
        let (n, hay) = if self.lista { (&mut self.fila, FILAS.len()) } else { (&mut self.tam, TAMANOS.len()) };
        *n = n.saturating_add_signed(pasos).min(hay - 1);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_guardan_y_se_leen_igual() {
        let mut a = Ajustes { lista: true, tam: 7, ocultas: true, fondo: true, ..Ajustes::default() };
        a.poner_orden(Path::new("/x"), Orden { por: Por::Fecha, al_reves: true });
        a.poner_orden(Path::new("/y"), Orden { por: Por::Tam, al_reves: true });
        a.poner_orden(Path::new("/y"), Orden::default());
        let b = Ajustes::de_texto(&a.a_texto());
        assert_eq!(a, b);
        assert_eq!(b.orden(Path::new("/x")), Orden { por: Por::Fecha, al_reves: true });
        assert_eq!(b.ordenes.len(), 1);
        assert_eq!(Ajustes::de_texto("roto"), Ajustes::default());
        assert_eq!(Ajustes::de_texto("{\"tam\": 99}").tam, TAMANOS.len() - 1);
    }
}
