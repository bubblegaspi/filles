//! La vista rápida: Espacio enseña en grande lo elegido, sin abrir ningún programa, y las flechas pasan a lo siguiente.
//! Lo que se ve se lee en otros hilos; mientras llega está la miniatura.

use crate::animar::suave;
use crate::app::{Accion, App};
use crate::dibujos::Que;
use crate::iconos::{Icono, dibujar};
use crate::idioma::t;
use crate::imagen::{self, reducir};
use crate::leer::{Entrada, Orden, ordenar};
use crate::mandos::{poner, recortado};
use crate::texto::{fecha, peso};
use crate::tipos::descripcion;
use crate::video::{self, Buscar, Video};
use crate::vista::{Vista, a_escala};
use crate::{comprimidos, miniaturas};
use eframe::egui::{
    Area, Color32, ColorImage, Context, CornerRadius, CursorIcon, FontId, Id, LayerId, Mesh, Order, Pos2, Rect,
    ScrollArea, Sense, Shape, Stroke, TextureHandle, TextureId, TextureOptions, Ui, UiBuilder, Vec2,
    emath::TSTransform, emath::easing::cubic_out, epaint::RectShape, pos2, text::LayoutJob, vec2,
};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Lo que se deja libre alrededor.
const AIRE: f32 = 26.0;
const CABEZA: f32 = 44.0;
const HUECO: f32 = 8.0;
const LINEA: f32 = 27.0;
/// Lo que se lee de un texto. Para más está su programa.
const TEXTO: u64 = 96 << 10;
/// Las filas que se enseñan de una carpeta o un comprimido.
pub const FILAS: usize = 1000;
/// Lo que mide de alto la primera página de un PDF, en píxeles.
const PAGINA: usize = 1800;
/// Lo que tarda en crecer desde el archivo, y en volver a él.
const CRECER: f32 = 0.2;
const VOLVER: f32 = 0.15;

pub enum Leido {
    Foto {
        pix: Arc<ColorImage>,
        animada: bool,
    },
    /// Con `true`, hay más.
    Texto(String, bool),
    /// Con `true`, hay más.
    Lista(Vec<comprimidos::Fila>, bool),
    /// Solo se puede decir qué es.
    Nada,
}

/// El archivo tal como estaba: si cambia, se lee otra vez. Con medida, reducido a ella.
type Clave = (PathBuf, Option<SystemTime>, Option<[usize; 2]>);

#[derive(Default)]
struct Comun {
    quiero: Vec<(Clave, Arc<Entrada>)>,
    haciendo: HashSet<Clave>,
    hechos: HashMap<Clave, Arc<Leido>>,
    fin: bool,
}

struct Lector(Arc<(Mutex<Comun>, Condvar)>);

fn cerrojo(m: &Mutex<Comun>) -> MutexGuard<'_, Comun> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Lector {
    fn nuevo(ctx: &Context) -> Self {
        let comun: Arc<(Mutex<Comun>, Condvar)> = Arc::default();
        for _ in 0..2 {
            let (comun, ctx) = (comun.clone(), ctx.clone());
            std::thread::spawn(move || trabajar(&comun, &ctx));
        }
        Self(comun)
    }

    /// Por orden de prisa. Lo que ya no se quiere se olvida.
    fn pedir(&self, quiero: Vec<(Clave, Arc<Entrada>)>) {
        let mut c = cerrojo(&self.0.0);
        c.hechos.retain(|k, _| quiero.iter().any(|q| q.0 == *k));
        c.quiero = quiero;
        self.0.1.notify_all();
    }

    fn hecho(&self, k: &Clave) -> Option<Arc<Leido>> {
        cerrojo(&self.0.0).hechos.get(k).cloned()
    }
}

impl Drop for Lector {
    fn drop(&mut self) {
        cerrojo(&self.0.0).fin = true;
        self.0.1.notify_all();
    }
}

fn trabajar((comun, hay): &(Mutex<Comun>, Condvar), ctx: &Context) {
    let mut c = cerrojo(comun);
    while !c.fin {
        // Para reducir una imagen hay que haberla leído.
        let entera = |k: &Clave| (k.0.clone(), k.1, None);
        let lista = |k: &Clave| k.2.is_none() || c.hechos.contains_key(&entera(k));
        let falta = |k: &Clave| !c.hechos.contains_key(k) && !c.haciendo.contains(k);
        let Some((k, e)) = c.quiero.iter().find(|(k, _)| falta(k) && lista(k)).cloned() else {
            c = hay.wait(c).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let antes = c.hechos.get(&entera(&k)).cloned();
        c.haciendo.insert(k.clone());
        drop(c);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match (k.2, antes.as_deref()) {
            (Some(m), Some(Leido::Foto { pix, .. })) => {
                reducir(pix, m).map_or(Leido::Nada, |i| Leido::Foto { pix: Arc::new(i), animada: false })
            }
            _ => leer(&e),
        }));
        c = cerrojo(comun);
        c.haciendo.remove(&k);
        if c.quiero.iter().any(|q| q.0 == k) {
            c.hechos.insert(k, Arc::new(r.unwrap_or(Leido::Nada)));
        }
        hay.notify_all();
        ctx.request_repaint();
    }
}

