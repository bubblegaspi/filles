//! Lo que hay en una carpeta, en qué orden se ve, y las búsquedas dentro de ella.

use crate::idioma::t;
use crate::papelera;
use crate::texto::{Clave, plano};
use crate::tipos::tipos;
use rayon::prelude::*;
use std::collections::VecDeque;
use std::fs::Metadata;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, mpsc};
use std::time::{Instant, SystemTime};

pub struct Entrada {
    pub ruta: PathBuf,
    pub nombre: String,
    pub carpeta: bool,
    pub enlace: bool,
    pub tipo: Arc<str>,
    pub tam: u64,
    pub fecha: Option<SystemTime>,
    pub clave: Clave,
    /// En una búsqueda, en qué subcarpeta está; en la papelera, dónde estaba. Vacío si está en la misma.
    pub dentro: String,
}

impl Entrada {
    fn nueva(ruta: PathBuf, enlace: bool, dentro: String) -> Self {
        let nombre = ruta.file_name().unwrap_or(ruta.as_os_str()).to_string_lossy().into_owned();
        // Un enlace roto también se ve.
        let m = std::fs::metadata(&ruta).or_else(|_| std::fs::symlink_metadata(&ruta)).ok();
        let carpeta = m.as_ref().is_some_and(Metadata::is_dir);
        let tipo = if carpeta { "inode/directory".into() } else { tipo(&ruta, &nombre, m.as_ref()) };
        let tam = m.as_ref().map_or(0, Metadata::len);
        let fecha = m.and_then(|m| m.modified().ok());
        let clave = if carpeta { Clave::nueva(&nombre) } else { Clave::de_archivo(&nombre) };
        Self { clave, nombre, ruta, carpeta, enlace, tipo, tam, fecha, dentro }
    }

    /// Una suelta, de fuera de la carpeta que se ve.
    pub fn de(ruta: PathBuf) -> Self {
        let enlace = ruta.is_symlink();
        Self::nueva(ruta, enlace, String::new())
    }

    pub fn oculta(&self) -> bool {
        self.nombre.starts_with('.')
    }
}

fn tipo(ruta: &Path, nombre: &str, m: Option<&Metadata>) -> Arc<str> {
    let por_dentro = || match m.filter(|m| m.is_file()) {
        Some(m) if m.permissions().mode() & 0o111 != 0 => "application/x-executable",
        Some(_) if es_texto(ruta) => "text/plain",
        _ => "application/octet-stream",
    };
    tipos().de_nombre(nombre).unwrap_or_else(|| por_dentro().into())
}

/// Los que no dicen nada con su nombre casi siempre son de configuración: basta con mirar cómo empiezan.
fn es_texto(ruta: &Path) -> bool {
    let mut inicio = vec![];
    let leido = std::fs::File::open(ruta).and_then(|f| f.take(256).read_to_end(&mut inicio));
    leido.is_ok() && son_letras(&inicio)
}

/// Un texto, sea de la época que sea, no lleva caracteres de control.
pub fn son_letras(v: &[u8]) -> bool {
    !v.iter().any(|b| *b < 32 && !b"\n\r\t\x08\x0c\x1b".contains(b))
}

/// Lo de todas las papeleras, y dónde estaba cada cosa.
fn leer_papelera() -> Vec<Arc<Entrada>> {
    let casa = crate::lugares::casa();
    let una = |r: PathBuf| {
        let era = papelera::nota_de(&r).and_then(|n| papelera::original(&n));
        let dentro = era.as_deref().and_then(Path::parent).map(|d| match d.strip_prefix(&casa) {
            Ok(resto) if resto.as_os_str().is_empty() => "~".into(),
            Ok(resto) => format!("~/{}", resto.display()),
            Err(_) => d.display().to_string(),
        });
        let enlace = r.is_symlink();
        Arc::new(Entrada::nueva(r, enlace, dentro.unwrap_or_default()))
    };
    papelera::Papelera::del_usuario().todo().into_par_iter().with_min_len(64).map(una).collect()
}

