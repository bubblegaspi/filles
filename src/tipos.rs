//! Qué es cada archivo, por su nombre: la misma lista de tipos que usa el resto del sistema (shared-mime-info).

use crate::idioma::t;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub struct Tipos {
    /// Por lo que va detrás de un punto: «png», «tar.gz».
    finales: HashMap<String, (u32, Arc<str>)>,
    enteros: HashMap<String, Arc<str>>,
    genericos: HashMap<String, String>,
}

pub fn tipos() -> &'static Tipos {
    static T: OnceLock<Tipos> = OnceLock::new();
    T.get_or_init(|| {
        let leer = |n| std::fs::read_to_string(format!("/usr/share/mime/{n}")).unwrap_or_default();
        Tipos::de(&leer("globs2"), &leer("generic-icons"))
    })
}

impl Tipos {
    fn de(globs: &str, genericos: &str) -> Self {
        let mut s = Self::default();
        for l in globs.lines().filter(|l| !l.starts_with('#')) {
            let mut p = l.split(':');
            let (Some(peso), Some(tipo), Some(patron)) = (p.next(), p.next(), p.next()) else { continue };
            let peso = peso.parse().unwrap_or(50);
            let comodin = |x: &str| x.contains(['*', '?', '[']);
            match patron.strip_prefix("*.") {
                Some(f) if !comodin(f) => {
                    let e = s.finales.entry(f.to_lowercase()).or_insert((0, "".into()));
                    if peso > e.0 {
                        *e = (peso, tipo.into());
                    }
                }
                None if !comodin(patron) => _ = s.enteros.insert(patron.to_lowercase(), tipo.into()),
                _ => {}
            }
        }
        s.genericos = genericos.lines().filter_map(|l| l.split_once(':')).map(|(a, b)| (a.into(), b.into())).collect();
        s
    }

    pub fn de_nombre(&self, nombre: &str) -> Option<Arc<str>> {
        let n = nombre.to_lowercase();
        if let Some(x) = self.enteros.get(&n) {
            return Some(x.clone());
        }
        // El final más largo que se conozca: «tar.gz» antes que «gz».
        n.match_indices('.').find_map(|(i, _)| Some(self.finales.get(&n[i + 1..])?.1.clone()))
    }

    /// Los nombres que puede tener su icono en un tema, del más exacto al que tienen todos.
    pub fn iconos(&self, tipo: &str) -> Vec<String> {
        let mut v = vec![tipo.replace('/', "-")];
        v.extend(self.genericos.get(tipo).cloned());
        v.push(format!("{}-x-generic", tipo.split('/').next().unwrap_or_default()));
        v.extend(["text-x-generic".into(), "unknown".into()]);
        v
    }
}

/// Lo que se lee en la columna «Tipo».
pub fn descripcion(tipo: &str, nombre: &str) -> String {
    let que = match tipo.split_once('/') {
        Some(("image", _)) => t("Imagen", "Image"),
        Some(("video", _)) => t("Vídeo", "Video"),
        Some(("audio", _)) => t("Audio", "Audio"),
        Some(("font", _)) => t("Letra", "Font"),
        Some(("text", _)) => t("Texto", "Text"),
        Some((_, x)) if ["zip", "compress", "-tar", "7z", "rar", "zstd", "gzip"].iter().any(|k| x.contains(k)) => {
            t("Comprimido", "Archive")
        }
        Some((_, x))
            if ["pdf", "document", "msword", "epub", "sheet", "presentation"].iter().any(|k| x.contains(k)) =>
        {
            t("Documento", "Document")
        }
        Some((_, x)) if x.contains("executable") || x.contains("appimage") => t("Programa", "Program"),
        _ => t("Archivo", "File"),
    };
    match nombre.rsplit_once('.') {
        Some((a, e)) if !a.is_empty() && (1..=5).contains(&e.len()) => format!("{que} {}", e.to_uppercase()),
        _ => que.to_owned(),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn gana_el_final_mas_largo_y_el_de_mas_peso() {
        let globs = "# nota\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n60:image/png:*.png\n\
                     10:otra/cosa:*.png\n50:text/x-makefile:makefile\n50:x/y:*.[ch]\n";
        let t = Tipos::de(globs, "application/gzip:package-x-generic\n");
        let de = |n: &str| t.de_nombre(n).map(|x| x.to_string());
        assert_eq!(de("a.b.tar.gz").unwrap(), "application/x-compressed-tar");
        assert_eq!(de("cosa.GZ").unwrap(), "application/gzip");
        assert_eq!(de("Foto.PNG").unwrap(), "image/png");
        assert_eq!(de("Makefile").unwrap(), "text/x-makefile");
        assert_eq!(de("sin nada"), None);
        assert_eq!(t.iconos("application/gzip")[..2], ["application-gzip", "package-x-generic"]);
    }
}