fn leer(e: &Entrada) -> Leido {
    if e.carpeta {
        let mut v = crate::leer::leer(&e.ruta).unwrap_or_default();
        v.retain(|x| !x.oculta());
        ordenar(&mut v, Orden::default());
        let mas = v.len() > FILAS;
        return Leido::Lista(v.iter().take(FILAS).map(|x| (x.nombre.clone(), x.carpeta, x.tam)).collect(), mas);
    }
    // Una tubería dejaría el hilo esperando para siempre.
    if !std::fs::metadata(&e.ruta).is_ok_and(|m| m.is_file()) {
        return Leido::Nada;
    }
    if e.tipo.starts_with("image/") {
        return imagen::leer_foto(&e.ruta)
            .map_or(Leido::Nada, |(i, animada)| Leido::Foto { pix: Arc::new(i), animada });
    }
    if &*e.tipo == "application/pdf" {
        return miniaturas::pdf(&e.ruta, PAGINA)
            .map_or(Leido::Nada, |i| Leido::Foto { pix: Arc::new(i), animada: false });
    }
    if comprimidos::se_extrae(&e.nombre)
        && let Some((v, mas)) = comprimidos::lista(&e.ruta, FILAS)
    {
        return Leido::Lista(v, mas);
    }
    texto(&e.ruta, e.tipo.starts_with("text/")).map_or(Leido::Nada, |(s, mas)| Leido::Texto(s, mas))
}

/// El principio, si es texto. Se mira en el contenido: muchos no tienen un tipo que lo diga.
fn texto(ruta: &Path, lo_dice: bool) -> Option<(String, bool)> {
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(ruta).ok()?;
    let mas = f.metadata().is_ok_and(|m| m.len() > TEXTO);
    let mut v = vec![];
    f.take(TEXTO).read_to_end(&mut v).ok()?;
    if v.is_empty() || v.contains(&0) {
        return None;
    }
    let s = match std::str::from_utf8(&v) {
        Ok(s) => s.to_owned(),
        // Cortado a mitad de una letra.
        Err(e) if mas && e.valid_up_to() + 4 > v.len() => String::from_utf8_lossy(&v[..e.valid_up_to()]).into_owned(),
        // Con letras de otra época («latin-1»), pero letras.
        Err(_) if lo_dice && crate::leer::son_letras(&v) => String::from_utf8_lossy(&v).into_owned(),
        Err(_) => return None,
    };
    // Los tabuladores se dibujan como una sola letra, y lo demás de control, como un cuadro.
    let s = s.replace('\t', "    ");
    Some((s.chars().filter(|c| *c == '\n' || !c.is_control()).collect(), mas))
}

struct Animacion {
    de: PathBuf,
    cuadros: Receiver<(ColorImage, Duration)>,
    textura: Option<TextureHandle>,
    hasta: Instant,
}

pub struct Vistazo {
    abierto: bool,
    /// Cuánto ha crecido, de 0 a 1. Si se cierra a medias, vuelve desde donde iba.
    paso: f32,
    /// El último sitio que se le conoció al archivo, y si sigue a la vista.
    origen: Option<Rect>,
    /// Cambia cada vez que se abre: así el tamaño no viene del de la vez anterior.
    vez: u64,
    e: Option<Arc<Entrada>>,
    vecinos: Vec<Arc<Entrada>>,
    /// Lo último que se pidió leer.
    pedido: Vec<Clave>,
    lector: Option<Lector>,
    texturas: HashMap<Clave, TextureHandle>,
    animacion: Option<Animacion>,
    vista: Vista,
    /// Al dejar una foto por otra, el tamaño cambia cuando ya se sabe el nuevo.
    medida: Vec2,
    video: Option<(Video, TextureId)>,
    sonando: Option<PathBuf>,
    buscar: Option<Buscar>,
}

fn suena(e: &Entrada) -> bool {
    e.tipo.starts_with("video/") || e.tipo.starts_with("audio/")
}

impl Vistazo {
    pub fn nuevo(buscar: Option<Buscar>) -> Self {
        Self {
            abierto: false,
            paso: 0.0,
            origen: None,
            vez: 0,
            e: None,
            vecinos: vec![],
            pedido: vec![],
            lector: None,
            texturas: HashMap::new(),
            animacion: None,
            vista: Vista::default(),
            medida: vec2(420.0, 170.0),
            video: None,
            sonando: None,
            buscar,
        }
    }

    pub fn abierto(&self) -> bool {
        self.abierto
    }

    pub fn abrir(&mut self, si: bool) {
        if si == self.abierto {
            return;
        }
        self.abierto = si;
        if si && self.paso == 0.0 {
            self.vez += 1;
            self.e = None;
        }
        self.callar();
    }

    /// Deja de sonar; el motor se queda para el siguiente.
    fn callar(&mut self) {
        if self.sonando.take().is_some()
            && let Some((v, _)) = &mut self.video
        {
            v.detener();
        }
    }

    pub fn silencio(&mut self) {
        if let Some((v, _)) = self.video.as_mut().filter(|_| self.sonando.is_some()) {
            v.callar();
        }
    }

    /// Antes de cerrar la ventana, mientras aún se puede dibujar.
    pub fn soltar(&mut self) {
        (self.video, self.lector) = (None, None);
    }