/// Sin orden ninguno.
pub fn leer(carpeta: &Path) -> Result<Vec<Arc<Entrada>>, String> {
    if carpeta == crate::lugares::papelera() {
        return Ok(leer_papelera());
    }
    let entradas = std::fs::read_dir(carpeta).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => t("Esta carpeta ya no está.", "This folder is gone.").to_owned(),
        std::io::ErrorKind::PermissionDenied => {
            t("No tienes permiso para ver esta carpeta.", "You are not allowed to see this folder.").to_owned()
        }
        std::io::ErrorKind::NotADirectory => t("Esto no es una carpeta.", "This is not a folder.").to_owned(),
        _ => e.to_string(),
    })?;
    let v: Vec<_> = entradas.flatten().map(|e| (e.path(), e.file_type().is_ok_and(|t| t.is_symlink()))).collect();
    Ok(v.into_par_iter().with_min_len(64).map(|(r, e)| Arc::new(Entrada::nueva(r, e, String::new()))).collect())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Por {
    Nombre,
    Fecha,
    Tam,
    Tipo,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Orden {
    pub por: Por,
    pub al_reves: bool,
}

impl Default for Orden {
    fn default() -> Self {
        Self { por: Por::Nombre, al_reves: false }
    }
}

/// Las carpetas van siempre primero, y lo que empata se ordena por nombre.
pub fn ordenar(v: &mut [Arc<Entrada>], orden: Orden) {
    v.par_sort_by(|a, b| {
        let nombre = || a.clave.cmp(&b.clave).then_with(|| a.nombre.cmp(&b.nombre));
        let o = match orden.por {
            Por::Nombre => nombre(),
            Por::Fecha => a.fecha.cmp(&b.fecha),
            Por::Tam if a.carpeta && b.carpeta => return nombre(),
            Por::Tam => a.tam.cmp(&b.tam),
            Por::Tipo => a.tipo.cmp(&b.tipo),
        };
        let o = if orden.al_reves { o.reverse() } else { o };
        b.carpeta.cmp(&a.carpeta).then(o).then_with(nombre)
    });
}

/// Las palabras de una búsqueda: tienen que estar todas, en cualquier orden.
pub struct Busqueda(Vec<String>);

impl Busqueda {
    pub fn nueva(texto: &str) -> Self {
        Self(plano(texto).split_whitespace().map(str::to_owned).collect())
    }

    pub fn vacia(&self) -> bool {
        self.0.is_empty()
    }

    pub fn vale(&self, nombre: &str) -> bool {
        let n = plano(nombre);
        self.0.iter().all(|p| n.contains(p))
    }
}

/// Más no se miran una por una; mejor escribir otra letra.
const MAXIMO: usize = 2000;

/// Busca en las subcarpetas, de las más cercanas a las más hondas. Se detiene al soltarlo.
pub struct Buscador {
    fin: Arc<AtomicBool>,
    halladas: mpsc::Receiver<Vec<Arc<Entrada>>>,
}

impl Drop for Buscador {
    fn drop(&mut self) {
        self.fin.store(true, Relaxed);
    }
}

impl Buscador {
    pub fn nuevo(raiz: PathBuf, que: Busqueda, ocultas: bool, avisar: impl Fn() + Send + 'static) -> Self {
        let fin = Arc::new(AtomicBool::new(false));
        let (mandar, halladas) = mpsc::channel();
        let suyo = fin.clone();
        std::thread::spawn(move || {
            buscar(&raiz, &que, ocultas, &suyo, &mut |v| _ = mandar.send(v).map(|()| avisar()));
            drop(mandar);
            avisar();
        });
        Self { fin, halladas }
    }

    /// Lo nuevo desde la última vez, y si sigue buscando.
    pub fn recoger(&self) -> (Vec<Arc<Entrada>>, bool) {
        let mut v = vec![];
        loop {
            match self.halladas.try_recv() {
                Ok(x) => v.extend(x),
                Err(e) => return (v, e == mpsc::TryRecvError::Empty),
            }
        }
    }
}

fn buscar(raiz: &Path, que: &Busqueda, ocultas: bool, fin: &AtomicBool, dar: &mut dyn FnMut(Vec<Arc<Entrada>>)) {
    let mut pendientes = VecDeque::from([raiz.to_owned()]);
    let (mut juntas, mut total, mut ultima) = (vec![], 0, Instant::now());
    while let Some(d) = pendientes.pop_front() {
        let Ok(entradas) = std::fs::read_dir(&d) else { continue };
        let dentro = d.strip_prefix(raiz).unwrap_or(&d).to_string_lossy().into_owned();
        for e in entradas.flatten() {
            if fin.load(Relaxed) || total >= MAXIMO {
                break;
            }
            let (nombre, tipo) = (e.file_name(), e.file_type().ok());
            let nombre = nombre.to_string_lossy();
            if !ocultas && nombre.starts_with('.') {
                continue;
            }
            // Los de la primera carpeta ya se ven: se filtran sin leer nada.
            if d != raiz && que.vale(&nombre) {
                juntas.push(Arc::new(Entrada::nueva(e.path(), tipo.is_some_and(|t| t.is_symlink()), dentro.clone())));
                total += 1;
            }
            let ruta = e.path();
            let del_sistema = ["/proc", "/sys", "/dev", "/run"].iter().any(|s| ruta == Path::new(s));
            if tipo.is_some_and(|t| t.is_dir()) && !del_sistema {
                pendientes.push_back(ruta);
            }
        }
        if !juntas.is_empty() && (ultima.elapsed().as_millis() > 60 || pendientes.is_empty()) {
            dar(std::mem::take(&mut juntas));
            ultima = Instant::now();
        }
        if fin.load(Relaxed) || total >= MAXIMO {
            break;
        }
    }
    if !juntas.is_empty() {
        dar(juntas);
    }
}

#[cfg(test)]
pub mod pruebas {
    use super::*;

    /// Una carpeta de usar y tirar. Lo que acaba en «/» es otra carpeta.
    pub fn con(que: &str, cosas: &[&str]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("filles-{que}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for c in cosas {
            let r = d.join(c);
            if c.ends_with('/') {
                std::fs::create_dir_all(r).unwrap();
            } else {
                std::fs::create_dir_all(r.parent().unwrap()).unwrap();
                std::fs::write(r, "x".repeat(c.len())).unwrap();
            }
        }
        d
    }

    fn nombres(v: &[Arc<Entrada>]) -> Vec<&str> {
        v.iter().map(|e| e.nombre.as_str()).collect()
    }

    #[test]
    fn las_carpetas_van_primero_en_cualquier_orden() {
        let d = con("orden", &["b 10.txt", "b 9.txt", "zeta/", "Alfa/", "un nombre largo.png"]);
        std::os::unix::fs::symlink("no existe", d.join("roto")).unwrap();
        let mut v = leer(&d).unwrap();
        ordenar(&mut v, Orden::default());
        assert_eq!(nombres(&v), ["Alfa", "zeta", "b 9.txt", "b 10.txt", "roto", "un nombre largo.png"]);
        assert!(v[4].enlace);
        ordenar(&mut v, Orden { por: Por::Nombre, al_reves: true });
        assert_eq!(nombres(&v), ["zeta", "Alfa", "un nombre largo.png", "roto", "b 10.txt", "b 9.txt"]);
        ordenar(&mut v, Orden { por: Por::Tam, al_reves: true });
        assert_eq!(nombres(&v)[..3], ["Alfa", "zeta", "un nombre largo.png"]);
        std::fs::remove_dir_all(d).unwrap();
        assert!(leer(Path::new("/no/existe")).is_err());
    }

    #[test]
    fn busca_por_palabras_en_las_subcarpetas() {
        let nombres_de = |ocultas| {
            let d = con("buscar", &["Canción uno.mp3", "a/b/otra canción UNO.ogg", "a/dos.mp3", "a/.uno cancion/x"]);
            let b = Buscador::nuevo(d.clone(), Busqueda::nueva("uno cancion"), ocultas, || {});
            let mut v = vec![];
            loop {
                let (nuevas, sigue) = b.recoger();
                v.extend(nuevas);
                if !sigue {
                    break;
                }
            }
            std::fs::remove_dir_all(d).unwrap();
            v.iter().map(|e| (e.nombre.clone(), e.dentro.clone())).collect::<Vec<_>>()
        };
        // El de la propia carpeta no se repite: ya se ve.
        assert_eq!(nombres_de(false), [("otra canción UNO.ogg".to_owned(), "a/b".to_owned())]);
        assert_eq!(nombres_de(true).len(), 2);
    }
}
