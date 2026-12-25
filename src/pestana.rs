//! Una pestaña: qué carpeta enseña, qué hay elegido en ella y por dónde se ha pasado.

use crate::idioma::t;
use crate::leer::{Buscador, Busqueda, Entrada, Orden, Por, leer, ordenar};
use crate::texto::Epocas;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime};

pub type Lectura = Result<Vec<Arc<Entrada>>, String>;

/// La primera carpeta, que se empieza a leer mientras se crea la ventana, y su fecha de antes de leerla.
static ADELANTO: Mutex<Option<Adelanto>> = Mutex::new(None);
type Adelanto = (PathBuf, Option<SystemTime>, JoinHandle<Lectura>);

fn fecha(r: &Path) -> Option<SystemTime> {
    std::fs::metadata(r).and_then(|m| m.modified()).ok()
}

pub fn adelantar(ruta: PathBuf) {
    let (antes, suya) = (fecha(&ruta), ruta.clone());
    let hilo = std::thread::spawn(move || leer(&suya));
    *ADELANTO.lock().unwrap_or_else(|e| e.into_inner()) = Some((ruta, antes, hilo));
}

/// Lo adelantado, si es de esa carpeta y no ha cambiado desde entonces.
fn adelantada(ruta: &Path) -> Option<Lectura> {
    let (suya, antes, hilo) = {
        let mut a = ADELANTO.lock().unwrap_or_else(|e| e.into_inner());
        a.take_if(|a| a.0 == ruta)?
    };
    let l = hilo.join().ok()?;
    (fecha(&suya) == antes).then_some(l)
}

/// El primero de los suyos en la vista, y su nombre.
pub type Grupo = (usize, String);

fn agrupar(v: &[Arc<Entrada>]) -> Vec<Grupo> {
    let (epocas, mut antes, mut grupos) = (Epocas::ahora(), None, vec![]);
    for (i, e) in v.iter().enumerate() {
        // Las carpetas van siempre primero, todas juntas.
        let suya = (!e.carpeta).then(|| epocas.de(e.fecha));
        if antes != Some(suya) {
            grupos.push((i, suya.map_or_else(|| t("Carpetas", "Folders").into(), |x| x.nombre())));
            antes = Some(suya);
        }
    }
    grupos
}

/// Un sitio por el que se pasó, para volver a dejarlo como estaba.
struct Sitio {
    ruta: PathBuf,
    desplaz: f32,
    foco: Option<PathBuf>,
}

pub struct Pestana {
    pub id: u64,
    pub ruta: PathBuf,
    todas: Vec<Arc<Entrada>>,
    halladas: Vec<Arc<Entrada>>,
    /// Lo que se ve, ya filtrado y en orden.
    pub vista: Vec<Arc<Entrada>>,
    /// Por fechas, dónde empieza cada parte y cómo se llama.
    pub grupos: Arc<[Grupo]>,
    pub elegidas: HashSet<PathBuf>,
    /// Dónde están las flechas.
    pub foco: Option<usize>,
    /// Desde dónde se elige con Mayús.
    ancla: usize,
    pub busqueda: Option<String>,
    buscador: Option<Buscador>,
    /// Desde cuándo se espera la lectura de una carpeta nueva.
    pub cargando: Option<Instant>,
    pub fallo: Option<String>,
    /// Cuántas carpetas ha enseñado: lo nuevo aparece poco a poco.
    pub vez: u32,
    atras: Vec<Sitio>,
    adelante: Vec<Sitio>,
    pub desplaz: f32,
    /// Hay que ponerse aquí en el próximo cuadro.
    pub poner_desplaz: Option<f32>,
    /// Hay que mover la vista hasta que se vea el foco.
    pub seguir_foco: bool,
    /// Lo que se elige cuando esté leída.
    al_llegar: Vec<PathBuf>,
    lectura: Option<(PathBuf, mpsc::Receiver<Lectura>)>,
}

