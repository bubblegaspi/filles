//! Copiar, mover y borrar, cada cosa en su hilo. Tres reglas: nunca se pisa nada sin preguntar, y lo que se reemplaza va
//! a la papelera; lo que aún se está copiando tiene otro nombre, así que nada a medias parece entero; y un original solo
//! se quita cuando su copia ya está escrita en el disco. Todo apunta cómo deshacerse.

use crate::comprimidos;
use crate::idioma::t;
use crate::papelera::{Papelera, archivo_de, borrar_del_todo, hay, nota_de, original, renombrar};
use crate::texto::peso;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io::{Error, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant, SystemTime};

/// Lo que se copia de una vez: también cada cuánto se puede cancelar.
const TROZO: usize = 8 << 20;

#[derive(Clone, Debug)]
pub enum Pedido {
    Llevar {
        de: Vec<PathBuf>,
        a: PathBuf,
        mover: bool,
    },
    Tirar(Vec<PathBuf>),
    /// De la papelera a donde estaban.
    Recuperar(Vec<PathBuf>),
    /// De la papelera a ninguna parte.
    Destruir(Vec<PathBuf>),
    /// Cada uno, a su carpeta dentro de `a`.
    Extraer {
        de: Vec<PathBuf>,
        a: PathBuf,
        clave: Option<String>,
    },
    /// Todo en un archivo nuevo, `a`.
    Comprimir {
        de: Vec<PathBuf>,
        a: PathBuf,
    },
    Deshacer(Hecho),
}

/// Cómo se deshace una cosa. Al hacerlo sale el contrario, que sirve para rehacerla.
#[derive(Clone, Debug, PartialEq)]
pub enum Paso {
    Volver {
        de: PathBuf,
        a: PathBuf,
    },
    /// Antes no estaba: a la papelera.
    Sobra(PathBuf),
    /// Está en la papelera con esta nota.
    Sacar(PathBuf),
    /// Los que tenía.
    Permisos(PathBuf, u32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hecho(pub Vec<Paso>);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Respuesta {
    Saltar,
    LosDos,
    /// Con dos carpetas, juntarlas.
    Reemplazar,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pregunta {
    pub llega: PathBuf,
    pub esta: PathBuf,
    pub carpetas: bool,
    /// Puede haber más preguntas como esta.
    pub mas: bool,
}

#[derive(Default)]
pub struct Resultado {
    pub hecho: Hecho,
    /// Lo que hay ahora donde antes no había.
    pub nuevas: Vec<PathBuf>,
    pub fallos: Vec<(PathBuf, String)>,
    /// Los comprimidos que no se sacaron porque piden contraseña, y si se dio una que no era.
    pub con_clave: Vec<PathBuf>,
    pub clave_mala: bool,
    pub cancelada: bool,
}

pub struct Avance {
    pub bytes: u64,
    pub total: u64,
    pub cosas: usize,
    pub cuantas: usize,
    /// Descontado lo que se tardó en contestar.
    pub inicio: Instant,
    pub pregunta: Option<Pregunta>,
    pub resultado: Option<Resultado>,
}

pub struct Tarea {
    /// Distinto en cada una.
    pub id: u64,
    pub pedido: Pedido,
    avance: Arc<Mutex<Avance>>,
    fin: Arc<AtomicBool>,
    respuestas: mpsc::Sender<(Respuesta, bool)>,
}

fn abrir(m: &Mutex<Avance>) -> MutexGuard<'_, Avance> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Tarea {
    pub fn nueva(pedido: Pedido, papelera: Papelera, avisar: impl Fn() + Send + 'static) -> Self {
        let avance = Arc::new(Mutex::new(Avance {
            bytes: 0,
            total: 0,
            cosas: 0,
            cuantas: 0,
            inicio: Instant::now(),
            pregunta: None,
            resultado: None,
        }));
        let fin = Arc::new(AtomicBool::new(false));
        let (respuestas, recibir) = mpsc::channel();
        let (suyo, su_fin, su_pedido) = (avance.clone(), fin.clone(), pedido.clone());
        std::thread::spawn(move || {
            let preguntar = |p: Pregunta| {
                let desde = Instant::now();
                abrir(&suyo).pregunta = Some(p);
                avisar();
                // Si la ventana ya no está, se para.
                let r = recibir.recv().ok();
                abrir(&suyo).inicio += desde.elapsed();
                r
            };
            let mut o = Obra::nueva(&papelera, &suyo, &su_fin, &preguntar, &avisar);
            o.hacer(su_pedido);
            let r = o.acabar();
            abrir(&suyo).resultado = Some(r);
            avisar();
        });
        static CUAL: AtomicU64 = AtomicU64::new(0);
        Self { id: CUAL.fetch_add(1, Relaxed), pedido, avance, fin, respuestas }
    }

    pub fn avance(&self) -> MutexGuard<'_, Avance> {
        abrir(&self.avance)
    }

    pub fn responder(&self, r: Respuesta, para_todos: bool) {
        self.avance().pregunta = None;
        _ = self.respuestas.send((r, para_todos));
    }

    pub fn cancelar(&self) {
        self.fin.store(true, Relaxed);
        self.responder(Respuesta::Saltar, false);
    }

    /// Si lee o escribe en algo de esa carpeta.
    pub fn toca(&self, carpeta: &Path) -> bool {
        let dentro = |r: &PathBuf| r.starts_with(carpeta);
        match &self.pedido {
            Pedido::Llevar { de, a, .. } | Pedido::Extraer { de, a, .. } | Pedido::Comprimir { de, a } => {
                dentro(a) || de.iter().any(dentro)
            }
            Pedido::Tirar(v) | Pedido::Recuperar(v) | Pedido::Destruir(v) => v.iter().any(dentro),
            Pedido::Deshacer(Hecho(v)) => v.iter().any(|p| match p {
                Paso::Volver { de, a } => dentro(de) || dentro(a),
                Paso::Sobra(r) | Paso::Sacar(r) | Paso::Permisos(r, _) => dentro(r),
            }),
        }
    }

    pub fn cancelada(&self) -> bool {
        self.fin.load(Relaxed)
    }
}

/// El nombre y su final: «copia» y «.tar.gz». Lo que empieza por punto no tiene final.
pub fn partir(nombre: &OsStr) -> (&OsStr, &OsStr) {
    let b = nombre.as_bytes();
    let punto = |b: &[u8]| b.iter().rposition(|c| *c == b'.').filter(|i| *i > 0 && b.len() - i <= 12);
    let Some(mut i) = punto(b) else { return (nombre, OsStr::new("")) };
    if let Some(j) = punto(&b[..i]).filter(|j| &b[*j..i] == b".tar") {
        i = j;
    }
    (OsStr::from_bytes(&b[..i]), OsStr::from_bytes(&b[i..]))
}

/// El mismo nombre, o el primero libre: «foto (2).jpg».
pub fn nombre_libre(ruta: &Path) -> PathBuf {
    if !hay(ruta) {
        return ruta.to_owned();
    }
    let nombre = ruta.file_name().unwrap_or_default();
    let (base, ext) = if ruta.is_dir() { (nombre, OsStr::new("")) } else { partir(nombre) };
    // «foto (2)» sigue por «foto (3)», no por «foto (2) (2)».
    let texto = base.as_bytes();
    let numerado = texto.strip_suffix(b")").and_then(|b| {
        let i = b.iter().rposition(|c| *c == b'(')?;
        let n: u32 = std::str::from_utf8(&b[i + 1..]).ok()?.parse().ok()?;
        Some((OsStr::from_bytes(b[..i].strip_suffix(b" ")?), n.checked_add(1)?))
    });
    let (base, desde) = numerado.unwrap_or((base, 2));
    let con = |n: u32| {
        let mut r = OsString::from(base);
        r.push(format!(" ({n})"));
        r.push(ext);
        ruta.with_file_name(r)
    };
    (desde..).map(con).find(|r| !hay(r)).unwrap_or_else(|| ruta.to_owned())
}

pub fn motivo(e: &Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => t("ya no está", "it is gone").into(),
        ErrorKind::PermissionDenied => t("no tienes permiso", "you are not allowed").into(),
        ErrorKind::StorageFull => t("no queda espacio en el disco", "the disk is full").into(),
        ErrorKind::QuotaExceeded => t("no te queda espacio", "you have no space left").into(),
        ErrorKind::ReadOnlyFilesystem => t("el disco es de solo lectura", "the disk is read-only").into(),
        ErrorKind::AlreadyExists => t("ya hay algo con ese nombre", "something already has that name").into(),
        ErrorKind::InvalidFilename => t("el nombre no vale ahí", "the name is not valid there").into(),
        ErrorKind::FileTooLarge => t("es demasiado grande para ese disco", "it is too big for that disk").into(),
        ErrorKind::InvalidInput => t("no se puede", "it cannot be done").into(),
        ErrorKind::Interrupted => t("cancelado", "cancelled").into(),
        _ => e.to_string(),
    }
}