    fn olvidar(&mut self) {
        (self.paso, self.e, self.animacion) = (0.0, None, None);
        self.texturas.clear();
        (self.vecinos, self.pedido) = (vec![], vec![]);
        if let Some(l) = &self.lector {
            l.pedir(vec![]);
        }
    }

    /// La textura de lo que ya esté leído a esa medida.
    fn textura(&mut self, ctx: &Context, k: &Clave) -> Option<TextureHandle> {
        if let Some(t) = self.texturas.get(k) {
            return Some(t.clone());
        }
        let l = self.lector.as_ref()?.hecho(k)?;
        let Leido::Foto { pix, .. } = &*l else { return None };
        let cabe = ctx.input(|i| i.max_texture_side);
        let [w, h] = pix.resolution();
        let pix = match w.max(h) > cabe {
            true => Arc::new(reducir(pix, miniaturas::caber([w, h], cabe))?),
            false => pix.clone(),
        };
        let como = TextureOptions { mipmap_mode: Some(eframe::egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
        let t = ctx.load_texture("vistazo", pix, if k.2.is_some() { TextureOptions::LINEAR } else { como });
        self.texturas.insert(k.clone(), t.clone());
        Some(t)
    }

    /// El cuadro que toca de una animación.
    fn cuadro(&mut self, ctx: &Context, ruta: &Path) -> Option<TextureHandle> {
        if self.animacion.as_ref().is_none_or(|a| a.de != ruta) {
            let cuadros = imagen::animar(ruta, crate::app::repintar(ctx));
            self.animacion = Some(Animacion { de: ruta.to_owned(), cuadros, textura: None, hasta: Instant::now() });
        }
        let a = self.animacion.as_mut()?;
        let ahora = Instant::now();
        if ahora >= a.hasta
            && let Ok((i, dura)) = a.cuadros.try_recv()
        {
            match &mut a.textura {
                Some(t) => t.set(i, TextureOptions::LINEAR),
                None => a.textura = Some(ctx.load_texture("animación", i, TextureOptions::LINEAR)),
            }
            a.hasta = ahora + dura;
        }
        ctx.request_repaint_after(a.hasta.saturating_duration_since(ahora));
        a.textura.clone()
    }

    fn sonar(&mut self, ctx: &Context, frame: &mut eframe::Frame, ruta: &Path, volumen: f32) -> Result<(), String> {
        if self.video.is_none()
            && let (Some(gl), Some(buscar)) = (frame.gl().cloned(), self.buscar.clone())
        {
            let mut v = Video::nuevo(gl, buscar, Box::new(crate::app::repintar(ctx)))?;
            v.poner_volumen(volumen);
            let id = frame.register_native_glow_texture(v.textura);
            self.video = Some((v, id));
        }
        let Some((v, _)) = &mut self.video else { return Err(String::new()) };
        if self.sonando.as_deref() != Some(ruta) {
            v.abrir(ruta);
            self.sonando = Some(ruta.to_owned());
        }
        v.datos.fallo.clone().map_or(Ok(()), Err)
    }
}

pub fn reloj(segundos: f64) -> String {
    let s = segundos.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// De lo que mide el archivo en la carpeta a lo que mide el panel: lo de dentro cae justo encima de su miniatura. Si el
/// archivo no se ve, solo se acerca un poco.
fn crecer(panel: Rect, origen: Option<Rect>, va: f32) -> TSTransform {
    if va >= 1.0 {
        return TSTransform::IDENTITY;
    }
    let dentro = Rect::from_min_max(panel.min + vec2(HUECO, CABEZA), panel.max - Vec2::splat(HUECO));
    let (escala, de) = match origen {
        Some(o) => ((o.width() / dentro.width()).max(o.height() / dentro.height()).min(1.0), o.center()),
        None => (0.94, dentro.center()),
    };
    let escala = escala + (1.0 - escala) * va;
    let centro = de + (dentro.center() - de) * va;
    TSTransform::new(centro.to_vec2() - dentro.center().to_vec2() * escala, escala)
}

fn todo() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
}

impl App {
    /// Encima de los archivos. Sigue a lo elegido, y si deja de haberlo se cierra.
    pub fn vistazo(&mut self, ctx: &Context, frame: &mut eframe::Frame, zona: Rect) -> Option<Accion> {
        let mut v = self.vistazo.take()?;
        let r = self.ver_vistazo(ctx, frame, zona, &mut v);
        self.vistazo = Some(v);
        r
    }

    fn ver_vistazo(&mut self, ctx: &Context, frame: &mut eframe::Frame, zona: Rect, v: &mut Vistazo) -> Option<Accion> {
        if v.abierto {
            let p = self.p();
            let i = p.foco.filter(|i| *i < p.vista.len() && !p.elegidas.is_empty());
            match i.map(|i| p.vista[i].clone()) {
                Some(e) => {
                    let vecinos: Vec<_> = i.into_iter().flat_map(|i| [i + 1, i.wrapping_sub(1)]).collect();
                    let vecinos = vecinos.iter().filter_map(|i| p.vista.get(*i).cloned()).collect();
                    v.seguir(ctx, e, vecinos);
                }
                // Se fue a otra carpeta: ya no hay a dónde volver.
                None => {
                    v.origen = None;
                    v.abrir(false);
                }
            }
        }
        let capa = LayerId::new(Order::Middle, Id::unique("vistazo"));
        let paso = ctx.input(|i| i.stable_dt.min(0.034));
        v.paso = if v.abierto { v.paso + paso / CRECER } else { v.paso - paso / VOLVER }.clamp(0.0, 1.0);
        if v.paso == 0.0 {
            if v.e.is_some() {
                v.olvidar();
                ctx.set_transform_layer(capa, TSTransform::IDENTITY);
            }
            return None;
        }
        if v.paso < 1.0 {
            ctx.request_repaint();
        }
        // Al cerrarse, lo de detrás puede haber cambiado: vuelve a donde estaba.
        if v.abierto {
            v.origen = self.sitio_foco;
        }
        let e = v.e.clone()?;
        let ppp = ctx.pixels_per_point();
        let cabe = (zona.size() - Vec2::splat(2.0 * AIRE) - vec2(2.0 * HUECO, CABEZA + HUECO)).max(vec2(200.0, 80.0));
        let entera: Clave = (e.ruta.clone(), e.fecha, None);
        let leido = v.lector.as_ref().and_then(|l| l.hecho(&entera));
        let mut fallo = None;
        if v.abierto && suena(&e) {
            fallo = v.sonar(ctx, frame, &e.ruta, self.ajustes.volumen).err();
        } else if !suena(&e) {
            v.callar();
        }
        let audio = e.tipo.starts_with("audio/");
        if let Some((x, _)) = v.video.as_mut().filter(|_| v.sonando.is_some()) {
            let ventana = v.medida * ppp;
            x.atender(|m| a_escala(m.into(), Vista::default().escala(m.into(), ventana)));
        }
        // Lo que mide de verdad, en píxeles, si es algo que se ve.
        let mini = Que::Grande(e.ruta.clone(), e.fecha, e.tipo.clone());
        let mini = if miniaturas::tiene(&e.tipo) { self.dibujos.pedir(mini, 512).0 } else { None };
        let del_video = v.video.as_ref().map(|x| x.0.datos.visible.then_some(x.0.datos.medidas));
        let pixeles: Option<Vec2> = match leido.as_deref() {
            Some(Leido::Foto { pix, .. }) => Some(pix.resolution().map(|v| v as f32).into()),
            _ if e.tipo.starts_with("video/") && fallo.is_none() => del_video.flatten().map(Vec2::from),
            _ => None,
        };
        let encaja = |m: Vec2| m * (cabe.x / m.x).min(cabe.y / m.y).min(1.0);
        let medida = match leido.as_deref() {
            _ if let Some(m) = pixeles => Some(encaja(m / ppp).max(vec2(340.0, 160.0))),
            _ if audio => Some(vec2(380.0, if mini.is_some() { 368.0 } else { 178.0 })),
            Some(Leido::Texto(s, mas)) => Some(mide_texto(ctx, s, *mas)),
            Some(Leido::Lista(f, _)) if !f.is_empty() => Some(vec2(520.0, f.len() as f32 * LINEA + 8.0)),
            Some(_) => Some(vec2(420.0, 170.0)),
            _ if fallo.is_some() => Some(vec2(420.0, 170.0)),
            // Todavía no se sabe: la forma, por la miniatura.
            None => mini.as_ref().map(|m| {
                let m = m.textura.resolution_vec2();
                m * (cabe.x / m.x).min(cabe.y / m.y)
            }),
        };
        v.medida = medida.unwrap_or(v.medida).min(cabe);
        let total = v.medida + vec2(2.0 * HUECO, CABEZA + HUECO);
        let destino = Rect::from_center_size(zona.center(), total);
        let id = Id::unique("vistazo").with(v.vez);
        let hacia = |cual: &str, a: f32| ctx.animate_value_with_time(id.with(cual), a, 0.13);
        let panel = Rect::from_min_max(
            pos2(hacia("x0", destino.left()), hacia("y0", destino.top())),
            pos2(hacia("x1", destino.right()), hacia("y1", destino.bottom())),
        );
        let (va, ver) = (cubic_out(v.paso), (v.paso * 2.5).min(1.0));
        ctx.set_transform_layer(capa, crecer(panel, v.origen, va));
        // Reducida con calma en otro hilo: a su medida justa se ve mejor que estirada por la tarjeta gráfica.
        let mut justa = None;
        if let (Some(m), Some(Leido::Foto { animada: false, .. })) = (pixeles, leido.as_deref()) {
            let en = encaja(m / ppp).min(v.medida) * ppp;
            let escala = (en.x / m.x).min(en.y / m.y);
            if escala < 0.999 {
                justa = Some((e.ruta.clone(), e.fecha, Some(a_escala(m, escala))));
            }
        }
        v.pedir(justa.clone());

        let tema = self.vigia.tema;
        let mut hacer = None;
        let mut cerrar = false;
        // Lo de detrás se apaga un poco, pero se sigue viendo qué hay elegido.
        ctx.layer_painter(LayerId::background()).rect_filled(zona, 0.0, Color32::from_black_alpha((90.0 * va) as u8));
        let area = Area::new(capa.id).order(capa.order).fixed_pos(panel.min).constrain(false);
        area.fade_in(false).show(ctx, |ui| {
            ui.set_opacity(ver);
            ui.allocate_exact_size(panel.size(), Sense::click_and_drag());
            let p = ui.painter().clone();
            p.add(self.caja(&p, panel));
            // La cabecera: qué es, y las dos cosas que se pueden hacer.
            let y = panel.top() + CABEZA / 2.0;
            let boton = |n: f32| Rect::from_center_size(pos2(panel.right() - 23.0 - n * 32.0, y), Vec2::splat(30.0));
            cerrar = self.boton(ui, boton(0.0), Icono::Cerrar, t("Cerrar (Espacio)", "Close (Space)"), true);
            if self.boton(ui, boton(1.0), Icono::Abrir, t("Abrir (Intro)", "Open (Enter)"), true) {
                hacer = Some(Accion::Abrir(false));
            }
            let mut datos = vec![];
            if let Some(m) = pixeles.filter(|_| &*e.tipo != "application/pdf") {
                datos.push(format!("{} × {}", m.x, m.y));
            }
            match leido.as_deref() {
                Some(Leido::Lista(f, mas)) if e.carpeta => {
                    let que = if f.len() == 1 { t("elemento", "item") } else { t("elementos", "items") };
                    datos.push(format!("{}{} {que}", if *mas { "+" } else { "" }, f.len()));
                }
                _ if e.carpeta => {}
                _ => datos.push(peso(e.tam)),
            }
            let ancho = panel.width() - 100.0;
            let datos = recortado(&p, datos.join("  ·  "), 12.5, tema.tenue, ancho * 0.6);
            let nombre = recortado(&p, &e.nombre, 14.0, tema.texto, ancho - datos.size().x - 12.0);
            let x = panel.left() + 16.0;
            let fin = x + nombre.size().x + 12.0;
            poner(&p, nombre, x, y);
            poner(&p, datos, fin, y + 0.5);

            let dentro = Rect::from_min_max(panel.min + vec2(HUECO, CABEZA), panel.max - Vec2::splat(HUECO));
            let mut ui = ui.new_child(UiBuilder::new().max_rect(dentro));
            ui.set_clip_rect(dentro.intersect(ui.clip_rect()));
            let ui = &mut ui;
            let nada = |app: &mut Self, ui: &Ui, por: Option<&str>| app.solo_datos(ui, dentro, &e, por);
            match leido.as_deref() {
                _ if let Some(f) = &fallo => nada(self, ui, Some(f)),
                _ if audio => self.con_sonido(ui, dentro, v, mini.as_ref().map(|m| &m.textura)),
                Some(Leido::Foto { animada, .. }) => {
                    let m = pixeles.unwrap_or(Vec2::splat(1.0));
                    let textura = match (animada, v.vista.zoom, &justa) {
                        (true, ..) => v.cuadro(ctx, &e.ruta).or_else(|| v.textura(ctx, &entera)),
                        (_, None, Some(k)) => v.textura(ctx, k),
                        _ => v.textura(ctx, &entera),
                    };
                    let textura = textura.or_else(|| mini.as_ref().map(|m| m.textura.clone()));
                    if let Some(t) = textura {
                        mover(ui, dentro, &mut v.vista, m);
                        foto(ui, dentro, t.id(), v.vista, m);
                    }
                }
                _ if pixeles.is_some() => self.con_video(ui, dentro, v),
                Some(Leido::Texto(s, mas)) => self.con_texto(ui, dentro, id.with(&e.ruta), s, *mas),
                Some(Leido::Lista(f, mas)) if !f.is_empty() => self.con_lista(ui, dentro, id.with(&e.ruta), f, *mas),
                Some(Leido::Lista(..)) => nada(self, ui, Some(t("Está vacía", "It is empty"))),
                Some(Leido::Nada) => nada(self, ui, None),
                None => {
                    if let Some(m) = &mini {
                        let t = m.textura.clone();
                        foto(ui, dentro, t.id(), Vista { zoom: Some(1e3), ..Vista::default() }, t.resolution_vec2());
                    }
                }
            }
        });
        if cerrar || hacer.is_some() {
            v.abrir(false);
        }
        hacer
    }

    /// Lo que no se sabe enseñar: su icono y qué es.
    fn solo_datos(&mut self, ui: &Ui, r: Rect, e: &Entrada, por: Option<&str>) {
        let tema = self.vigia.tema;
        let lado = (96.0 * ui.ctx().pixels_per_point()).round() as usize;
        let p = ui.painter();
        if let Some(d) = self.dibujos.de(e, lado).0 {
            let m = d.textura.resolution_vec2();
            let en = Rect::from_center_size(pos2(r.left() + 76.0, r.center().y), m * (96.0 / m.max_elem()));
            p.image(d.textura.id(), en, todo(), Color32::WHITE);
        }
        let que = if e.carpeta { t("Carpeta", "Folder").into() } else { descripcion(&e.tipo, &e.nombre) };
        let lineas = [por.map(str::to_owned).unwrap_or(que), e.fecha.map(fecha).unwrap_or_default()];
        for (i, l) in lineas.into_iter().enumerate() {
            let color = if i == 0 { tema.texto } else { tema.tenue };
            let y = r.center().y - 11.0 + 23.0 * i as f32;
            poner(p, recortado(p, l, 13.5, color, r.width() - 160.0), r.left() + 146.0, y);
        }
    }

    fn con_texto(&self, ui: &mut Ui, r: Rect, id: Id, s: &str, mas: bool) {
        let tema = self.vigia.tema;
        ui.painter().rect_filled(r, 7.0, tema.panel.gamma_multiply(0.6));
        ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
            let ancho = r.width() - 34.0;
            let mut j = LayoutJob::simple(s.to_owned(), FontId::monospace(13.0), tema.texto, ancho);
            if mas {
                let fin = t("\n\n… sigue: ábrelo para verlo entero", "\n\n… there is more: open it to see it all");
                j.append(fin, 0.0, eframe::egui::TextFormat::simple(FontId::proportional(13.0), tema.tenue));
            }
            let g = ui.painter().layout_job(j);
            let (sitio, _) = ui.allocate_exact_size(vec2(r.width(), g.size().y + 24.0), Sense::hover());
            ui.painter().galley(sitio.min + vec2(14.0, 12.0), g, tema.texto);
        });
    }

