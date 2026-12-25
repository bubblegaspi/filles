//! Los iconos del tema que tenga puesto el escritorio.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// De cada icono, su archivo.
#[derive(Default)]
pub struct Tema(HashMap<String, PathBuf>);

/// Lo que se ve siempre. Los de los programas son miles, y solo hacen falta para elegir uno.
const ARCHIVOS: &[&str] = &["mimetypes", "places", "devices"];
const PROGRAMAS: &[&str] = &["apps"];

fn casa() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| "/".into())
}

/// El que dice el escritorio.
fn elegido() -> String {
    let o = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "icon-theme"]).output();
    let n = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_owned()).unwrap_or_default();
    if n.is_empty() { "Adwaita".into() } else { n }
}

impl Tema {
    fn bases() -> Vec<PathBuf> {
        let mut bases = vec![casa().join(".local/share/icons"), casa().join(".icons")];
        let datos = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        let datos = if datos.is_empty() { "/usr/local/share:/usr/share" } else { &datos };
        bases.extend(datos.split(':').map(|d| Path::new(d).join("icons")));
        bases
    }

    pub fn del_escritorio() -> Self {
        Self::cargar(&Self::bases(), &elegido(), ARCHIVOS)
    }

    pub fn de_programas() -> Self {
        let mut s = Self::cargar(&Self::bases(), &elegido(), PROGRAMAS);
        s.agregar(Path::new("/usr/share"), vec!["pixmaps".into()], &["pixmaps"]);
        s
    }

    fn cargar(bases: &[PathBuf], nombre: &str, que: &[&str]) -> Self {
        let mut s = Self::default();
        let mut cola = vec![nombre.to_owned()];
        let mut i = 0;
        while i < cola.len() {
            // Un tema puede estar repartido, y el índice venir solo en una parte: el del usuario casi nunca lo trae.
            let indices: Vec<_> = bases
                .iter()
                .filter_map(|b| std::fs::read_to_string(b.join(&cola[i]).join("index.theme")).ok())
                .collect();
            let valor = |k: &str| -> Vec<String> {
                let suyos = indices
                    .iter()
                    .filter_map(|t| t.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')));
                let mut v = vec![];
                for x in suyos.flat_map(|v| v.split(',')).map(str::trim).filter(|x| !x.is_empty()) {
                    if !v.iter().any(|y| y == x) {
                        v.push(x.to_owned());
                    }
                }
                v
            };
            let suyas = valor("Directories");
            bases.iter().for_each(|b| s.agregar(&b.join(&cola[i]), suyas.clone(), que));
            for h in valor("Inherits") {
                if !cola.contains(&h) {
                    cola.push(h);
                }
            }
            i += 1;
            // Los programas dejan ahí el suyo, tenga lo que tenga el tema.
            if i == cola.len() && que == PROGRAMAS && !cola.iter().any(|c| c == "hicolor") {
                cola.push("hicolor".into());
            }
        }
        for ultimo in ["Adwaita", "hicolor"] {
            if !cola.iter().any(|c| c == ultimo) {
                bases.iter().for_each(|b| {
                    s.agregar(&b.join(ultimo), vec!["scalable/places".into(), "scalable/mimetypes".into()], que)
                });
            }
        }
        s
    }

    /// Lo que ya estuviera, de un tema anterior o a mayor tamaño, se queda.
    fn agregar(&mut self, tema: &Path, mut carpetas: Vec<String>, que: &[&str]) {
        carpetas.retain(|c| que.iter().any(|x| c.contains(x)) && !c.contains("symbolic") && !c.contains('@'));
        let medida = |c: &String| {
            let numero = |p: &str| p.split('x').next().and_then(|n| n.parse::<u32>().ok());
            match c.split('/').find_map(numero).unwrap_or(0) {
                _ if c.contains("scalable") => u32::MAX,
                // Los enormes tardan en leerse y no se ven mejor.
                n if n > 256 => 1,
                n => n,
            }
        };
        carpetas.sort_by_key(|c| std::cmp::Reverse(medida(c)));
        for c in carpetas {
            for e in std::fs::read_dir(tema.join(c)).into_iter().flatten().flatten() {
                let r = e.path();
                if r.extension().is_some_and(|e| e == "svg" || e == "png") {
                    let n = r.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    self.0.entry(n).or_insert(r);
                }
            }
        }
    }

    pub fn buscar(&self, nombres: &[String]) -> Option<&Path> {
        nombres.iter().find_map(|n| self.0.get(n)).map(PathBuf::as_path)
    }
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn hereda_y_prefiere_lo_mas_grande() {
        let d = crate::leer::pruebas::con(
            "temas",
            &[
                "uno/places/16/folder.png",
                "uno/places/scalable/folder.svg",
                "uno/apps/scalable/x.svg",
                "dos/mimetypes/48/text-plain.png",
                "dos/places/48/folder.png",
            ],
        );
        std::fs::write(
            d.join("uno/index.theme"),
            "[Icon Theme]\nInherits=dos\nDirectories=places/16,places/scalable,apps/scalable\n",
        )
        .unwrap();
        std::fs::write(d.join("dos/index.theme"), "[Icon Theme]\nDirectories=mimetypes/48,places/48\n").unwrap();
        let t = super::Tema::cargar(std::slice::from_ref(&d), "uno", super::ARCHIVOS);
        let de = |n: &str| t.buscar(&["nada".into(), n.into()]).map(|r| r.strip_prefix(&d).unwrap().to_owned());
        assert_eq!(de("folder").unwrap(), std::path::Path::new("uno/places/scalable/folder.svg"));
        assert_eq!(de("text-plain").unwrap(), std::path::Path::new("dos/mimetypes/48/text-plain.png"));
        assert_eq!(de("x"), None);
        let t = super::Tema::cargar(std::slice::from_ref(&d), "uno", super::PROGRAMAS);
        assert!(t.buscar(&["x".into()]).is_some() && t.buscar(&["folder".into()]).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn lo_del_usuario_vale_aunque_no_traiga_indice() {
        let d = crate::leer::pruebas::con(
            "temas-partidos",
            &["suyo/hicolor/apps/64/mio.png", "todos/hicolor/apps/64/x.png"],
        );
        std::fs::write(d.join("todos/hicolor/index.theme"), "[Icon Theme]\nDirectories=apps/64\n").unwrap();
        let t = super::Tema::cargar(&[d.join("suyo"), d.join("todos")], "nada", super::PROGRAMAS);
        assert!(t.buscar(&["mio".into()]).is_some() && t.buscar(&["x".into()]).is_some());
        std::fs::remove_dir_all(d).unwrap();
    }
}