/// Dónde se va haciendo algo que se llamará `a`: al lado, escondido y con un nombre que dice que está a medias.
fn parte_de(a: &Path) -> PathBuf {
    static CUAL: AtomicU64 = AtomicU64::new(0);
    a.with_file_name(format!(".filles-{}-{}.parte", std::process::id(), CUAL.fetch_add(1, Relaxed)))
}

/// Un archivo que ya se copió, para quitar el original si no ha cambiado mientras tanto.
struct Copiado {
    ruta: PathBuf,
    carpeta: bool,
    tam: u64,
    fecha: Option<SystemTime>,
}

struct Obra<'a> {
    papelera: &'a Papelera,
    avance: &'a Mutex<Avance>,
    fin: &'a AtomicBool,
    preguntar: &'a dyn Fn(Pregunta) -> Option<(Respuesta, bool)>,
    avisar: &'a dyn Fn(),
    /// Lo que se contestó para todos: con archivos y con carpetas.
    para_todos: [Option<Respuesta>; 2],
    ultimo_aviso: Instant,
    /// Copias acabadas cuyos originales faltan por quitar.
    por_quitar: Vec<(PathBuf, PathBuf, Vec<Copiado>)>,
    r: Resultado,
}

type Hacer = Result<(), Error>;

impl<'a> Obra<'a> {
    fn nueva(
        papelera: &'a Papelera,
        avance: &'a Mutex<Avance>,
        fin: &'a AtomicBool,
        preguntar: &'a dyn Fn(Pregunta) -> Option<(Respuesta, bool)>,
        avisar: &'a dyn Fn(),
    ) -> Self {
        let (r, para_todos) = (Resultado::default(), [None; 2]);
        Self {
            papelera,
            avance,
            fin,
            preguntar,
            avisar,
            para_todos,
            ultimo_aviso: Instant::now(),
            por_quitar: vec![],
            r,
        }
    }

    fn sigue(&self) -> bool {
        !self.fin.load(Relaxed)
    }