    fn con_lista(&self, ui: &mut Ui, r: Rect, id: Id, filas: &[comprimidos::Fila], mas: bool) {
        let tema = self.vigia.tema;
        ui.painter().rect_filled(r, 7.0, tema.panel.gamma_multiply(0.6));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let n = filas.len() + mas as usize;
        ScrollArea::vertical().id_salt(id).auto_shrink(false).show_rows(ui, LINEA, n, |ui, cuales| {
            for i in cuales {
                let (f, _) = ui.allocate_exact_size(vec2(r.width(), LINEA), Sense::hover());
                let (f, p) = (f.translate(vec2(0.0, 4.0)), ui.painter());
                let Some((nombre, carpeta, tam)) = filas.get(i) else {
                    let g = recortado(p, t("… y más", "… and more"), 13.0, tema.tenue, f.width());
                    poner(p, g, f.left() + 14.0, f.center().y);
                    continue;
                };
                let cuanto = if *carpeta { String::new() } else { peso(*tam) };
                let cuanto = recortado(p, cuanto, 12.0, tema.tenue, 90.0);
                let x = f.left() + if *carpeta { 38.0 } else { 14.0 };
                if *carpeta {
                    dibujar(p, Icono::Carpeta, pos2(f.left() + 22.0, f.center().y), tema.tenue);
                }
                let sitio = f.right() - 24.0 - cuanto.size().x;
                poner(p, recortado(p, nombre, 13.5, tema.texto, sitio - x), x, f.center().y);
                let ancho = cuanto.size().x;
                poner(p, cuanto, f.right() - 14.0 - ancho, f.center().y);
            }
        });
    }

