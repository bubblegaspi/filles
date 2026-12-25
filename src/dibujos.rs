//! Los iconos y las miniaturas listos para dibujar. La ventana dice en cada cuadro cuáles se ven; unos hilos los hacen y
//! aparecen cuando están. Lo que deja de verse antes de que le toque, no se hace.

use crate::leer::Entrada;
use crate::miniaturas::{self, Mini};
use crate::temas::Tema;
use crate::tipos::tipos;
use eframe::egui::{ColorImage, Context, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use resvg::{tiny_skia, usvg};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

/// Dos de cada tres núcleos: leer muchas fotos nuevas es lo que más tarda, y el escritorio tiene que seguir suelto.
fn hilos() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| (std::thread::available_parallelism().map_or(4, |n| n.get()) * 2 / 3).clamp(2, 8))
}

/// Lo que se guarda por si se vuelve atrás, en píxeles (4 bytes cada uno).
const GUARDADOS: usize = 24_000_000;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Que {
    /// Los nombres que puede tener, por orden. Con `true` es de la barra, que tiene su propio tamaño a la vez.
    Icono(Arc<[String]>, bool),
    /// El nombre del suyo, o la ruta.
    Programa(Arc<str>),
    /// Una carpeta con las fotos que tiene dentro, y los nombres de su icono.
    Carpeta(PathBuf, Option<SystemTime>, Arc<[String]>),
    Miniatura(PathBuf, Option<SystemTime>, Arc<str>),
    /// La misma para la vista rápida, sin quitarle la suya a la cuadrícula.
    Grande(PathBuf, Option<SystemTime>, Arc<str>),
}

impl Que {
    pub fn icono(nombres: &[&str], barra: bool) -> Self {
        Self::Icono(nombres.iter().map(|n| (*n).to_owned()).collect(), barra)
    }
}

#[derive(Clone)]
pub struct Dibujo {
    pub textura: TextureHandle,
    /// El mismo, para llevarlo junto al ratón al arrastrar.
    pub imagen: Arc<ColorImage>,
    /// El que se pidió: una imagen pequeña no lo llena.
    pub lado: usize,
    /// Si es un vídeo, en segundos.
    pub dura: Option<u32>,
    /// Lo que no es transparente, de 0 a 1.
    pub ocupa: Rect,
    /// Cuándo estuvo la primera vez, para que no salga de golpe. Al cambiar de tamaño ya se veía.
    pub desde: f64,
    visto: u64,
}

/// Lo pedido y su lado; y si salió, la imagen y lo que ocupa en ella.
type Hecho = (Que, usize, Option<(Mini, Rect)>);

#[derive(Default)]
struct Comun {
    quiero: Vec<(Que, usize)>,
    ocupados: HashSet<Que>,
    hechos: Vec<Hecho>,
}

type Compartido = Arc<(Mutex<Comun>, Condvar)>;

pub struct Dibujos {
    comun: Compartido,
    /// `None`: no se pudo.
    listos: HashMap<Que, (usize, Option<Dibujo>)>,
    quiero: Vec<(Que, usize)>,
    iconos: HashMap<Arc<str>, Que>,
    cuadro: u64,
}

fn abrir(m: &Mutex<Comun>) -> MutexGuard<'_, Comun> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// El tema de iconos. Tarda unos milisegundos: se pide ya al arrancar, en otro hilo.
pub fn tema() -> &'static Tema {
    static T: OnceLock<Tema> = OnceLock::new();
    T.get_or_init(Tema::del_escritorio)
}

fn de_programa(nombre: &str) -> Option<&Path> {
    static T: OnceLock<Tema> = OnceLock::new();
    if nombre.starts_with('/') {
        return Some(Path::new(nombre));
    }
    let nombres = [nombre.to_owned(), nombre.to_lowercase(), "application-x-executable".into()];
    T.get_or_init(Tema::de_programas).buscar(&nombres).or_else(|| tema().buscar(&nombres))
}

impl Dibujos {
    pub fn nuevos(ctx: &Context) -> Self {
        let comun: Compartido = Arc::default();
        for _ in 0..hilos() {
            let (comun, ctx) = (comun.clone(), ctx.clone());
            std::thread::spawn(move || trabajar(&comun, &ctx));
        }
        Self { comun, listos: HashMap::new(), quiero: vec![], iconos: HashMap::new(), cuadro: 0 }
    }