    fn fallo(&mut self, ruta: &Path, e: &Error) {
        if e.kind() != ErrorKind::Interrupted {
            self.r.fallos.push((ruta.to_owned(), motivo(e)));
        }
        // Con el disco lleno, lo demás tampoco va a caber.
        if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::ReadOnlyFilesystem) {
            self.fin.store(true, Relaxed);
        }
    }

    fn avanzar(&mut self, bytes: u64, cosas: usize) {
        let mut a = abrir(self.avance);
        a.bytes += bytes;
        a.cosas += cosas;
        drop(a);
        if self.ultimo_aviso.elapsed() > Duration::from_millis(80) {
            self.ultimo_aviso = Instant::now();
            (self.avisar)();
        }
    }

    fn hacer(&mut self, p: Pedido) {
        match p {
            Pedido::Llevar { de, a, mover } => self.llevar(&de, &a, mover),
            Pedido::Tirar(v) => self.cada_una(v, |s, r| {
                let nota = s.papelera.echar(&r)?;
                s.r.hecho.0.push(Paso::Sacar(nota));
                Ok(())
            }),
            Pedido::Recuperar(v) => self.cada_una(v, |s, r| {
                let nota = nota_de(&r).ok_or(ErrorKind::NotFound)?;
                s.sacar(&nota, true)
            }),
            Pedido::Destruir(v) => self.cada_una(v, |_, r| {
                let nota = nota_de(&r);
                borrar_del_todo(&r)?;
                nota.map_or(Ok(()), std::fs::remove_file)
            }),
            Pedido::Extraer { de, a, clave } => {
                abrir(self.avance).total = de.iter().map(|r| self.medir(r)).sum();
                self.cada_una(de, |s, r| s.extraer(&r, &a, clave.as_deref()));
            }
            Pedido::Comprimir { de, a } => {
                abrir(self.avance).total = de.iter().map(|r| self.medir(r)).sum();
                if let Err(e) = self.comprimir(&de, &a) {
                    self.fallo(&a, &e);
                }
            }
            Pedido::Deshacer(Hecho(mut pasos)) => {
                pasos.reverse();
                self.cada_una(pasos, Self::deshacer);
            }
        }
    }

    fn cada_una<T: Clone + Lugar>(&mut self, v: Vec<T>, mut hacer: impl FnMut(&mut Self, T) -> Hacer) {
        abrir(self.avance).cuantas = v.len();
        for x in v {
            if !self.sigue() {
                break;
            }
            if let Err(e) = hacer(self, x.clone()) {
                self.fallo(x.lugar(), &e);
            }
            self.avanzar(0, 1);
        }
        self.quitar_originales();
    }

    fn deshacer(&mut self, p: Paso) -> Hacer {
        match p {
            Paso::Volver { de, a } => {
                if hay(&a) {
                    return Err(ErrorKind::AlreadyExists.into());
                }
                if let Some(d) = a.parent() {
                    std::fs::create_dir_all(d)?;
                }
                self.mover(&de, &a)
            }
            Paso::Sobra(r) => {
                let nota = self.papelera.echar(&r)?;
                self.r.hecho.0.push(Paso::Sacar(nota));
                Ok(())
            }
            Paso::Permisos(r, modo) => {
                let antes = std::fs::symlink_metadata(&r)?.permissions().mode() & 0o7777;
                std::fs::set_permissions(&r, Permissions::from_mode(modo))?;
                self.r.hecho.0.push(Paso::Permisos(r, antes));
                Ok(())
            }
            Paso::Sacar(nota) => self.sacar(&nota, false),
        }
    }

    /// De la papelera a su sitio. Si está ocupado, o se le busca otro nombre o se deja.
    fn sacar(&mut self, nota: &Path, otro_nombre: bool) -> Hacer {
        let (archivo, era) = archivo_de(nota).zip(original(nota)).ok_or(ErrorKind::NotFound)?;
        let a = if otro_nombre { nombre_libre(&era) } else { era };
        if hay(&a) {
            return Err(ErrorKind::AlreadyExists.into());
        }
        if let Some(d) = a.parent() {
            std::fs::create_dir_all(d)?;
        }
        self.mover(&archivo, &a)?;
        // El contrario no es dejarlo en la papelera a mano, sino volver a tirarlo.
        if let Some(p) = self.r.hecho.0.last_mut().filter(|p| matches!(p, Paso::Volver { de, .. } if *de == a)) {
            *p = Paso::Sobra(a);
        }
        Ok(())
    }

    fn llevar(&mut self, de: &[PathBuf], a: &Path, mover: bool) {
        let destino = match std::fs::canonicalize(a).and_then(|c| Ok((std::fs::metadata(&c)?.dev(), c))) {
            Ok((disco, c)) => (disco, c),
            Err(e) => return self.fallo(a, &e),
        };
        abrir(self.avance).cuantas = de.len();
        // En el mismo disco, mover es solo cambiar de nombre.
        let se_copia = |r: &&PathBuf| !mover || std::fs::symlink_metadata(r).is_ok_and(|m| m.dev() != destino.0);
        let bytes: u64 = de.iter().filter(se_copia).map(|r| self.medir(r)).sum();
        if let Ok(s) = rustix::fs::statvfs(a)
            && bytes > s.f_bavail * s.f_frsize
        {
            let (hace, queda) = (peso(bytes), peso(s.f_bavail * s.f_frsize));
            let texto = match crate::idioma::espanol() {
                true => format!("no cabe: hacen falta {hace} y quedan {queda}"),
                false => format!("it does not fit: it needs {hace} and there is {queda}"),
            };
            return self.r.fallos.push((a.to_owned(), texto));
        }
        abrir(self.avance).total = bytes;
        let mas = de.len() > 1;
        for r in de {
            if !self.sigue() {
                break;
            }
            let Some(nombre) = r.file_name() else { continue };
            let aqui = r.parent().and_then(|p| std::fs::canonicalize(p).ok()).is_some_and(|p| p == destino.1);
            let es_carpeta = std::fs::symlink_metadata(r).is_ok_and(|m| m.is_dir());
            let hecho = if es_carpeta && std::fs::canonicalize(r).is_ok_and(|r| destino.1.starts_with(r)) {
                let no = t("no puede ir dentro de sí misma", "it cannot go inside itself");
                self.r.fallos.push((r.clone(), no.into()));
                Ok(())
            } else if aqui && mover {
                Ok(())
            } else {
                let sitio = a.join(nombre);
                let sitio = if aqui { nombre_libre(&sitio) } else { sitio };
                self.una(r, &sitio, mover, mas, true)
            };
            if let Err(e) = hecho {
                self.fallo(r, &e);
            }
            self.avanzar(0, 1);
        }
        self.quitar_originales();
    }

    fn medir(&self, r: &Path) -> u64 {
        match std::fs::symlink_metadata(r) {
            Ok(m) if m.is_file() => m.len(),
            Ok(m) if m.is_dir() && self.sigue() => {
                std::fs::read_dir(r).into_iter().flatten().flatten().map(|e| self.medir(&e.path())).sum()
            }
            _ => 0,
        }
    }

    /// Algo no se pudo reemplazar: vuelve lo que había.
    fn devolver(&mut self, nota: &Path, a: &Path) {
        if archivo_de(nota).is_some_and(|archivo| renombrar(&archivo, a).is_ok()) {
            _ = std::fs::remove_file(nota);
            self.r.hecho.0.retain(|p| !matches!(p, Paso::Sacar(n) if n == nota));
        }
    }

    /// Copia o mueve una cosa a un sitio exacto, preguntando si está ocupado.
    fn una(&mut self, de: &Path, a: &Path, mover: bool, mas: bool, primera: bool) -> Hacer {
        let mut a = a.to_owned();
        let mut quitar = false;
        if let Ok(esta) = std::fs::symlink_metadata(&a) {
            let llega = std::fs::symlink_metadata(de)?;
            if (llega.dev(), llega.ino()) == (esta.dev(), esta.ino()) {
                return Ok(());
            }
            let carpetas = llega.is_dir() && esta.is_dir();
            let r = match self.para_todos[carpetas as usize] {
                Some(r) => r,
                None => {
                    let p = Pregunta { llega: de.to_owned(), esta: a.clone(), carpetas, mas };
                    let Some((r, todos)) = (self.preguntar)(p) else {
                        self.fin.store(true, Relaxed);
                        return Err(ErrorKind::Interrupted.into());
                    };
                    if !self.sigue() {
                        return Err(ErrorKind::Interrupted.into());
                    }
                    self.para_todos[carpetas as usize] = todos.then_some(r);
                    r
                }
            };
            match r {
                Respuesta::Saltar => return Ok(()),
                Respuesta::LosDos => a = nombre_libre(&a),
                Respuesta::Reemplazar if carpetas => return self.juntar(de, &a, mover, primera),
                Respuesta::Reemplazar => quitar = true,
            }
        }
        if mover {
            let vieja = if quitar { Some(self.papelera.echar(&a)?) } else { None };
            self.r.hecho.0.extend(vieja.clone().map(Paso::Sacar));
            if let Err(e) = self.mover(de, &a) {
                vieja.iter().for_each(|nota| self.devolver(nota, &a));
                return Err(e);
            }
        } else {
            self.copiar(de, &a, quitar, None)?;
            self.r.hecho.0.push(Paso::Sobra(a.clone()));
        }
        if primera {
            self.r.nuevas.push(a);
        }
        Ok(())
    }

    /// Lo de una carpeta, dentro de otra que ya estaba.
    fn juntar(&mut self, de: &Path, a: &Path, mover: bool, primera: bool) -> Hacer {
        for e in std::fs::read_dir(de)?.flatten() {
            if !self.sigue() {
                return Err(ErrorKind::Interrupted.into());
            }
            if let Err(e2) = self.una(&e.path(), &a.join(e.file_name()), mover, true, false) {
                self.fallo(&e.path(), &e2);
            }
        }
        if mover {
            // Si se saltó algo, se queda.
            _ = std::fs::remove_dir(de);
        }
        if primera {
            self.r.nuevas.push(a.to_owned());
        }
        Ok(())
    }

    /// Mueve a un sitio libre. Entre discos, copia y deja apuntado quitar el original.
    fn mover(&mut self, de: &Path, a: &Path) -> Hacer {
        let nota = nota_de(de);
        match renombrar(de, a) {
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                let mut copiados = vec![];
                self.copiar(de, a, false, Some(&mut copiados))?;
                self.por_quitar.push((de.to_owned(), a.to_owned(), copiados));
                return Ok(());
            }
            otro => otro?,
        }
        if let Some(n) = nota {
            _ = std::fs::remove_file(n);
        }
        self.r.hecho.0.push(Paso::Volver { de: a.to_owned(), a: de.to_owned() });
        Ok(())
    }

    /// Los originales de lo movido entre discos, cuando las copias ya están escritas de verdad.
    fn quitar_originales(&mut self) {
        let v = std::mem::take(&mut self.por_quitar);
        let mut escrito = vec![];
        for (de, a, copiados) in v {
            let disco = std::fs::symlink_metadata(&a).map(|m| m.dev()).ok();
            if !escrito.contains(&disco) {
                let hecho = a.parent().map_or(Err(ErrorKind::NotFound.into()), File::open);
                if let Err(e) = hecho.and_then(|f| Ok(rustix::fs::syncfs(f)?)) {
                    self.fallo(&de, &e);
                    continue;
                }
                escrito.push(disco);
            }
            let nota = nota_de(&de);
            let mut entera = true;
            // Al revés: primero lo de dentro.
            for c in copiados.iter().rev() {
                let igual = |m: Metadata| c.carpeta || (m.len(), m.modified().ok()) == (c.tam, c.fecha);
                let hecho = match std::fs::symlink_metadata(&c.ruta).map(igual) {
                    Ok(true) if c.carpeta => std::fs::remove_dir(&c.ruta),
                    Ok(true) => std::fs::remove_file(&c.ruta),
                    Ok(false) => Err(ErrorKind::ResourceBusy.into()),
                    Err(e) => Err(e),
                };
                entera &= hecho.is_ok();
            }
            if entera {
                let paso = if nota.is_some() { Paso::Sobra(a) } else { Paso::Volver { de: a, a: de } };
                _ = nota.map(std::fs::remove_file);
                self.r.hecho.0.push(paso);
            } else {
                let no = t(
                    "se copió, pero no se pudo quitar el original",
                    "it was copied, but the original could not be removed",
                );
                self.r.fallos.push((de, no.into()));
                self.r.hecho.0.push(Paso::Sobra(a));
            }
        }
    }

    /// Ejecuta algo contando lo que lleva leído, según `leido`, de los `tam` que son.
    fn correr(&mut self, c: Command, clave: Option<&str>, tam: u64, leido: &dyn Fn(u32) -> Option<u64>) -> Hacer {
        let (mut antes, fin) = (0, self.fin);
        let hecho = comprimidos::correr(c, clave, &|| !fin.load(Relaxed), &mut |pid| {
            // Sin llegar al total: decir que ha acabado le toca a quien lo sabe.
            let va = leido(pid).unwrap_or(0).min(tam - tam / 100);
            self.avanzar(va.saturating_sub(antes), 0);
            antes = antes.max(va);
        });
        if hecho.is_ok() {
            self.avanzar(tam - antes, 0);
        }
        hecho
    }

    /// Se saca en una carpeta escondida. Si dentro solo hay una cosa, esa es la que queda; si no, la carpeta, con el
    /// nombre del archivo.
    fn extraer(&mut self, dicho: &Path, a: &Path, clave: Option<&str>) -> Hacer {
        let de = &std::fs::canonicalize(dicho)?;
        let como = a.join(comprimidos::sin_final(de.file_name().unwrap_or_default()));
        let parte = parte_de(&como);
        std::fs::create_dir(&parte)?;
        let hecho = comprimidos::orden_extraer(de, &parte, clave.is_some())
            .and_then(|c| self.correr(c, clave, self.medir(de), &|pid| comprimidos::leido_de(pid, de)))
            .and_then(|()| {
                let dentro: Vec<_> = std::fs::read_dir(&parte)?.flatten().map(|e| e.path()).collect();
                let (sale, sitio) = match dentro.as_slice() {
                    [] => return Err(Error::other(t("está vacío", "it is empty"))),
                    [una] => (una, a.join(una.file_name().unwrap_or_default())),
                    _ => (&parte, como.clone()),
                };
                // Para cambiar de sitio una carpeta hay que poder escribir en ella.
                let m = std::fs::symlink_metadata(sale)?;
                let modo = m.permissions().mode();
                if m.is_dir() && modo & 0o200 == 0 {
                    std::fs::set_permissions(sale, Permissions::from_mode(modo | 0o700))?;
                }
                self.estrenar(sale, &sitio)
            });
        // Lo que quede, incluida la carpeta escondida.
        if hay(&parte) {
            _ = borrar_del_todo(&parte);
        }
        // No es un fallo: falta preguntarla.
        if let Err(e) = &hecho
            && let Some(c) = e.get_ref().and_then(|e| e.downcast_ref::<comprimidos::Clave>())
        {
            self.r.con_clave.push(dicho.to_owned());
            self.r.clave_mala |= c.mala;
            return Ok(());
        }
        hecho
    }

    fn comprimir(&mut self, de: &[PathBuf], a: &Path) -> Hacer {
        let mut vistos = std::collections::HashSet::new();
        if !de.iter().all(|r| vistos.insert(r.file_name())) {
            let no = t("hay dos cosas con el mismo nombre", "two of the items have the same name");
            return Err(Error::other(no));
        }
        let parte = parte_de(a);
        let c = comprimidos::orden_comprimir(de, &parte, &a.to_string_lossy());
        // Aparte: `correr` también necesita el avance.
        let total = abrir(self.avance).total;
        let hecho = self.correr(c, None, total, &comprimidos::leido).and_then(|()| self.estrenar(&parte, a));
        if hecho.is_err() {
            _ = std::fs::remove_file(&parte);
        }
        hecho
    }

    /// Le pone su nombre a algo recién hecho, o el siguiente libre.
    fn estrenar(&mut self, parte: &Path, a: &Path) -> Hacer {
        let mut sitio = nombre_libre(a);
        while let Err(e) = renombrar(parte, &sitio) {
            // Alguien lo ha ocupado justo ahora.
            if e.kind() != ErrorKind::AlreadyExists {
                return Err(e);
            }
            sitio = nombre_libre(a);
        }
        self.r.hecho.0.push(Paso::Sobra(sitio.clone()));
        self.r.nuevas.push(sitio);
        Ok(())
    }

    /// Copia con otro nombre y lo pone al acabar. Con `quitar`, lo que había va antes a la papelera.
    fn copiar(&mut self, de: &Path, a: &Path, quitar: bool, copiados: Option<&mut Vec<Copiado>>) -> Hacer {
        let parte = parte_de(a);
        let mut suyos = vec![];
        let fallos = self.r.fallos.len();
        let mut hecho = self.duplicar(de, &parte, &mut suyos);
        if hecho.is_ok() && copiados.is_some() && self.r.fallos.len() > fallos {
            // Mover algo a medias sería perder lo que falta.
            hecho = Err(ErrorKind::PermissionDenied.into());
        }
        let hecho = hecho.and_then(|()| {
            let vieja = if quitar { Some(self.papelera.echar(a)?) } else { None };
            self.r.hecho.0.extend(vieja.clone().map(Paso::Sacar));
            renombrar(&parte, a).inspect_err(|_| vieja.iter().for_each(|nota| self.devolver(nota, a)))
        });
        match hecho {
            Ok(()) => copiados.map_or((), |c| *c = suyos),
            Err(e) => {
                _ = borrar_del_todo(&parte);
                return Err(e);
            }
        }
        Ok(())
    }

    /// La copia en sí: enlaces como enlaces, y con sus permisos y sus fechas.
    fn duplicar(&mut self, de: &Path, a: &Path, copiados: &mut Vec<Copiado>) -> Hacer {
        if !self.sigue() {
            return Err(ErrorKind::Interrupted.into());
        }
        let m = std::fs::symlink_metadata(de)?;
        let carpeta = m.is_dir();
        copiados.push(Copiado { ruta: de.to_owned(), carpeta, tam: m.len(), fecha: m.modified().ok() });
        if m.is_symlink() {
            return std::os::unix::fs::symlink(std::fs::read_link(de)?, a);
        }
        if m.is_file() {
            return self.duplicar_archivo(de, a, &m);
        }
        if !carpeta {
            let no = t("es un archivo especial", "it is a special file");
            return Err(Error::other(no));
        }
        let entradas = std::fs::read_dir(de)?;
        std::fs::DirBuilder::new().mode(0o700).create(a)?;
        let mut cola: VecDeque<_> = entradas.flatten().map(|e| (e.path(), e.file_name())).collect();
        while let Some((r, nombre)) = cola.pop_front() {
            match self.duplicar(&r, &a.join(nombre), copiados) {
                Err(e) if e.kind() == ErrorKind::Interrupted || !self.sigue() => return Err(e),
                Err(e) => {
                    self.fallo(&r, &e);
                    if !self.sigue() {
                        return Err(e);
                    }
                }
                Ok(()) => {}
            }
        }
        // Al final: la fecha cambiaría con cada cosa que se mete.
        if let (Ok(f), Ok(cuando)) = (File::open(a), m.modified()) {
            _ = f.set_modified(cuando);
        }
        _ = std::fs::set_permissions(a, Permissions::from_mode(m.permissions().mode() & 0o7777));
        Ok(())
    }

    fn duplicar_archivo(&mut self, de: &Path, a: &Path, m: &Metadata) -> Hacer {
        // Sin esperar: una tubería que haya ocupado su sitio lo dejaría colgado.
        let mut origen = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(de)?;
        let mut destino = OpenOptions::new().write(true).create_new(true).mode(0o600).open(a)?;
        // El núcleo copia sin pasar por aquí, si sabe hacerlo entre esos dos discos.
        let mut directo = true;
        let mut sitio = vec![];
        loop {
            if !self.sigue() {
                return Err(ErrorKind::Interrupted.into());
            }
            let n = if directo {
                match rustix::fs::copy_file_range(&origen, None, &destino, None, TROZO) {
                    // Cero puede ser el final, o que ese disco no diga cuánto mide: lo sabrá la otra forma.
                    Ok(0) => {
                        directo = false;
                        continue;
                    }
                    Ok(n) => n,
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(e) if matches!(Error::from(e).kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
                        return Err(e.into());
                    }
                    Err(_) => {
                        directo = false;
                        continue;
                    }
                }
            } else {
                sitio.resize(1 << 20, 0);
                let n = match origen.read(&mut sitio) {
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    n => n?,
                };
                destino.write_all(&sitio[..n])?;
                n
            };
            if n == 0 {
                break;
            }
            self.avanzar(n as u64, 0);
        }
        // Hay discos (NTFS, FAT) que no guardan permisos: no es motivo para fallar.
        _ = destino.set_permissions(Permissions::from_mode(m.permissions().mode() & 0o777));
        if let Ok(cuando) = m.modified() {
            _ = destino.set_modified(cuando);
        }
        Ok(())
    }

    fn acabar(mut self) -> Resultado {
        self.r.cancelada = !self.sigue();
        self.r
    }
}