    fn con_video(&mut self, ui: &mut Ui, r: Rect, v: &mut Vistazo) {
        let Some((video, id)) = &mut v.video else { return };
        let m: Vec2 = video.datos.medidas.into();
        let resp = ui.interact(r, ui.scope_id().with("vídeo"), Sense::click());
        foto(ui, r, *id, Vista::default(), m);
        let encima = ui.rect_contains_pointer(r) || video.datos.pausado;
        let ver = suave(ui.ctx(), Id::unique("mandos del vídeo"), encima);
        let barra = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 48.0), r.max - Vec2::splat(8.0));
        if ver > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(ver);
                let p = ui.painter().clone();
                p.add(self.caja(&p, barra));
                self.barra_de_sonido(ui, barra, video);
            });
        }
        if resp.clicked() {
            video.pausar();
        }
    }

    fn con_sonido(&mut self, ui: &mut Ui, r: Rect, v: &mut Vistazo, portada: Option<&TextureHandle>) {
        let tema = self.vigia.tema;
        let Some((video, _)) = &mut v.video else { return };
        let barra = Rect::from_min_max(pos2(r.left() + 4.0, r.bottom() - 44.0), r.max - vec2(4.0, 4.0));
        let arriba = r.with_max_y(barra.top() - 8.0);
        match portada {
            Some(t) => foto(ui, arriba, t.id(), Vista { zoom: Some(1e3), ..Vista::default() }, t.resolution_vec2()),
            None => {
                let e = v.e.as_ref().map(|e| self.dibujos.de(e, 96));
                if let Some((Some(d), _)) = e {
                    let en = Rect::from_center_size(arriba.center(), Vec2::splat(96.0));
                    ui.painter().image(d.textura.id(), en, todo(), Color32::WHITE);
                }
            }
        }
        ui.painter().rect_filled(barra, 9.0, tema.texto.gamma_multiply(0.06));
        self.barra_de_sonido(ui, barra, video);
    }

    /// Seguir o parar, por dónde va y el volumen.
    fn barra_de_sonido(&mut self, ui: &mut Ui, r: Rect, v: &mut Video) {
        let tema = self.vigia.tema;
        let p = ui.painter().clone();
        let y = r.center().y;
        let boton = |x: f32| Rect::from_center_size(pos2(x, y), Vec2::splat(30.0));
        let (icono, ayuda) = match v.datos.pausado {
            true => (Icono::Seguir, t("Seguir", "Play")),
            false => (Icono::Pausa, t("Pausar", "Pause")),
        };
        if self.boton(ui, boton(r.left() + 21.0), icono, ayuda, true) {
            v.pausar();
        }
        let tiempo = format!("{} / {}", reloj(v.datos.segundo), reloj(v.datos.dura));
        let g = recortado(&p, tiempo, 12.5, tema.texto, 140.0);
        let x = r.left() + 42.0;
        // El sitio de la pista no baila con cada segundo.
        let hueco = if v.datos.dura >= 3600.0 { 112.0 } else { 80.0 };
        poner(&p, g, x, y);
        let volumen = r.width() > 330.0;
        let fin = r.right() - if volumen { 128.0 } else { 46.0 };
        let pista = Rect::from_min_max(pos2(x + hueco, y - 10.0), pos2(fin, y + 10.0));
        if v.datos.dura > 0.0 && pista.width() > 30.0 {
            let parte = (v.datos.segundo / v.datos.dura) as f32;
            if let Some((a, suelta)) = self.pista(ui, pista, "tiempo", parte) {
                v.ir_a(a as f64 * v.datos.dura, suelta);
            }
        }
        let mudo = v.datos.callado || v.datos.volumen == 0.0;
        let icono = if mudo { Icono::Mudo } else { Icono::Volumen };
        let ayuda = if v.datos.callado { t("Con sonido (M)", "Unmute (M)") } else { t("Sin sonido (M)", "Mute (M)") };
        if self.boton(ui, boton(if volumen { r.right() - 104.0 } else { r.right() - 21.0 }), icono, ayuda, true) {
            v.callar();
        }
        if volumen {
            let pista = Rect::from_min_max(pos2(r.right() - 84.0, y - 10.0), pos2(r.right() - 16.0, y + 10.0));
            let parte = if v.datos.callado { 0.0 } else { v.datos.volumen / 100.0 };
            if let Some((a, _)) = self.pista(ui, pista, "volumen", parte) {
                v.poner_volumen(a * 100.0);
                self.ajustes.volumen = v.datos.volumen;
            }
        }
    }

    /// Una línea de la que se tira. Devuelve hasta dónde, y si ya se soltó.
    fn pista(&self, ui: &Ui, r: Rect, cual: &str, parte: f32) -> Option<(f32, bool)> {
        let (tema, p) = (self.vigia.tema, ui.painter());
        let resp = ui.interact(r.expand2(vec2(6.0, 4.0)), ui.scope_id().with(cual), Sense::click_and_drag());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let en = resp.interact_pointer_pos().map(|x| ((x.x - r.left()) / r.width()).clamp(0.0, 1.0));
        let ve = en.filter(|_| resp.dragged()).unwrap_or(parte.clamp(0.0, 1.0));
        let (x, y) = (r.left() + r.width() * ve, r.center().y);
        p.hline(r.x_range(), y, Stroke::new(4.0, tema.texto.gamma_multiply(0.2)));
        p.hline(r.left()..=x, y, Stroke::new(4.0, tema.acento));
        let grande = suave(ui.ctx(), resp.id, resp.hovered() || resp.dragged());
        p.circle_filled(pos2(x, y), 5.0 + 2.0 * grande, tema.acento);
        let suelta = resp.clicked() || resp.drag_stopped();
        en.filter(|_| suelta || resp.dragged()).map(|a| (a, suelta))
    }
}

