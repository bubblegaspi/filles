//! Los programas instalados y cuáles abren cada tipo de archivo, como lo apuntan todos los escritorios: los `.desktop` y
//! `mimeapps.list`.

use crate::idioma::espanol;
use crate::lugares::casa;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct Programa {
    /// `org.gnome.Loupe.desktop`: con lo que se le conoce.
    pub id: String,
    pub nombre: String,
    pub icono: String,
    pub archivo: PathBuf,
    tipos: Vec<String>,
    /// No quiere salir en las listas.
    oculto: bool,
}

/// Los que hay para un tipo: primero el de siempre, luego los que lo conocen y después el resto.
#[derive(Default)]
pub struct Lista {
    pub todos: Vec<Programa>,
    pub sirven: usize,
    /// El primero es el que lo abre ahora.
    pub hay_puesto: bool,
}

fn carpetas() -> Vec<PathBuf> {
    let suya = std::env::var_os("XDG_DATA_HOME").filter(|c| !c.is_empty()).map(PathBuf::from);
    let datos = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let datos = if datos.is_empty() { "/usr/local/share:/usr/share" } else { &datos };
    std::iter::once(suya.unwrap_or_else(|| casa().join(".local/share")))
        .chain(datos.split(':').map(PathBuf::from))
        .map(|d| d.join("applications"))
        .collect()
}

fn config() -> PathBuf {
    let suya = std::env::var_os("XDG_CONFIG_HOME").filter(|c| !c.is_empty()).map(PathBuf::from);
    suya.unwrap_or_else(|| casa().join(".config"))
}

pub fn para(tipo: &str) -> Lista {
    let carpetas = carpetas();
    let leer = |r: &Path| std::fs::read_to_string(r).unwrap_or_default();
    // Manda lo del usuario; después, lo que traiga el sistema.
    let listas: Vec<_> =
        std::iter::once(config()).chain(carpetas.iter().cloned()).map(|d| leer(&d.join("mimeapps.list"))).collect();
    ordenar(instalados(&carpetas), &listas, &familia(tipo, &leer(Path::new("/usr/share/mime/subclasses"))))
}

/// El tipo y de los que es un caso: un `.rs` también es texto.
fn familia(tipo: &str, subclases: &str) -> Vec<String> {
    let mut v = vec![tipo.to_owned()];
    let mut i = 0;
    while i < v.len() {
        let padres =
            subclases.lines().filter_map(|l| l.split_once(' ')).filter(|x| x.0 == v[i]).map(|x| x.1.to_owned());
        let padres: Vec<_> = padres.filter(|p| !v.contains(p)).collect();
        v.extend(padres);
        i += 1;
    }
    if v.iter().any(|x| x.starts_with("text/")) && !v.iter().any(|x| x == "text/plain") {
        v.push("text/plain".into());
    }
    v
}

fn instalados(carpetas: &[PathBuf]) -> Vec<Programa> {
    fn mirar(d: &Path, antes: &str, honda: usize, v: &mut Vec<(String, PathBuf)>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let n = format!("{antes}{}", e.file_name().to_string_lossy());
            if n.ends_with(".desktop") {
                v.push((n, e.path()));
            } else if honda < 3 && e.path().is_dir() {
                mirar(&e.path(), &format!("{n}-"), honda + 1, v);
            }
        }
    }
    let (mut vistos, mut v) = (HashSet::new(), vec![]);
    for c in carpetas {
        let mut suyos = vec![];
        mirar(c, "", 0, &mut suyos);
        for (id, r) in suyos {
            // El de la carpeta del usuario tapa al del sistema, aunque sea para quitarlo.
            if vistos.insert(id.clone()) {
                v.extend(std::fs::read_to_string(&r).ok().and_then(|s| programa(id, r, &s, espanol())));
            }
        }
    }
    v
}

/// Solo los que se pueden abrir con un archivo.
fn programa(id: String, archivo: PathBuf, texto: &str, es: bool) -> Option<Programa> {
    let mut d = HashMap::new();
    for l in texto.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('[')) {
        if let Some((k, v)) = l.split_once('=') {
            d.entry(k.trim()).or_insert(v.trim());
        }
    }
    let si = |k: &str| d.get(k).is_some_and(|v| *v == "true");
    let exec = d.get("Exec")?;
    if si("Hidden") || d.get("Type").is_some_and(|x| *x != "Application") {
        return None;
    }
    if !["%f", "%F", "%u", "%U"].iter().any(|x| exec.contains(x)) {
        return None;
    }
    let nombre = d.get("Name[es]").filter(|_| es).or(d.get("Name"))?;
    let icono = d.get("Icon").copied().unwrap_or_default();
    let sin_final =
        [".png", ".svg", ".xpm"].iter().find_map(|f| icono.strip_suffix(f)).filter(|_| !icono.starts_with('/'));
    Some(Programa {
        id,
        nombre: (*nombre).to_owned(),
        icono: sin_final.unwrap_or(icono).to_owned(),
        archivo,
        tipos: d.get("MimeType").into_iter().flat_map(|m| m.split(';')).map(str::to_owned).collect(),
        oculto: si("NoDisplay"),
    })
}