/// Para decir dónde fue un fallo.
trait Lugar {
    fn lugar(&self) -> &Path;
}

impl Lugar for PathBuf {
    fn lugar(&self) -> &Path {
        self
    }
}

impl Lugar for Paso {
    fn lugar(&self) -> &Path {
        match self {
            Self::Volver { de, .. } => de,
            Self::Sobra(r) | Self::Sacar(r) | Self::Permisos(r, _) => r,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::leer::pruebas::con;

    /// Hace una cosa entera, contestando lo mismo a todas las preguntas.
    fn hacer(d: &Path, p: Pedido, r: Respuesta, todos: bool) -> (Resultado, usize) {
        let t = Tarea::nueva(p, Papelera::en(d.join("basura")), || {});
        let mut preguntas = 0;
        loop {
            if t.avance().pregunta.is_some() {
                preguntas += 1;
                t.responder(r, todos);
            }
            if let Some(r) = t.avance().resultado.take() {
                return (r, preguntas);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn llevar(d: &Path, de: &[&str], a: &str, mover: bool) -> Pedido {
        Pedido::Llevar { de: de.iter().map(|x| d.join(x)).collect(), a: d.join(a), mover }
    }

    /// Todo lo que hay, con lo que dice cada archivo. La papelera aparte.
    fn arbol(d: &Path) -> Vec<String> {
        fn mirar(d: &Path, raiz: &Path, v: &mut Vec<String>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let r = e.path();
                let n = r.strip_prefix(raiz).unwrap().display().to_string();
                if n == "basura" {
                    continue;
                }
                if r.is_symlink() {
                    v.push(format!("{n} -> {}", std::fs::read_link(&r).unwrap().display()));
                } else if r.is_dir() {
                    v.push(n + "/");
                    mirar(&r, raiz, v);
                } else {
                    v.push(format!("{n}={}", std::fs::read_to_string(&r).unwrap()));
                }
            }
        }
        let mut v = vec![];
        mirar(d, d, &mut v);
        v.sort();
        v
    }

    fn escribir(d: &Path, cosas: &[(&str, &str)]) {
        for (n, t) in cosas {
            std::fs::create_dir_all(d.join(n).parent().unwrap()).unwrap();
            std::fs::write(d.join(n), t).unwrap();
        }
    }

    fn deshacer(d: &Path, h: Hecho) -> Hecho {
        let (r, _) = hacer(d, Pedido::Deshacer(h), Respuesta::Saltar, false);
        assert!(r.fallos.is_empty(), "{:?}", r.fallos);
        r.hecho
    }

    #[test]
    fn los_nombres_libres_siguen_la_cuenta() {
        let d = con("libres", &["a.tar.gz", "b (2).txt", ".oculto", "c.d/", "x (y).png"]);
        let de = |n: &str| nombre_libre(&d.join(n)).file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(de("a.tar.gz"), "a (2).tar.gz");
        assert_eq!(de("b (2).txt"), "b (3).txt");
        assert_eq!(de(".oculto"), ".oculto (2)");
        assert_eq!(de("c.d"), "c.d (2)");
        assert_eq!(de("x (y).png"), "x (y) (2).png");
        assert_eq!(de("nuevo"), "nuevo");
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn copia_un_arbol_igual_y_se_deshace_y_se_rehace() {
        let d = con("copiar", &["otro/"]);
        escribir(&d, &[("c/uno", "1"), ("c/dentro/dos", "22"), ("c/vacio", "")]);
        std::fs::create_dir(d.join("c/nada")).unwrap();
        std::os::unix::fs::symlink("no existe", d.join("c/enlace")).unwrap();
        std::fs::set_permissions(d.join("c/uno"), Permissions::from_mode(0o750)).unwrap();
        let vieja = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        for r in ["c/uno", "c/dentro"] {
            File::open(d.join(r)).unwrap().set_modified(vieja).unwrap();
        }
        let antes = arbol(&d);
        let (r, preguntas) = hacer(&d, llevar(&d, &["c"], "otro", false), Respuesta::Saltar, false);
        assert!(r.fallos.is_empty() && preguntas == 0);
        assert_eq!(r.nuevas, [d.join("otro/c")]);
        let con_otro: Vec<String> = arbol(&d)
            .iter()
            .filter_map(|x| x.strip_prefix("otro/").filter(|x| !x.is_empty()).map(str::to_owned))
            .collect();
        assert_eq!(con_otro, antes.iter().filter(|x| x.starts_with("c/")).cloned().collect::<Vec<_>>());
        let m = |r: &str| std::fs::metadata(d.join(r)).unwrap();
        assert_eq!(m("otro/c/uno").permissions().mode() & 0o777, 0o750);
        assert_eq!((m("otro/c/uno").modified().unwrap(), m("otro/c/dentro").modified().unwrap()), (vieja, vieja));
        let despues = arbol(&d);
        let rehacer = deshacer(&d, r.hecho);
        assert_eq!(arbol(&d), antes);
        deshacer(&d, rehacer);
        assert_eq!(arbol(&d), despues);
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn si_ya_esta_se_pregunta_y_lo_reemplazado_se_recupera() {
        for mover in [false, true] {
            for (respuesta, queda) in [
                (Respuesta::Saltar, vec!["a=viejo", "b=viejo"]),
                (Respuesta::LosDos, vec!["a (2)=nuevo", "a=viejo", "b (2)=nuevo", "b=viejo"]),
                (Respuesta::Reemplazar, vec!["a=nuevo", "b=nuevo"]),
            ] {
                let d = con(&format!("choque-{mover}"), &[]);
                escribir(&d, &[("a", "nuevo"), ("b", "nuevo"), ("x/a", "viejo"), ("x/b", "viejo")]);
                let antes = arbol(&d);
                let (r, preguntas) = hacer(&d, llevar(&d, &["a", "b"], "x", mover), respuesta, true);
                assert!(r.fallos.is_empty() && preguntas == 1);
                let hay: Vec<String> =
                    arbol(&d).iter().filter_map(|x| x.strip_prefix("x/").map(str::to_owned)).collect();
                assert_eq!(hay.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>(), queda);
                assert_eq!(d.join("a").exists(), !mover || respuesta == Respuesta::Saltar);
                deshacer(&d, r.hecho);
                assert_eq!(arbol(&d), antes);
                borrar_del_todo(&d).unwrap();
            }
        }
    }

    #[test]
    fn juntar_carpetas_no_pierde_nada() {
        for mover in [false, true] {
            let d = con(&format!("juntar-{mover}"), &[]);
            escribir(&d, &[("c/a", "nuevo"), ("c/s/b", "nuevo"), ("x/c/a", "viejo"), ("x/c/s/otro", "suyo")]);
            let antes = arbol(&d);
            let (r, preguntas) = hacer(&d, llevar(&d, &["c"], "x", mover), Respuesta::Reemplazar, false);
            // La carpeta, lo que choca dentro, y la de dentro.
            assert_eq!((r.fallos.len(), preguntas), (0, 3));
            let hay = arbol(&d);
            for x in ["x/c/a=nuevo", "x/c/s/b=nuevo", "x/c/s/otro=suyo"] {
                assert!(hay.contains(&x.to_owned()), "{hay:?}");
            }
            assert_eq!(d.join("c").exists(), !mover);
            deshacer(&d, r.hecho);
            assert_eq!(arbol(&d), antes);
            borrar_del_todo(&d).unwrap();
        }
    }

    #[test]
    fn lo_imposible_no_toca_nada() {
        let d = con("imposible", &["c/dentro/x", "f"]);
        let antes = arbol(&d);
        for mover in [false, true] {
            let (r, _) = hacer(&d, llevar(&d, &["c"], "c/dentro", mover), Respuesta::Reemplazar, true);
            assert_eq!((r.fallos.len(), arbol(&d)), (1, antes.clone()));
            let (r, _) = hacer(&d, llevar(&d, &["no existe"], "c", mover), Respuesta::Reemplazar, true);
            assert_eq!((r.fallos.len(), arbol(&d)), (1, antes.clone()));
        }
        // Mover a donde ya está no hace nada; copiar ahí mismo hace otra.
        let (r, _) = hacer(&d, llevar(&d, &["f"], "", true), Respuesta::Reemplazar, true);
        assert!(r.fallos.is_empty() && r.hecho.0.is_empty() && arbol(&d) == antes);
        let (r, preguntas) = hacer(&d, llevar(&d, &["f"], "", false), Respuesta::Reemplazar, true);
        assert_eq!((r.nuevas, preguntas), (vec![d.join("f (2)")], 0));
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn lo_que_no_se_puede_leer_no_se_pierde() {
        let d = con("sin-permiso", &["c/bien", "c/mal", "x/"]);
        std::fs::set_permissions(d.join("c/mal"), Permissions::from_mode(0o0)).unwrap();
        let (r, _) = hacer(&d, llevar(&d, &["c"], "x", false), Respuesta::Saltar, true);
        assert_eq!(r.fallos.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), [d.join("c/mal")]);
        assert!(d.join("x/c/bien").exists() && !d.join("x/c/mal").exists());
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn cancelar_no_deja_nada_a_medias() {
        let d = con("cancelar", &["x/"]);
        for i in 0..40 {
            std::fs::create_dir_all(d.join("c")).unwrap();
            std::fs::write(d.join(format!("c/{i}")), vec![i as u8; 4 << 20]).unwrap();
        }
        let t = Tarea::nueva(llevar(&d, &["c"], "x", false), Papelera::en(d.join("basura")), || {});
        while t.avance().bytes == 0 {
            std::thread::yield_now();
        }
        // A medio copiar no hay nada que parezca acabado.
        assert!(!d.join("x/c").exists());
        t.cancelar();
        while t.avance().resultado.is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let r = t.avance().resultado.take().unwrap();
        assert!(r.cancelada && r.fallos.is_empty() && r.hecho.0.is_empty());
        assert_eq!(std::fs::read_dir(d.join("x")).unwrap().count(), 0);
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn entre_discos_se_copia_y_despues_se_quita() {
        // `target` y la carpeta temporal suelen estar en discos distintos; si no, no hay nada que probar.
        let d = con("discos", &[]);
        let lejos = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/filles-discos-{}", std::process::id()));
        std::fs::create_dir_all(&lejos).unwrap();
        if std::fs::metadata(&d).unwrap().dev() == std::fs::metadata(&lejos).unwrap().dev() {
            return;
        }
        escribir(&d, &[("c/a", "uno"), ("c/s/b", "dos"), ("f", "tres")]);
        let antes = arbol(&d);
        let p = Pedido::Llevar { de: vec![d.join("c"), d.join("f")], a: lejos.clone(), mover: true };
        let (r, _) = hacer(&d, p, Respuesta::Saltar, false);
        assert!(r.fallos.is_empty() && arbol(&d).is_empty());
        assert_eq!(arbol(&lejos), antes);
        assert_eq!(r.nuevas.len(), 2);
        deshacer(&d, r.hecho);
        assert_eq!((arbol(&d), arbol(&lejos)), (antes.clone(), vec![]));
        // Si algo no se puede leer, el original se queda entero.
        std::fs::set_permissions(d.join("c/a"), Permissions::from_mode(0o0)).unwrap();
        let p = Pedido::Llevar { de: vec![d.join("c")], a: lejos.clone(), mover: true };
        let (r, _) = hacer(&d, p, Respuesta::Saltar, false);
        std::fs::set_permissions(d.join("c/a"), Permissions::from_mode(0o600)).unwrap();
        assert!(!r.fallos.is_empty() && arbol(&d) == antes && arbol(&lejos).is_empty());
        [d, lejos].iter().for_each(|d| borrar_del_todo(d).unwrap());
    }

    #[test]
    fn tirar_recuperar_y_destruir() {
        let d = con("tirar", &["a", "s/b"]);
        let antes = arbol(&d);
        let (r, _) = hacer(&d, Pedido::Tirar(vec![d.join("a"), d.join("s")]), Respuesta::Saltar, false);
        assert!(arbol(&d).is_empty());
        let rehacer = deshacer(&d, r.hecho);
        assert_eq!(arbol(&d), antes);
        deshacer(&d, rehacer);
        assert!(arbol(&d).is_empty());
        // Recuperar a mano, con el sitio ocupado.
        escribir(&d, &[("a", "otro")]);
        let en = |n: &str| d.join("basura/files").join(n);
        let (r, _) = hacer(&d, Pedido::Recuperar(vec![en("a"), en("s")]), Respuesta::Saltar, false);
        assert!(r.fallos.is_empty());
        assert_eq!(arbol(&d), ["a (2)=x", "a=otro", "s/", "s/b=xxx"]);
        assert_eq!(std::fs::read_dir(d.join("basura/info")).unwrap().count(), 0);
        let (_, _) = hacer(&d, Pedido::Tirar(vec![d.join("s")]), Respuesta::Saltar, false);
        let (r, _) = hacer(&d, Pedido::Destruir(vec![en("s")]), Respuesta::Saltar, false);
        assert!(r.fallos.is_empty() && !en("s").exists());
        assert_eq!(std::fs::read_dir(d.join("basura/info")).unwrap().count(), 0);
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn comprimir_y_extraer_da_lo_mismo_y_no_pisa_nada() {
        let d = con("comprimidos", &[]);
        escribir(&d, &[("x/ñu.txt", "uno"), ("x/sub/b", "dos"), ("-raro", "tres"), ("@otro", "4")]);
        let de = || vec![d.join("x"), d.join("-raro"), d.join("@otro")];
        for f in [".zip", ".tar.zst", ".tar.xz", ".tar.gz", ".tar.bz2", ".7z", ".tar"] {
            let a = d.join(format!("todo{f}"));
            let r = hacer(&d, Pedido::Comprimir { de: de(), a: a.clone() }, Respuesta::Saltar, false).0;
            assert_eq!((r.fallos, &r.nuevas), (vec![], &vec![a.clone()]), "{f}");
            let r =
                hacer(&d, Pedido::Extraer { de: vec![a.clone()], a: d.clone(), clave: None }, Respuesta::Saltar, false)
                    .0;
            assert_eq!((r.fallos, &r.nuevas), (vec![], &vec![d.join("todo")]), "{f}");
            let leer = |n: &str| std::fs::read_to_string(d.join("todo").join(n)).unwrap();
            assert_eq!(["x/ñu.txt", "x/sub/b", "-raro", "@otro"].map(leer), ["uno", "dos", "tres", "4"], "{f}");
            deshacer(&d, r.hecho);
            assert!(!d.join("todo").exists() && a.exists());
        }
        // Una sola cosa dentro no necesita otra carpeta, y si ya está se le busca otro nombre.
        let a = d.join("solo.zip");
        hacer(&d, Pedido::Comprimir { de: vec![d.join("x")], a: a.clone() }, Respuesta::Saltar, false);
        let r =
            hacer(&d, Pedido::Extraer { de: vec![a.clone()], a: d.clone(), clave: None }, Respuesta::Saltar, false).0;
        assert_eq!(r.nuevas, [d.join("x (2)")]);
        let r = hacer(&d, Pedido::Comprimir { de: vec![d.join("x")], a }, Respuesta::Saltar, false).0;
        assert_eq!(r.nuevas, [d.join("solo (2).zip")]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn un_comprimido_malo_no_deja_nada() {
        let d = con("comprimidos-malos", &[]);
        escribir(&d, &[("basura.zip", "hola\n"), ("vacio.zip", ""), ("dentro.tar", ""), ("nota.txt", "abc")]);
        let extraer = |n: &str| {
            let a = Pedido::Extraer { de: vec![d.join(n)], a: d.clone(), clave: None };
            hacer(&d, a, Respuesta::Saltar, false).0
        };
        let bsdtar = |v: &[&str]| assert!(Command::new("bsdtar").current_dir(&d).args(v).status().unwrap().success());
        // Uno que quiere escribir fuera de su carpeta.
        bsdtar(&["-cPf", "fuera.tar", "-s", "|^nota|../../fuera|", "nota.txt"]);
        bsdtar(&["-cf", "bien.zip", "--format", "zip", "nota.txt"]);
        let bytes = std::fs::read(d.join("bien.zip")).unwrap();
        std::fs::write(d.join("cortado.zip"), &bytes[..30]).unwrap();
        let nombres = || {
            let mut v: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
            v.sort();
            v
        };
        let antes = nombres();
        for n in ["basura.zip", "vacio.zip", "fuera.tar", "cortado.zip", "no-esta.zip"] {
            let r = extraer(n);
            assert_eq!((r.fallos.len(), r.nuevas.len()), (1, 0), "{n}");
            assert_eq!(nombres(), antes, "{n}");
        }
        assert!(!d.parent().unwrap().join("fuera.txt").exists());
        // Uno suelto, sin nombre dentro.
        bsdtar(&["-cf", "x.txt.gz", "--format", "raw", "-z", "nota.txt"]);
        assert_eq!(extraer("x.txt.gz").nuevas, [d.join("x.txt")]);
        assert_eq!(std::fs::read_to_string(d.join("x.txt")).unwrap(), "abc");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn los_permisos_van_y_vuelven() {
        let d = con("permisos", &["x"]);
        let modo = || std::fs::metadata(d.join("x")).unwrap().permissions().mode() & 0o777;
        let antes = modo();
        std::fs::set_permissions(d.join("x"), Permissions::from_mode(0o555)).unwrap();
        let otra_vez = deshacer(&d, Hecho(vec![Paso::Permisos(d.join("x"), antes)]));
        assert_eq!(modo(), antes);
        deshacer(&d, otra_vez);
        assert_eq!(modo(), 0o555);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn con_contrasena_se_pide_y_solo_vale_la_buena() {
        let d = con("comprimidos-con-clave", &[]);
        escribir(&d, &[("x/uno", "1"), ("x/dos", "2")]);
        if Command::new("7z").arg("i").output().is_err() {
            return;
        }
        for (n, mas) in
            [("aes.zip", "-mem=AES256"), ("viejo.zip", "-mm=Deflate"), ("a.7z", "-ms=on"), ("oculto.7z", "-mhe=on")]
        {
            let hecho = Command::new("7z").current_dir(&d).args(["a", "-psecreto 1", mas, n, "x"]).output().unwrap();
            assert!(hecho.status.success(), "{n}");
        }
        std::fs::remove_dir_all(d.join("x")).unwrap();
        for n in ["aes.zip", "viejo.zip", "a.7z", "oculto.7z"] {
            let extraer = |clave: Option<&str>| {
                let p = Pedido::Extraer { de: vec![d.join(n)], a: d.clone(), clave: clave.map(str::to_owned) };
                hacer(&d, p, Respuesta::Saltar, false).0
            };
            let desde = Instant::now();
            for (clave, mala) in [(None, false), (Some("otra"), true)] {
                let r = extraer(clave);
                assert_eq!((r.fallos, r.con_clave, r.clave_mala), (vec![], vec![d.join(n)], mala), "{n}");
                assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4, "{n}");
            }
            assert!(desde.elapsed() < Duration::from_secs(5), "{n}");
            let r = extraer(Some("secreto 1"));
            assert_eq!((r.fallos, r.con_clave, &r.nuevas), (vec![], vec![], &vec![d.join("x")]), "{n}");
            assert_eq!(std::fs::read_to_string(d.join("x/dos")).unwrap(), "2");
            std::fs::remove_dir_all(d.join("x")).unwrap();
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