/// La rueda acerca hacia el ratón, arrastrar mueve y el doble clic va al tamaño real y vuelve.
fn mover(ui: &Ui, r: Rect, vista: &mut Vista, m: Vec2) {
    let ppp = ui.ctx().pixels_per_point();
    let ventana = r.size() * ppp;
    let resp = ui.interact(r, ui.scope_id().with("foto"), Sense::click_and_drag());
    if let Some(x) = resp.hover_pos() {
        let punto = (x - r.center()) * ppp;
        let rueda = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta).y);
        if rueda != 0.0 {
            vista.acercar((rueda / 220.0).exp(), punto, m, ventana);
        }
        if resp.double_clicked() {
            match vista.zoom {
                Some(_) => *vista = Vista::default(),
                None => vista.acercar(1.0 / vista.escala(m, ventana), punto, m, ventana),
            }
        }
    }
    if vista.zoom.is_some() {
        vista.corrida += resp.drag_delta() * ppp;
        ui.ctx().set_cursor_icon(if resp.dragged() { CursorIcon::Grabbing } else { CursorIcon::Default });
    }
    vista.limitar(m, ventana);
}

/// Con más escala de la que cabe y sin mover, llena el hueco: es para lo que solo se sabe en pequeño.
fn foto(ui: &Ui, r: Rect, textura: TextureId, vista: Vista, m: Vec2) {
    let ppp = ui.ctx().pixels_per_point();
    let sitio = match vista.zoom {
        Some(z) if z >= 1e3 => Rect::from_center_size(r.center(), m * (r.width() / m.x).min(r.height() / m.y)),
        _ => {
            let s = vista.sitio(m, r.size() * ppp);
            Rect::from_min_size(r.min + s.min.to_vec2() / ppp, s.size() / ppp)
        }
    };
    let p = ui.painter();
    if sitio.width() > r.width() + 1.0 || sitio.height() > r.height() + 1.0 {
        let mut malla = Mesh::with_texture(textura);
        malla.add_rect_with_uv(sitio, todo(), Color32::WHITE);
        p.add(Shape::mesh(malla));
    } else {
        let f = RectShape::filled(sitio, CornerRadius::same(6), Color32::WHITE).with_texture(textura, todo());
        p.add(f);
    }
}