    /// Al empezar cada cuadro: recoge lo que esté hecho.
    pub fn empezar(&mut self, ctx: &Context) {
        self.cuadro += 1;
        let ahora = ctx.input(|i| i.time);
        let hechos = std::mem::take(&mut abrir(&self.comun.0).hechos);
        for (que, lado, imagen) in hechos {
            let antes = self.listos.get(&que).and_then(|x| x.1.as_ref()).map(|d| d.desde);
            let dibujo = imagen.map(|((i, dura), ocupa)| {
                let imagen = Arc::new(i);
                let textura = ctx.load_texture("dibujo", imagen.clone(), TextureOptions::LINEAR);
                Dibujo { textura, imagen, lado, dura, ocupa, desde: antes.unwrap_or(ahora), visto: self.cuadro }
            });
            self.listos.insert(que, (lado, dibujo));
        }
    }

    /// Al acabar: pide lo que faltó, y olvida lo más antiguo si ya es mucho.
    pub fn acabar(&mut self) {
        let mut c = abrir(&self.comun.0);
        let mut quiero = std::mem::take(&mut self.quiero);
        // Mirar dentro de las carpetas, cuando ya esté todo lo demás.
        quiero.sort_by_key(|q| lenta(&q.0));
        if c.quiero != quiero {
            c.quiero = quiero;
            self.comun.1.notify_all();
        }
        drop(c);
        let pesa = |d: &Dibujo| d.imagen.resolution().iter().product::<usize>();
        let mut total: usize = self.listos.values().filter_map(|(_, d)| d.as_ref()).map(pesa).sum();
        if total > GUARDADOS {
            let mut v: Vec<_> = self
                .listos
                .iter()
                .filter_map(|(q, (_, d))| d.as_ref().map(|d| (d.visto, pesa(d), q.clone())))
                .collect();
            v.sort_by_key(|x| x.0);
            for (visto, pesa, que) in v {
                if total < GUARDADOS * 3 / 4 || visto == self.cuadro {
                    break;
                }
                self.listos.remove(&que);
                total -= pesa;
            }
        }
    }

    /// Mientras se prepara al tamaño nuevo, vale el de antes. El segundo dice si ya se sabe que no hay.
    pub fn pedir(&mut self, que: Que, lado: usize) -> (Option<Dibujo>, bool) {
        let hecho = self.listos.get_mut(&que);
        if hecho.as_ref().is_none_or(|(l, d)| *l != lado && d.is_some()) {
            self.quiero.push((que, lado));
        }
        match hecho {
            Some((_, Some(d))) => {
                d.visto = self.cuadro;
                (Some(d.clone()), false)
            }
            Some((_, None)) => (None, true),
            None => (None, false),
        }
    }

    /// Lo que representa a un archivo: su miniatura o, si no tiene o aún no está, su icono. `true` si es miniatura.
    pub fn de(&mut self, e: &Entrada, lado: usize) -> (Option<Dibujo>, bool) {
        if miniaturas::tiene(&e.tipo) {
            let que = Que::Miniatura(e.ruta.clone(), e.fecha, e.tipo.clone());
            if let (Some(d), _) = self.pedir(que, lado) {
                return (Some(d), true);
            }
        }
        (self.icono(e, lado), false)
    }

    /// El de su tipo, tenga miniatura o no.
    pub fn icono(&mut self, e: &Entrada, lado: usize) -> Option<Dibujo> {
        let que = self.que_icono(e);
        self.pedir(que, lado).0
    }

    /// La carpeta con sus fotos asomando, si tiene y ya se han mirado.
    pub fn con_fotos(&mut self, e: &Entrada, lado: usize) -> Option<Dibujo> {
        let Que::Icono(nombres, _) = self.que_icono(e) else { return None };
        self.pedir(Que::Carpeta(e.ruta.clone(), e.fecha, nombres), lado).0
    }