impl Pestana {
    pub fn nueva(id: u64, ruta: PathBuf, elegida: Option<PathBuf>) -> Self {
        Self {
            id,
            ruta,
            todas: vec![],
            halladas: vec![],
            vista: vec![],
            grupos: Arc::default(),
            elegidas: elegida.iter().cloned().collect(),
            foco: None,
            ancla: 0,
            busqueda: None,
            buscador: None,
            cargando: Some(Instant::now()),
            fallo: None,
            vez: 0,
            atras: vec![],
            adelante: vec![],
            desplaz: 0.0,
            poner_desplaz: Some(0.0),
            seguir_foco: elegida.is_some(),
            al_llegar: elegida.into_iter().collect(),
            lectura: None,
        }
    }

    pub fn nombre(&self) -> String {
        if self.ruta == crate::lugares::casa() {
            return crate::idioma::t("Inicio", "Home").into();
        }
        if self.ruta == crate::lugares::papelera() {
            return crate::idioma::t("Papelera", "Trash").into();
        }
        self.ruta.file_name().map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned())
    }

    /// Lee la carpeta en otro hilo. Lo que se ve no cambia hasta que esté.
    pub fn pedir(&mut self, avisar: impl Fn() + Send + 'static) {
        let (mandar, recibir) = mpsc::channel();
        let ruta = self.ruta.clone();
        std::thread::spawn(move || {
            let l = adelantada(&ruta).unwrap_or_else(|| leer(&ruta));
            _ = mandar.send(l);
            avisar();
        });
        self.lectura = Some((self.ruta.clone(), recibir));
    }

    /// Se acaba de abrir y ya se está leyendo.
    pub fn empezada(&self) -> bool {
        self.vez == 0 && self.lectura.as_ref().is_some_and(|x| x.0 == self.ruta)
    }

    /// Recoge lo que haya llegado.
    pub fn recoger(&mut self, orden: Orden, ocultas: bool) {
        if let Some(l) = self.lectura.as_ref().and_then(|x| x.1.try_recv().ok())
            && let Some((ruta, _)) = self.lectura.take()
            && ruta == self.ruta
        {
            self.llego(l, orden, ocultas);
        }
        let Some((nuevas, sigue)) = self.buscador.as_ref().map(Buscador::recoger) else { return };
        if !nuevas.is_empty() {
            let mut nuevas = nuevas;
            ordenar(&mut nuevas, orden);
            self.halladas.extend(nuevas.iter().cloned());
            // Van al final: que lo que ya se ve no se mueva de sitio.
            self.vista.extend(nuevas);
        }
        if !sigue {
            self.buscador = None;
        }
    }

    pub fn llego(&mut self, l: Lectura, orden: Orden, ocultas: bool) {
        if self.cargando.take().is_some() {
            self.vez += 1;
        }
        self.fallo = l.as_ref().err().cloned();
        self.todas = l.unwrap_or_default();
        self.arreglar(orden, ocultas);
        let nuevas = std::mem::take(&mut self.al_llegar);
        let sitios: Vec<_> = (0..self.vista.len()).filter(|i| nuevas.contains(&self.vista[*i].ruta)).collect();
        if let Some(primera) = sitios.first() {
            self.foco = Some(*primera);
            self.ancla = *primera;
            self.elegidas = sitios.iter().map(|i| self.vista[*i].ruta.clone()).collect();
        }
    }

    /// Lo que acaba de aparecer queda elegido y a la vista en cuanto se vuelva a leer la carpeta.
    pub fn senalar(&mut self, v: Vec<PathBuf>) {
        if !v.is_empty() {
            self.al_llegar = v;
            self.seguir_foco = true;
        }
    }

    /// Algo cambió: lo hallado en las subcarpetas no se vuelve a buscar, pero lo que ya no está se quita.
    pub fn cambio(&mut self, vieja: Option<&Path>, nueva: Option<&Path>) {
        let suya = self.halladas.iter().position(|e| Some(e.ruta.as_path()) == vieja);
        if let (Some(i), Some(n)) = (suya, nueva) {
            let dentro = self.halladas[i].dentro.clone();
            self.halladas[i] = Arc::new(Entrada { dentro, ..Entrada::de(n.to_owned()) });
        }
        self.halladas.retain(|e| crate::papelera::hay(&e.ruta));
    }

    /// No se ve nada, pero hay archivos ocultos.
    pub fn solo_ocultos(&self) -> bool {
        self.vista.is_empty() && !self.todas.is_empty() && self.busqueda.is_none()
    }

    pub fn elegida(&self, i: usize) -> bool {
        self.vista.get(i).is_some_and(|e| self.elegidas.contains(&e.ruta))
    }

    pub fn buscando(&self) -> bool {
        self.buscador.is_some()
    }

    /// Vuelve a filtrar y ordenar, sin perder lo elegido que siga estando.
    pub fn arreglar(&mut self, orden: Orden, ocultas: bool) {
        let foco = self.foco.and_then(|i| self.vista.get(i)).map(|e| e.ruta.clone());
        let que = Busqueda::nueva(self.busqueda.as_deref().unwrap_or_default());
        let vale = |e: &&Arc<Entrada>| (ocultas || !e.oculta()) && que.vale(&e.nombre);
        self.vista = self.todas.iter().filter(vale).cloned().collect();
        ordenar(&mut self.vista, orden);
        // Lo que se va hallando al buscar llega sin orden.
        let por_partes = orden.por == Por::Fecha && que.vacia();
        self.grupos = if por_partes { agrupar(&self.vista).into() } else { Arc::default() };
        if !que.vacia() {
            self.vista.extend(self.halladas.iter().cloned());
        }
        if !self.elegidas.is_empty() {
            let hay: HashSet<&PathBuf> = self.vista.iter().map(|e| &e.ruta).collect();
            self.elegidas.retain(|r| hay.contains(r));
        }
        self.foco = foco.and_then(|r| self.vista.iter().position(|e| e.ruta == r));
        self.ancla = self.foco.unwrap_or(0);
    }

    pub fn buscar(&mut self, texto: Option<String>, orden: Orden, ocultas: bool, avisar: impl Fn() + Send + 'static) {
        self.busqueda = texto;
        self.halladas.clear();
        let que = Busqueda::nueva(self.busqueda.as_deref().unwrap_or_default());
        self.buscador = (!que.vacia()).then(|| Buscador::nuevo(self.ruta.clone(), que, ocultas, avisar));
        self.elegidas.clear();
        self.foco = None;
        self.arreglar(orden, ocultas);
        self.poner_desplaz = Some(0.0);
    }

    fn sitio(&self) -> Sitio {
        let foco = self.foco.and_then(|i| self.vista.get(i)).map(|e| e.ruta.clone());
        Sitio { ruta: self.ruta.clone(), desplaz: self.desplaz, foco }
    }

    fn cambiar(&mut self, a: Sitio) {
        self.ruta = a.ruta;
        self.busqueda = None;
        self.buscador = None;
        self.halladas.clear();
        self.elegidas = a.foco.iter().cloned().collect();
        self.foco = None;
        self.al_llegar = a.foco.into_iter().collect();
        self.poner_desplaz = Some(a.desplaz);
        self.cargando = Some(Instant::now());
    }

    /// Después hay que `pedir`.
    pub fn ir(&mut self, ruta: PathBuf) {
        if ruta == self.ruta && self.busqueda.is_none() {
            return;
        }
        // Al subir, queda señalada la carpeta de la que se viene.
        let foco = self.ruta.ancestors().find(|a| a.parent() == Some(&ruta)).map(Path::to_owned);
        self.atras.push(self.sitio());
        self.adelante.clear();
        self.seguir_foco = foco.is_some();
        self.cambiar(Sitio { ruta, desplaz: 0.0, foco });
    }

    pub fn puede(&self, adelante: bool) -> bool {
        !if adelante { &self.adelante } else { &self.atras }.is_empty()
    }

    pub fn volver(&mut self, adelante: bool) -> bool {
        let aqui = self.sitio();
        let (de, a) =
            if adelante { (&mut self.adelante, &mut self.atras) } else { (&mut self.atras, &mut self.adelante) };
        let Some(s) = de.pop() else { return false };
        a.push(aqui);
        self.cambiar(s);
        true
    }

    /// Un clic en uno: solo ese; con Ctrl se pone o se quita; con Mayús, todos hasta él.
    pub fn elegir(&mut self, i: usize, ctrl: bool, mayus: bool) {
        let Some(e) = self.vista.get(i) else { return };
        if mayus {
            let (a, b) = (self.ancla.min(i), self.ancla.max(i).min(self.vista.len() - 1));
            if !ctrl {
                self.elegidas.clear();
            }
            self.elegidas.extend(self.vista[a.min(b)..=b].iter().map(|e| e.ruta.clone()));
        } else {
            let ruta = e.ruta.clone();
            if !ctrl {
                self.elegidas.clear();
                self.elegidas.insert(ruta);
            } else if !self.elegidas.remove(&ruta) {
                self.elegidas.insert(ruta);
            }
            self.ancla = i;
        }
        self.foco = Some(i);
    }

    /// Las flechas: `pasos` es 1 al siguiente, y las columnas a la fila de abajo.
    pub fn mover(&mut self, pasos: isize, mayus: bool) {
        let Some(ultimo) = self.vista.len().checked_sub(1) else { return };
        let i = match self.foco {
            None if pasos < 0 => ultimo,
            None => 0,
            Some(f) => {
                let a = f as isize + pasos;
                // Desde la última fila completa se baja a la que está a medias; en los bordes no se mueve.
                if (0..=ultimo as isize).contains(&a) {
                    a as usize
                } else if a > 0 && pasos > 1 {
                    ultimo
                } else {
                    f
                }
            }
        };
        self.elegir(i, false, mayus);
        self.seguir_foco = true;
    }

    pub fn todas(&mut self) {
        self.elegidas = self.vista.iter().map(|e| e.ruta.clone()).collect();
    }

    pub fn ninguna(&mut self) {
        self.elegidas.clear();
        self.foco = None;
        self.ancla = 0;
    }

    /// Las elegidas, en el orden en que se ven.
    pub fn que_hay_elegido(&self) -> Vec<Arc<Entrada>> {
        self.vista.iter().filter(|e| self.elegidas.contains(&e.ruta)).cloned().collect()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::leer::pruebas::con;

    fn abierta(d: &Path) -> Pestana {
        let mut p = Pestana::nueva(1, d.to_owned(), None);
        p.llego(leer(d), Orden::default(), false);
        p
    }

    fn elegidas(p: &Pestana) -> Vec<String> {
        p.que_hay_elegido().iter().map(|e| e.nombre.clone()).collect()
    }

    #[test]
    fn se_elige_con_ctrl_y_mayus() {
        let d = con("elegir", &["a", "b", "c", "d", "e", ".f"]);
        let mut p = abierta(&d);
        assert_eq!(p.vista.len(), 5);
        p.elegir(1, false, false);
        p.elegir(3, false, true);
        assert_eq!(elegidas(&p), ["b", "c", "d"]);
        p.elegir(2, true, false);
        assert_eq!(elegidas(&p), ["b", "d"]);
        p.elegir(4, false, true);
        assert_eq!(elegidas(&p), ["c", "d", "e"]);
        p.elegir(0, false, false);
        assert_eq!(elegidas(&p), ["a"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn por_fechas_se_parte_en_grupos() {
        let d = con("grupos", &["carpeta/", "hoy", "viejo", "otro viejo"]);
        let hace = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        for n in ["viejo", "otro viejo"] {
            std::fs::File::options().write(true).open(d.join(n)).unwrap().set_modified(hace).unwrap();
        }
        let mut p = abierta(&d);
        assert!(p.grupos.is_empty());
        let orden = Orden { por: Por::Fecha, al_reves: true };
        p.arreglar(orden, false);
        let v: Vec<_> = p.grupos.iter().map(|g| (g.0, g.1.as_str())).collect();
        assert_eq!(v, [(0, t("Carpetas", "Folders")), (1, t("Hoy", "Today")), (2, "2001")]);
        p.buscar(Some("o".into()), orden, false, || {});
        assert!(p.grupos.is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn las_flechas_no_se_salen() {
        let d = con("flechas", &["a", "b", "c", "d", "e"]);
        let mut p = abierta(&d);
        p.mover(1, false);
        assert_eq!(p.foco, Some(0));
        p.mover(-3, false);
        assert_eq!(p.foco, Some(0));
        p.mover(3, false);
        p.mover(3, false);
        assert_eq!(p.foco, Some(4));
        p.mover(1, false);
        assert_eq!(p.foco, Some(4));
        p.mover(-1, true);
        assert_eq!(elegidas(&p), ["d", "e"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn al_cambiar_la_carpeta_sigue_elegido_lo_que_queda() {
        let d = con("cambia", &["a", "b", "c"]);
        let mut p = abierta(&d);
        p.todas();
        p.foco = Some(2);
        std::fs::remove_file(d.join("a")).unwrap();
        std::fs::write(d.join("0"), "").unwrap();
        p.llego(leer(&d), Orden::default(), false);
        assert_eq!((elegidas(&p), p.foco), (vec!["b".into(), "c".into()], Some(2)));
        std::fs::remove_dir_all(d).unwrap();
        p.llego(leer(&p.ruta), Orden::default(), false);
        assert!(p.fallo.is_some() && p.vista.is_empty() && p.foco.is_none());
    }

    #[test]
    fn volver_deja_todo_como_estaba() {
        let d = con("volver", &["x/y/z", "x/otra", "w"]);
        let mut p = abierta(&d);
        p.elegir(0, false, false);
        p.desplaz = 55.0;
        p.ir(d.join("x"));
        assert!(p.cargando.is_some() && p.elegidas.is_empty());
        p.llego(leer(&p.ruta), Orden::default(), false);
        assert!(p.volver(false) && !p.puede(false) && p.puede(true));
        assert_eq!((p.poner_desplaz, &p.ruta), (Some(55.0), &d));
        p.llego(leer(&p.ruta), Orden::default(), false);
        assert_eq!((elegidas(&p), p.foco), (vec!["x".into()], Some(0)));
        // Al subir dos de golpe se señala por dónde se venía.
        p.ir(d.join("x/y"));
        p.ir(d.clone());
        p.llego(leer(&p.ruta), Orden::default(), false);
        assert_eq!(elegidas(&p), ["x"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn lo_adelantado_solo_vale_si_no_ha_cambiado() {
        let d = con("adelanto", &["a"]);
        let nombres = |l: Option<Lectura>| l.map(|l| l.unwrap().len());
        adelantar(d.clone());
        assert_eq!(nombres(adelantada(Path::new("/"))), None);
        assert_eq!(nombres(adelantada(&d)), Some(1));
        assert_eq!(nombres(adelantada(&d)), None);
        adelantar(d.clone());
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(d.join("b"), "").unwrap();
        assert_eq!(nombres(adelantada(&d)), None);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn ir_a_otra_carpeta_antes_de_leer_la_primera() {
        let d = con("prisa", &["a", "b/c"]);
        let mut p = Pestana::nueva(1, d.clone(), None);
        p.pedir(|| {});
        assert!(p.empezada());
        p.ir(d.join("b"));
        // Lo que se está leyendo es lo de antes: hay que volver a pedir.
        assert!(!p.empezada());
        std::fs::remove_dir_all(d).unwrap();
    }
}