/// Lo que dice una parte de `mimeapps.list` de un tipo.
fn apuntados<'a>(lista: &'a str, parte: &str, tipo: &str) -> Vec<&'a str> {
    let dentro = lista.lines().skip_while(|l| l.trim() != parte).skip(1).take_while(|l| !l.starts_with('['));
    let suyos = dentro.filter_map(|l| l.split_once('=')).filter(|x| x.0.trim() == tipo);
    suyos.flat_map(|x| x.1.split(';')).map(str::trim).filter(|x| !x.is_empty()).collect()
}

fn ordenar(mut hay: Vec<Programa>, listas: &[String], familia: &[String]) -> Lista {
    hay.sort_by_cached_key(|p| p.nombre.to_lowercase());
    let mut orden: Vec<String> = vec![];
    let mut puesto = None;
    for tipo in familia {
        let en =
            |parte: &str| listas.iter().flat_map(|l| apuntados(l, parte, tipo)).map(str::to_owned).collect::<Vec<_>>();
        let quitados = en("[Removed Associations]");
        let puestos = en("[Default Applications]");
        puesto = puesto.or_else(|| puestos.iter().find(|id| hay.iter().any(|p| p.id == **id)).cloned());
        let lo_dicen = hay.iter().filter(|p| p.tipos.contains(tipo) && !quitados.contains(&p.id)).map(|p| p.id.clone());
        orden.extend(puestos.iter().cloned().chain(en("[Added Associations]")).chain(lo_dicen));
        // Sin nada apuntado, se abre con el primero que lo conozca.
        puesto = puesto.or_else(|| orden.iter().find(|id| hay.iter().any(|p| p.id == **id)).cloned());
    }
    let hay_puesto = puesto.is_some();
    // Los ocultos suelen ser el mismo programa otra vez: solo cuenta el que ya esté puesto.
    hay.retain(|p| !p.oculto || puesto.as_ref() == Some(&p.id));
    let mut todos = vec![];
    for id in puesto.into_iter().chain(orden) {
        if let Some(i) = hay.iter().position(|p| p.id == id) {
            todos.push(hay.remove(i));
        }
    }
    let sirven = todos.len();
    todos.extend(hay);
    Lista { todos, sirven, hay_puesto }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn uno(id: &str, mas: &str) -> Option<Programa> {
        let texto = format!(
            "# x\n[Desktop Entry]\nType=Application\nName={id}\nName[es]=El {id}\n{mas}\n[Desktop Action a]\nName=No\n"
        );
        programa(format!("{id}.desktop"), "/x".into(), &texto, false)
    }

    #[test]
    fn se_leen_los_que_abren_archivos() {
        let p = uno("a", "Exec=a %U\nIcon=a.png\nMimeType=image/png;image/jpeg;").unwrap();
        assert_eq!((p.nombre.as_str(), p.icono.as_str(), p.tipos.contains(&"image/jpeg".into())), ("a", "a", true));
        assert_eq!(uno("juego", "Exec=steam steam://rungameid/1"), None);
        assert_eq!(uno("b", "Exec=b %f\nHidden=true"), None);
    }

    #[test]
    fn primero_el_puesto_luego_los_que_sirven_y_despues_el_resto() {
        let hay = || {
            vec![
                uno("zeta", "Exec=z %f").unwrap(),
                uno("nada", "Exec=n %f\nNoDisplay=true").unwrap(),
                uno("texto", "Exec=t %f\nMimeType=text/plain;").unwrap(),
                uno("rust", "Exec=r %f\nMimeType=text/rust;").unwrap(),
                uno("fuera", "Exec=r %f\nMimeType=text/rust;").unwrap(),
                uno("mio", "Exec=m %f\nNoDisplay=true").unwrap(),
                uno("otra-vez", "Exec=r %f\nMimeType=text/rust;\nNoDisplay=true").unwrap(),
            ]
        };
        let suya = "[Default Applications]\ntext/rust=no-esta.desktop;mio.desktop;\n[Removed Associations]\ntext/rust=fuera.desktop;\n";
        let f = familia("text/rust", "text/x text/y\ntext/rust text/plain\n");
        assert_eq!(f, ["text/rust", "text/plain"]);
        let l = ordenar(hay(), &[suya.into()], &f);
        let n: Vec<_> = l.todos.iter().map(|p| p.nombre.as_str()).collect();
        assert_eq!((n, l.sirven, l.hay_puesto), (vec!["mio", "rust", "texto", "fuera", "zeta"], 3, true));
        let l = ordenar(hay(), &[], &["image/png".into()]);
        assert_eq!((l.sirven, l.hay_puesto), (0, false));
    }
}