    fn que_icono(&mut self, e: &Entrada) -> Que {
        let que = if e.carpeta { carpeta(&e.ruta) } else { None };
        que.unwrap_or_else(|| {
            let hacer = || {
                let nombres = match e.carpeta {
                    true => ["folder".to_owned(), "inode-directory".to_owned()].into(),
                    false => tipos().iconos(&e.tipo).into(),
                };
                Que::Icono(nombres, false)
            };
            self.iconos.entry(e.tipo.clone()).or_insert_with(hacer).clone()
        })
    }
}

/// Las carpetas que tienen un icono suyo: Descargas, Música…
fn carpeta(ruta: &Path) -> Option<Que> {
    static C: OnceLock<HashMap<PathBuf, Que>> = OnceLock::new();
    let c = C.get_or_init(|| {
        let icono = |n: &str| Que::icono(&[n, "folder"], false);
        crate::lugares::del_usuario().into_iter().map(|(r, n)| (r, icono(n))).collect()
    });
    c.get(ruta).cloned()
}

fn lenta(q: &Que) -> bool {
    matches!(q, Que::Carpeta(..))
}

fn trabajar((comun, hay): &(Mutex<Comun>, Condvar), ctx: &Context) {
    let mut c = abrir(comun);
    loop {
        // Las carpetas nunca ocupan todos los hilos: que lo que se vea después no tenga que esperarlas.
        let bastan = c.ocupados.iter().filter(|q| lenta(q)).count() >= hilos() / 2;
        let libre = |q: &Que| !c.ocupados.contains(q) && !(bastan && lenta(q));
        let Some((que, lado)) = c.quiero.iter().find(|(q, _)| libre(q)).cloned() else {
            c = hay.wait(c).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        c.quiero.retain(|(q, _)| *q != que);
        c.ocupados.insert(que.clone());
        drop(c);
        let imagen = match &que {
            Que::Icono(nombres, _) => tema().buscar(nombres).and_then(|r| icono(r, lado)).map(|i| (i, None)),
            Que::Programa(n) => de_programa(n).and_then(|r| icono(r, lado)).map(|i| (i, None)),
            Que::Carpeta(ruta, _, nombres) => tema()
                .buscar(nombres)
                .and_then(|r| crate::asomar::carpeta(ruta, &icono(r, lado)?, lado))
                .map(|i| (i, None)),
            Que::Miniatura(ruta, fecha, tipo) | Que::Grande(ruta, fecha, tipo) => {
                miniaturas::hacer(ruta, tipo, *fecha, lado)
            }
        };
        let imagen = imagen.map(|m| {
            let [w, h] = m.0.resolution().map(|v| v as f32);
            let todo = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            let ocupa = crate::asomar::ocupa(&m.0).map(|v| v.map(|v| v as f32));
            let ocupa = ocupa.map(|[a, b, c, d]| Rect::from_min_max(pos2(a / w, b / h), pos2(c / w, d / h)));
            (m, ocupa.unwrap_or(todo))
        });
        c = abrir(comun);
        c.ocupados.remove(&que);
        c.hechos.push((que, lado, imagen));
        ctx.request_repaint();
    }
}

fn icono(ruta: &Path, lado: usize) -> Option<ColorImage> {
    if ruta.extension().is_some_and(|e| e == "png") {
        let i = crate::imagen::leer(ruta).ok()?;
        let m = miniaturas::caber(i.resolution(), lado);
        return if m == i.resolution() { Some(i) } else { crate::imagen::reducir(&i, m) };
    }
    let opciones = usvg::Options { resources_dir: ruta.parent().map(Path::to_owned), ..Default::default() };
    let svg = usvg::Tree::from_data(&std::fs::read(ruta).ok()?, &opciones, &usvg::Resolvers::default()).ok()?;
    let mut m = tiny_skia::Pixmap::new(lado as u32, lado as u32)?;
    let (w, h) = (svg.size().width(), svg.size().height());
    let e = lado as f32 / w.max(h);
    let (dx, dy) = ((lado as f32 - w * e) / 2.0, (lado as f32 - h * e) / 2.0);
    resvg::render(&svg, tiny_skia::Transform::from_row(e, 0.0, 0.0, e, dx, dy), &mut m.as_mut());
    Some(ColorImage::from_rgba_premultiplied([lado, lado], m.data()))
}