/// Lo que ocupa un texto: uno corto no necesita medio escritorio.
fn mide_texto(ctx: &Context, s: &str, mas: bool) -> Vec2 {
    const ANCHO: f32 = 820.0;
    let letra = FontId::monospace(13.0);
    let (w, h) = ctx.fonts_mut(|f| (f.glyph_width(&letra, '0'), f.row_height(&letra)));
    let caben = ((ANCHO - 34.0) / w).max(1.0) as usize;
    let (mut filas, mut larga) = (if mas { 2 } else { 0 }, 0);
    // Con unas cuantas ya se llena la ventana.
    for l in s.lines().take(400) {
        let n = l.chars().count();
        filas += n.div_ceil(caben).max(1);
        larga = larga.max(n);
    }
    vec2((larga as f32 * w + 50.0).clamp(420.0, ANCHO), (filas as f32 * h + 28.0).max(120.0))
}

impl Vistazo {
    fn seguir(&mut self, ctx: &Context, e: Arc<Entrada>, vecinos: Vec<Arc<Entrada>>) {
        self.lector.get_or_insert_with(|| Lector::nuevo(ctx));
        let otra = self.e.as_ref().is_none_or(|x| x.ruta != e.ruta);
        if otra {
            self.vista = Vista::default();
            self.animacion = None;
        }
        if suena(&e) || vecinos.iter().any(|x| suena(x)) {
            video::calentar();
        }
        self.vecinos = vecinos;
        self.e = Some(e);
    }

    /// Primero lo que se ve, y después lo de los lados, que suele ser lo siguiente.
    fn pedir(&mut self, justa: Option<Clave>) {
        let (Some(e), Some(l)) = (&self.e, &self.lector) else { return };
        let entera = |e: &Arc<Entrada>| ((e.ruta.clone(), e.fecha, None), e.clone());
        let mut v = vec![];
        if !suena(e) {
            v.push(entera(e));
            v.extend(justa.map(|k| (k, e.clone())));
        }
        // De los vecinos, solo las fotos: lo demás se lee en un momento.
        v.extend(self.vecinos.iter().filter(|x| x.tipo.starts_with("image/")).map(entera));
        self.texturas.retain(|k, _| v.iter().any(|q| q.0 == *k));
        if v.iter().map(|x| &x.0).ne(self.pedido.iter()) {
            self.pedido = v.iter().map(|x| x.0.clone()).collect();
            l.pedir(v);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::leer::pruebas::con;

    #[test]
    fn cada_cosa_se_ensena_como_lo_que_es() {
        let d = con("vistazo", &["carpeta/b.txt", "carpeta/a.txt", "carpeta/.oculto"]);
        std::fs::write(d.join("nota"), "hola\n\tñu\r\n").unwrap();
        std::fs::write(d.join("latin.txt"), b"a\xf1o").unwrap();
        std::fs::write(d.join("binario"), [1u8, 0, 2, 0xff]).unwrap();
        std::fs::write(d.join("raro"), [0xffu8, 0xfe, 0x01]).unwrap();
        std::fs::write(d.join("largo.txt"), "ñ".repeat(TEXTO as usize)).unwrap();
        image::RgbaImage::new(7, 5).save(d.join("foto.png")).unwrap();
        let ver = |n: &str| leer(&Entrada::de(d.join(n)));
        assert!(matches!(ver("nota"), Leido::Texto(s, false) if s == "hola\n    ñu\n"));
        assert!(matches!(ver("latin.txt"), Leido::Texto(s, false) if s.starts_with('a') && s.ends_with('o')));
        assert!(matches!(ver("binario"), Leido::Nada) && matches!(ver("raro"), Leido::Nada));
        assert!(matches!(ver("largo.txt"), Leido::Texto(s, true) if s.chars().all(|c| c == 'ñ')));
        assert!(matches!(ver("foto.png"), Leido::Foto { pix, animada: false } if pix.resolution() == [7, 5]));
        let Leido::Lista(v, false) = ver("carpeta") else { panic!() };
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["a.txt", "b.txt"]);
        // Una tubería no lo deja esperando.
        rustix::fs::mknodat(rustix::fs::CWD, d.join("tubo.txt"), rustix::fs::FileType::Fifo, 0o600.into(), 0).unwrap();
        assert!(matches!(ver("tubo.txt"), Leido::Nada));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn crece_desde_la_miniatura() {
        let panel = Rect::from_min_size(pos2(100.0, 50.0), vec2(816.0, 552.0));
        let dentro = Rect::from_min_size(pos2(108.0, 94.0), vec2(800.0, 500.0));
        let mini = Rect::from_min_size(pos2(300.0, 400.0), vec2(80.0, 50.0));
        let al_salir = crecer(panel, Some(mini), 0.0) * dentro;
        assert!((al_salir.min - mini.min).length() < 0.01 && (al_salir.max - mini.max).length() < 0.01);
        assert_eq!(crecer(panel, Some(mini), 1.0), TSTransform::IDENTITY);
        let medio = crecer(panel, Some(mini), 0.5) * dentro;
        assert!(medio.width() > 80.0 && medio.width() < 800.0);
        assert!((crecer(panel, None, 0.0) * dentro.center() - dentro.center()).length() < 0.01);
    }

    #[test]
    fn el_tiempo_se_lee_como_en_un_reloj() {
        assert_eq!([0.0, 61.5, 3725.0].map(reloj), ["0:00", "1:01", "1:02:05"]);
    }
}
