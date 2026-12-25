//! La ventana: las órdenes, el teclado, y los archivos en cuadrícula o en lista. Lo de alrededor está en `mandos.rs`.

use crate::ajustes::{Ajustes, FILAS, TAMANOS};
use crate::animar::{Ecos, aparecer, llegado, mezcla, suave};
use crate::arrastre::Arrastre;
use crate::comprimidos::se_extrae;
use crate::cristal::Cristal;
use crate::cuadros::{Cuadro, Que};
use crate::dibujos::{Dibujo, Dibujos};
use crate::discos::{self, Disco};
use crate::fondo;
use crate::iconos::{Icono, dibujar_a};
use crate::idioma::{espanol, t};
use crate::leer::{Entrada, Orden, Por};
use crate::lugares::{self, Lugar};
use crate::mandos::{Menu, corto, poner, recortado};
use crate::marcas;
use crate::mirar::Mirador;
use crate::ordenes::{Obras, entre_comillas};
use crate::pestana::{Grupo, Pestana};
use crate::programas::Programa;
use crate::tema::{self, Vigia};
use crate::texto::{acortado, fecha, peso};
use crate::tipos::descripcion;
use crate::vistazo::Vistazo;
use eframe::egui::{
    self, Align, Color32, Context, Event, FontId, Id, Key, Modifiers, OutputCommand, PointerButton, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand, epaint::RectShape, pos2, text::LayoutJob,
    text::TextWrapping, vec2,
};
use std::collections::HashSet;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

/// Abrir más de golpe casi siempre es sin querer.
const MUCHOS: usize = 15;

#[derive(Clone, PartialEq, Debug)]
pub enum Accion {
    Ir(PathBuf),
    /// Abre lo elegido; con `true`, las carpetas en otra pestaña.
    Abrir(bool),
    EnPestana(PathBuf),
    Volver(bool),
    Subir,
    Recargar,
    Pestana(usize),
    /// A la de al lado.
    Pasar(isize),
    CerrarPestana(usize),
    Buscar,
    EscribirRuta,
    Vista(bool),
    Acercar(isize),
    Ocultas,
    Barra,
    /// Dejar uno en segundo plano, o quitarlo.
    Fondo,
    Ordenar(Por),
    AlReves,
    Todas,
    Copiar,
    Cortar,
    Pegar,
    /// En el campo donde se escribe.
    PegarTexto,
    Tirar,
    Restaurar,
    Vaciar,
    Renombrar,
    Nueva,
    Extraer,
    Comprimir,
    AbrirCon,
    /// De lo elegido, si no se dice otra cosa.
    Propiedades(Vec<PathBuf>),
    /// Una carpeta en la barra; con `false`, quitarla.
    Fijar(PathBuf, bool),
    Deshacer,
    Rehacer,
    CopiarRuta,
    Opciones(Pos2),
    Montar(Disco),
    Quitar(Disco),
    /// La vista rápida, abrirla o cerrarla.
    Vistazo,
    Callar,
    Salir,
}

pub struct App {
    pub pestanas: Vec<Pestana>,
    pub cual: usize,
    siguiente_id: u64,
    pub ajustes: Ajustes,
    pub vigia: Vigia,
    pub cristal: Cristal,
    pub dibujos: Dibujos,
    pub lugares: Vec<Vec<Lugar>>,
    /// Lo que queda libre en el disco de la carpeta que se ve.
    pub libre: Option<u64>,
    pub discos: Discos,
    mirador: Mirador,
    cambio: Arc<AtomicBool>,
    pub arrastre: Option<Arrastre>,
    /// Lo que se está copiando, cómo se deshace y dónde caería lo que se arrastra.
    pub obras: Obras,
    /// La pestaña sobre la que se ha parado algo que se arrastra.
    pub espera: Option<(usize, Instant)>,
    /// Cuánto se ve de la fila de las pestañas, de 0 a 1.
    pub ver_pestanas: f32,
    /// Lo último que se dijo de lo elegido.
    pub que_elegido: String,
    ecos: Ecos,
    pub vistazo: Option<Vistazo>,
    /// Dónde se está viendo el archivo en el que están las flechas, si se ve.
    pub sitio_foco: Option<Rect>,
    /// Se empezó un arrastre: hay que decirle a egui que el botón ya no está pulsado.
    soltar: bool,
    /// Lo que se pega en un campo, para dárselo a egui.
    pub texto_pegado: Option<String>,
    /// Desde dónde se elige con un recuadro, y lo que ya estaba elegido.
    recuadro: Option<(Pos2, HashSet<PathBuf>)>,
    /// Cuándo se abrió algo por última vez con el ratón.
    abierto: Instant,
    columnas: usize,
    /// Lo que se ve de alto, para Re Pág y Av Pág.
    pub alto: f32,
    pub menu: Option<Menu>,
    /// La ruta que se está escribiendo.
    pub escribiendo: Option<String>,
    /// Cambia cada vez que se abre un campo, para que empiece de cero.
    pub campo: u64,
    pub aviso: Option<(String, Instant)>,
    /// Se ofrece deshacer lo que cuenta el aviso.
    pub aviso_deshace: bool,
    avisos: (Sender<String>, Receiver<String>),
    con_foco: bool,
    titulo: String,
}

/// Los que se están montando o quitando, y lo que va pasando con ellos.
pub struct Discos {
    /// Por la ruta que tienen en la barra.
    pub ocupados: HashSet<PathBuf>,
    cambio: Arc<AtomicBool>,
    #[expect(clippy::type_complexity)]
    hechos: (Sender<(Disco, Pedida, Hecho)>, Receiver<(Disco, Pedida, Hecho)>),
}

/// La pestaña y la carpeta desde donde se pidió montar uno.
type Pedida = Option<(u64, PathBuf)>;

enum Hecho {
    Montado(Result<PathBuf, String>),
    Quitado(Result<bool, String>),
}

impl Discos {
    fn nuevos(ctx: &Context) -> Self {
        let cambio = Arc::new(AtomicBool::new(false));
        let (suyo, ctx) = (cambio.clone(), ctx.clone());
        discos::vigilar(move || {
            suyo.store(true, Relaxed);
            ctx.request_repaint();
        });
        Self { ocupados: HashSet::new(), cambio, hechos: channel() }
    }
}

impl App {
    /// Monta o quita un disco en otro hilo: puede tener que esperar a la contraseña.
    fn con_disco(&mut self, ctx: &Context, d: Disco, montar: bool) {
        let Some(ruta) = d.montado.clone().or(d.aparato.clone()) else { return };
        if !montar && self.tareas().any(|x| x.toca(&ruta)) {
            return self
                .avisar(t("Espera: aún se está copiando algo ahí", "Wait: something is still being copied there"));
        }
        if !self.discos.ocupados.insert(ruta) {
            return;
        }
        let desde = montar.then(|| (self.p().id, self.p().ruta.clone()));
        let (mandar, ctx) = (self.discos.hechos.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = if montar { Hecho::Montado(discos::montar(&d)) } else { Hecho::Quitado(discos::quitar(&d)) };
            _ = mandar.send((d, desde, r));
            ctx.request_repaint();
        });
    }

    fn atender_discos(&mut self, ctx: &Context) {
        if self.discos.cambio.swap(false, Relaxed) {
            self.lugares = lugares::lugares();
        }
        while let Ok((d, desde, r)) = self.discos.hechos.1.try_recv() {
            self.discos.ocupados.retain(|r| Some(r) != d.montado.as_ref() && Some(r) != d.aparato.as_ref());
            self.lugares = lugares::lugares();
            let que = entre_comillas(Path::new(&d.nombre));
            let mal = |de: &str, por: String| if por.is_empty() { String::new() } else { format!("{de} {que}: {por}") };
            let texto = match r {
                Hecho::Montado(Ok(en)) => {
                    // Si mientras tanto se fue a otra parte, no se le mueve de ahí.
                    if desde == Some((self.p().id, self.p().ruta.clone())) {
                        self.hacer(ctx, Accion::Ir(en));
                        continue;
                    }
                    format!("{que} {}", t("ya está montado", "is mounted"))
                }
                Hecho::Montado(Err(por)) => mal(t("No se pudo montar", "Could not mount"), por),
                Hecho::Quitado(Err(por)) => mal(t("No se pudo quitar", "Could not remove"), por),
                Hecho::Quitado(Ok(apagado)) => {
                    self.salir_de(ctx, d.montado.as_deref());
                    let como = match apagado {
                        true => t("ya se puede desenchufar", "can be unplugged now"),
                        false => t("desmontado", "unmounted"),
                    };
                    format!("{que} {como}")
                }
            };
            if !texto.is_empty() {
                self.avisar(texto);
            }
        }
    }

    /// Las pestañas que estaban en un disco que ya no está vuelven al inicio.
    fn salir_de(&mut self, ctx: &Context, disco: Option<&Path>) {
        let Some(disco) = disco else { return };
        let dentro = |p: &Pestana| p.ruta.starts_with(disco);
        self.pestanas.iter_mut().filter(|p| dentro(p)).for_each(|p| p.ir(lugares::casa()));
        self.llegar(ctx);
    }

    pub fn nueva(abrir: Vec<(PathBuf, Option<PathBuf>)>, cc: &eframe::CreationContext) -> Self {
        let ctx = &cc.egui_ctx;
        tema::preparar(ctx);
        let cambio = Arc::new(AtomicBool::new(false));
        let (suyo, su_ctx) = (cambio.clone(), ctx.clone());
        let mirador = Mirador::nuevo(move || {
            suyo.store(true, Relaxed);
            su_ctx.request_repaint();
        });
        let punteros = cc.display_handle().ok().zip(cc.window_handle().ok()).map(|(d, v)| (d.as_raw(), v.as_raw()));
        let arrastre = match punteros {
            // SAFETY: son los de esta ventana, y `on_exit` suelta el arrastre antes de que se cierre.
            Some((RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(v))) => unsafe {
                Arrastre::nuevo(d.display.as_ptr(), v.surface.as_ptr(), repintar(ctx))
            },
            _ => None,
        };
        let mut a = Self {
            pestanas: vec![],
            cual: 0,
            siguiente_id: 0,
            ajustes: Ajustes::leer(),
            vigia: Vigia::default(),
            cristal: Cristal::default(),
            dibujos: Dibujos::nuevos(ctx),
            lugares: lugares::lugares(),
            libre: None,
            discos: Discos::nuevos(ctx),
            mirador,
            cambio,
            arrastre,
            obras: Obras::default(),
            espera: None,
            ver_pestanas: 0.0,
            que_elegido: String::new(),
            ecos: Ecos::default(),
            vistazo: Some(Vistazo::nuevo(cc.get_proc_address.clone())),
            sitio_foco: None,
            soltar: false,
            texto_pegado: None,
            recuadro: None,
            abierto: Instant::now(),
            columnas: 1,
            alto: 400.0,
            menu: None,
            escribiendo: None,
            campo: 0,
            aviso: None,
            aviso_deshace: false,
            avisos: channel(),
            con_foco: false,
            titulo: String::new(),
        };
        for (d, elegida) in abrir {
            a.abrir_pestana(ctx, d, elegida);
        }
        a.poner_pestana(ctx, 0);
        ctx.copy_text(MARCA.into());
        a
    }

    pub fn p(&mut self) -> &mut Pestana {
        &mut self.pestanas[self.cual]
    }

    pub fn orden(&self) -> Orden {
        self.ajustes.orden(&self.pestanas[self.cual].ruta)
    }

    pub fn avisar(&mut self, texto: impl Into<String>) {
        self.aviso = Some((texto.into(), Instant::now() + Duration::from_secs(6)));
        self.aviso_deshace = false;
    }

    fn abrir_pestana(&mut self, ctx: &Context, ruta: PathBuf, elegida: Option<PathBuf>) {
        self.siguiente_id += 1;
        let mut p = Pestana::nueva(self.siguiente_id, ruta, elegida);
        p.pedir(repintar(ctx));
        // Al lado de la que se está viendo.
        let i = (self.cual + 1).min(self.pestanas.len());
        self.pestanas.insert(i, p);
        self.cual = i;
    }

    fn poner_pestana(&mut self, ctx: &Context, i: usize) {
        self.cual = i.min(self.pestanas.len() - 1);
        self.llegar(ctx);
    }

    /// Se ve otra carpeta: hay que leerla y mirar sus cambios.
    fn llegar(&mut self, ctx: &Context) {
        (self.escribiendo, self.menu, self.recuadro) = (None, None, None);
        let p = &mut self.pestanas[self.cual];
        p.poner_desplaz.get_or_insert(p.desplaz);
        self.mirador.poner(&p.ruta);
        if !p.empezada() {
            p.pedir(repintar(ctx));
        }
        self.libre = lugares::espacio(&p.ruta).map(|e| e.0);
    }

    fn rearreglar(&mut self) {
        let (orden, ocultas) = (self.orden(), self.ajustes.ocultas);
        self.p().arreglar(orden, ocultas);
        self.p().seguir_foco = true;
    }

    pub fn buscar(&mut self, ctx: &Context, texto: Option<String>) {
        let (orden, ocultas, avisar) = (self.orden(), self.ajustes.ocultas, repintar(ctx));
        self.p().buscar(texto, orden, ocultas, avisar);
    }

    pub fn hacer(&mut self, ctx: &Context, a: Accion) {
        match a {
            Accion::Ir(r) => {
                // Si aún no se ha tirado nada, no está.
                if r == lugares::papelera() {
                    self.obras.preparar_papelera();
                }
                if !r.is_dir() {
                    return self.avisar(format!("{}: {}", t("No se puede abrir", "Cannot open"), r.display()));
                }
                self.p().ir(r);
                self.llegar(ctx);
            }
            Accion::Abrir(otra) => self.abrir(ctx, otra),
            Accion::EnPestana(r) => {
                self.abrir_pestana(ctx, r, None);
                self.llegar(ctx);
            }
            Accion::Volver(adelante) => {
                if self.p().volver(adelante) {
                    self.llegar(ctx);
                }
            }
            Accion::Subir => {
                if let Some(d) = self.p().ruta.parent().map(PathBuf::from) {
                    self.hacer(ctx, Accion::Ir(d));
                }
            }
            Accion::Recargar => {
                self.lugares = lugares::lugares();
                self.llegar(ctx);
            }
            Accion::Pestana(i) if i < self.pestanas.len() => self.poner_pestana(ctx, i),
            Accion::Pestana(_) => {}
            Accion::Pasar(n) => {
                let hay = self.pestanas.len() as isize;
                self.poner_pestana(ctx, (self.cual as isize + n).rem_euclid(hay) as usize);
            }
            Accion::CerrarPestana(i) => {
                if self.pestanas.len() == 1 {
                    return ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                self.pestanas.remove(i);
                let cual = if self.cual > i { self.cual - 1 } else { self.cual };
                self.poner_pestana(ctx, cual);
            }
            Accion::Buscar => {
                if self.p().busqueda.is_some() {
                    return self.buscar(ctx, None);
                }
                self.campo += 1;
                self.escribiendo = None;
                self.buscar(ctx, Some(String::new()));
            }
            Accion::EscribirRuta => {
                if self.p().busqueda.is_some() {
                    self.buscar(ctx, None);
                }
                self.campo += 1;
                let mut r = self.p().ruta.to_string_lossy().into_owned();
                if !r.ends_with('/') {
                    r.push('/');
                }
                self.escribiendo = Some(r);
            }
            Accion::Vista(lista) => {
                self.ajustes.lista = lista;
                self.p().seguir_foco = true;
            }
            Accion::Acercar(n) => {
                self.ajustes.acercar(n);
                self.p().seguir_foco = true;
            }
            Accion::Ocultas => {
                self.ajustes.ocultas = !self.ajustes.ocultas;
                if let Some(b) = self.p().busqueda.clone() {
                    self.buscar(ctx, Some(b));
                }
                self.rearreglar();
            }
            Accion::Barra => self.ajustes.barra = !self.ajustes.barra,
            Accion::Fondo => {
                self.ajustes.poner_fondo(!self.ajustes.fondo);
                if self.ajustes.fondo {
                    fondo::dejar();
                    self.avisar(t(
                        "Filles se queda en segundo plano para abrirse al instante",
                        "Filles stays in the background to open instantly",
                    ));
                } else {
                    fondo::quitar();
                    self.avisar(t(
                        "Filles ya no se queda en segundo plano",
                        "Filles no longer stays in the background",
                    ));
                }
            }
            Accion::Ordenar(por) => {
                let antes = self.orden();
                // Lo primero que se quiere ver es lo más nuevo o lo más grande.
                let al_reves = if antes.por == por { !antes.al_reves } else { matches!(por, Por::Fecha | Por::Tam) };
                let ruta = self.p().ruta.clone();
                self.ajustes.poner_orden(&ruta, Orden { por, al_reves });
                self.rearreglar();
            }
            Accion::AlReves => self.hacer(ctx, Accion::Ordenar(self.orden().por)),
            Accion::Todas => self.p().todas(),
            Accion::Copiar => self.copiar(false),
            Accion::Cortar => self.copiar(true),
            Accion::Pegar => self.pegar(),
            Accion::PegarTexto => {
                if let Some(a) = &self.arrastre {
                    a.pegar_texto();
                }
            }
            Accion::Tirar => self.tirar(ctx),
            Accion::Restaurar => self.restaurar(ctx),
            Accion::Vaciar => self.vaciar(),
            Accion::Renombrar => self.pedir_nombre(false),
            Accion::Nueva => self.pedir_nombre(true),
            Accion::Extraer => self.extraer(ctx),
            Accion::AbrirCon => self.pedir_con(ctx),
            Accion::Propiedades(v) => self.propiedades(v),
            Accion::Comprimir => self.pedir_comprimir(),
            Accion::Fijar(r, si) => {
                if let Err(e) = lugares::fijar(&r, si) {
                    let no = t("No se pudo cambiar la barra", "Could not change the sidebar");
                    self.avisar(format!("{no}: {}", crate::tareas::motivo(&e)));
                }
                self.lugares = lugares::lugares();
            }
            Accion::Deshacer => self.deshacer(ctx, false),
            Accion::Rehacer => self.deshacer(ctx, true),
            Accion::CopiarRuta => {
                let mut v: Vec<_> =
                    self.p().que_hay_elegido().iter().map(|e| e.ruta.to_string_lossy().into_owned()).collect();
                if v.is_empty() {
                    v.push(self.p().ruta.to_string_lossy().into_owned());
                }
                self.avisar(if v.len() == 1 {
                    t("Ruta copiada", "Path copied")
                } else {
                    t("Rutas copiadas", "Paths copied")
                });
                ctx.copy_text(v.join("\n"));
            }
            Accion::Montar(d) => self.con_disco(ctx, d, true),
            Accion::Quitar(d) => self.con_disco(ctx, d, false),
            Accion::Opciones(en) => self.menu = Some(Menu::opciones(en)),
            Accion::Vistazo => {
                let p = self.p();
                if p.elegidas.is_empty() && !p.vista.is_empty() {
                    p.elegir(p.foco.unwrap_or(0).min(p.vista.len() - 1), false, false);
                    p.seguir_foco = true;
                }
                let hay = !p.elegidas.is_empty();
                if let Some(v) = &mut self.vistazo {
                    v.abrir(hay && !v.abierto());
                }
                self.menu = None;
            }
            Accion::Callar => self.vistazo.iter_mut().for_each(Vistazo::silencio),
            Accion::Salir => {
                if self.menu.is_none() && self.viendo() {
                    self.hacer(ctx, Accion::Vistazo);
                } else if self.menu.is_some() || self.escribiendo.is_some() {
                    (self.menu, self.escribiendo) = (None, None);
                } else if self.p().busqueda.is_some() {
                    self.buscar(ctx, None);
                } else {
                    self.p().ninguna();
                }
            }
        }
    }

    /// Si la vista rápida está abierta.
    pub fn viendo(&self) -> bool {
        self.vistazo.as_ref().is_some_and(Vistazo::abierto)
    }

    fn abrir(&mut self, ctx: &Context, otra: bool) {
        if self.viendo() {
            self.hacer(ctx, Accion::Vistazo);
        }
        let v = self.p().que_hay_elegido();
        if v.len() > MUCHOS {
            return self.avisar(t("Son demasiados para abrirlos a la vez", "That is too many to open at once"));
        }
        let (carpetas, archivos): (Vec<_>, Vec<_>) = v.into_iter().partition(|e| e.carpeta);
        // Un comprimido se abre sacando lo que tiene.
        let (comprimidos, archivos): (Vec<_>, Vec<_>) = archivos.into_iter().partition(|e| se_extrae(&e.nombre));
        if !comprimidos.is_empty() {
            self.extraer(ctx);
        }
        for a in archivos {
            self.lanzar(ctx, &a);
        }
        match carpetas.as_slice() {
            [una] if !otra => self.hacer(ctx, Accion::Ir(una.ruta.clone())),
            varias => varias.iter().for_each(|c| self.hacer(ctx, Accion::EnPestana(c.ruta.clone()))),
        }
    }

    /// Con el programa que tenga puesto el sistema para ese tipo.
    fn lanzar(&self, ctx: &Context, e: &Entrada) {
        let no = format!("{} «{}»", t("No hay ningún programa que abra", "There is no program to open"), e.nombre);
        self.gio(ctx, "open", vec![e.ruta.clone()], e.ruta.parent(), no);
    }

    pub fn lanzar_con(&self, ctx: &Context, a: &Programa, de: Vec<PathBuf>) {
        let no = format!("{} {}", t("No se pudo abrir", "Could not open"), a.nombre);
        let aqui = de.first().and_then(|r| r.parent()).map(Path::to_owned);
        self.gio(ctx, "launch", std::iter::once(a.archivo.clone()).chain(de).collect(), aqui.as_deref(), no);
    }

    /// Desde ahora, ese tipo se abre con ese programa, aquí y en los demás.
    pub fn usar_siempre(&mut self, ctx: &Context, tipo: &str, a: &Programa) {
        let no = t("No se pudo cambiar el programa", "Could not change the program").to_owned();
        self.gio(ctx, "mime", vec![tipo.into(), a.id.clone().into()], None, no);
        self.avisar(match espanol() {
            true => format!("Desde ahora se abre con {}", a.nombre),
            false => format!("From now on it opens with {}", a.nombre),
        });
    }

    fn gio(&self, ctx: &Context, orden: &'static str, con: Vec<PathBuf>, en: Option<&Path>, no: String) {
        let (mandar, ctx, en) = (self.avisos.0.clone(), ctx.clone(), en.map(Path::to_owned));
        std::thread::spawn(move || {
            let mut c = Command::new("gio");
            c.arg(orden).args(&con).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            if let Some(d) = en {
                c.current_dir(d);
            }
            // En su propio grupo: que siga abierto al cerrar esta ventana.
            if !c.process_group(0).status().is_ok_and(|s| s.success()) {
                _ = mandar.send(no);
                ctx.request_repaint();
            }
        });
    }

    fn teclas(&mut self, ctx: &Context) {
        use Accion::*;
        // Al pulsar Ctrl+V llega la `MARCA`: lo que hay que pegar se lee aparte.
        let es_marca = |e: &Event| matches!(e, Event::Paste(s) if s == MARCA);
        let pegar = ctx.input_mut(|i| i.events.extract_if(.., |e| es_marca(e)).count() > 0);
        if self.hay_cuadro() {
            if pegar {
                self.hacer(ctx, PegarTexto);
            }
            return;
        }
        // Al buscar, el campo siempre está activo: si hay algo elegido, las teclas son para eso.
        let del_campo = self.escribiendo.is_some() || self.p().busqueda.is_some() && self.p().elegidas.is_empty();
        let en_campo = self.escribiendo.is_some() || self.p().busqueda.is_some();
        let (columnas, filas) = (self.columnas as isize, (self.alto / self.celda_alto()) as isize);
        let (mut v, mut pasos, mut escrito) = (vec![], vec![], String::new());
        let (ruta_a_medias, lista) = (self.escribiendo.is_some(), self.ajustes.lista);
        let viendo = self.viendo();
        if pegar {
            v.push(if en_campo { PegarTexto } else { Pegar });
        }
        ctx.input_mut(|i| {
            let alt = i.modifiers.alt;
            i.events.retain(|e| {
                let (key, m) = match e {
                    Event::Key { key, pressed: true, modifiers, .. } => (*key, *modifiers),
                    Event::PointerButton { button: PointerButton::Extra1, pressed: true, .. } => {
                        v.push(Volver(false));
                        return true;
                    }
                    Event::PointerButton { button: PointerButton::Extra2, pressed: true, .. } => {
                        v.push(Volver(true));
                        return true;
                    }
                    Event::Copy | Event::Cut if !del_campo => {
                        v.push(if *e == Event::Copy { Copiar } else { Cortar });
                        return false;
                    }
                    // Alt+3 es la tercera pestaña, y no escribir un 3.
                    Event::Text(_) if alt => return false,
                    // Espacio es la vista rápida, y con ella abierta no se busca.
                    Event::Text(s) if !del_campo && (viendo || s.trim().is_empty()) => return false,
                    // Escribir sin más empieza a buscar.
                    Event::Text(s) if !en_campo && !s.trim().is_empty() => {
                        escrito.push_str(s);
                        return false;
                    }
                    _ => return true,
                };
                let ctrl = m.command;
                let accion = match key {
                    Key::Escape => Salir,
                    Key::T if ctrl => EnPestana(PathBuf::new()),
                    Key::W if ctrl => CerrarPestana(usize::MAX),
                    Key::L if ctrl => EscribirRuta,
                    Key::F if ctrl => Buscar,
                    Key::H if ctrl => Ocultas,
                    Key::R if ctrl => Recargar,
                    Key::F5 => Recargar,
                    Key::F9 => Barra,
                    Key::Tab if ctrl => Pasar(if m.shift { -1 } else { 1 }),
                    Key::PageUp if ctrl => Pasar(-1),
                    Key::PageDown if ctrl => Pasar(1),
                    Key::Num1 if ctrl => Vista(true),
                    Key::Num2 if ctrl => Vista(false),
                    Key::Plus | Key::Equals if ctrl => Acercar(1),
                    Key::Minus if ctrl => Acercar(-1),
                    Key::ArrowLeft if m.alt => Volver(false),
                    Key::ArrowRight if m.alt => Volver(true),
                    Key::ArrowUp if m.alt => Subir,
                    Key::Num1
                    | Key::Num2
                    | Key::Num3
                    | Key::Num4
                    | Key::Num5
                    | Key::Num6
                    | Key::Num7
                    | Key::Num8
                    | Key::Num9
                        if m.alt =>
                    {
                        Pestana(key as usize - Key::Num1 as usize)
                    }
                    // Al escribir una ruta, lo demás es del campo.
                    _ if ruta_a_medias => return true,
                    Key::Space if !del_campo && !ctrl => Vistazo,
                    Key::M if viendo && !ctrl => Callar,
                    Key::Enter if m.alt => Propiedades(vec![]),
                    Key::Enter => Abrir(ctrl),
                    Key::Z if ctrl && m.shift => Rehacer,
                    Key::Y if ctrl => Rehacer,
                    Key::Z if ctrl => Deshacer,
                    Key::N if ctrl && m.shift => Nueva,
                    Key::F2 => Renombrar,
                    Key::Delete if !del_campo => Tirar,
                    Key::ArrowDown => return (pasos.push((columnas, m.shift)), false).1,
                    Key::ArrowUp => return (pasos.push((-columnas, m.shift)), false).1,
                    Key::PageDown => return (pasos.push((columnas * filas.max(1), m.shift)), false).1,
                    Key::PageUp => return (pasos.push((-columnas * filas.max(1), m.shift)), false).1,
                    // Y al buscar, lo que mueve el cursor.
                    _ if en_campo => return true,
                    Key::ArrowRight if !lista => return (pasos.push((1, m.shift)), false).1,
                    Key::ArrowLeft if !lista => return (pasos.push((-1, m.shift)), false).1,
                    Key::Home => return (pasos.push((isize::MIN, m.shift)), false).1,
                    Key::End => return (pasos.push((isize::MAX, m.shift)), false).1,
                    Key::Backspace => Subir,
                    Key::A if ctrl => Todas,
                    Key::C if ctrl && m.shift => CopiarRuta,
                    _ => return true,
                };
                v.push(accion);
                false
            });
        });
        for (n, mayus) in pasos {
            let p = self.p();
            match n {
                isize::MIN | isize::MAX if !p.vista.is_empty() => {
                    p.elegir(if n > 0 { p.vista.len() - 1 } else { 0 }, false, mayus);
                    p.seguir_foco = true;
                }
                // Fuera de la primera fila no hay nada: se queda donde está.
                isize::MIN | isize::MAX => {}
                n => p.mover(n, mayus),
            }
        }
        for a in v {
            let a = match a {
                EnPestana(_) => EnPestana(self.p().ruta.clone()),
                CerrarPestana(_) => CerrarPestana(self.cual),
                // Sin nada elegido, al buscar se abre lo primero.
                Abrir(otra) => {
                    if self.p().elegidas.is_empty() && en_campo {
                        self.p().elegir(0, false, false);
                    }
                    Abrir(otra)
                }
                a => a,
            };
            self.hacer(ctx, a);
        }
        if !escrito.is_empty() {
            self.campo += 1;
            self.menu = None;
            self.buscar(ctx, Some(escrito));
        }
    }

    fn celda_alto(&self) -> f32 {
        if self.ajustes.lista { FILAS[self.ajustes.fila] } else { TAMANOS[self.ajustes.tam] + 64.0 }
    }

    /// Dónde va cada archivo, dentro de lo que se desplaza.
    fn rejilla(&self, ancho: f32, arriba: f32) -> Rejilla {
        let n = self.pestanas[self.cual].vista.len();
        let alto = self.celda_alto();
        let util = ancho - 2.0 * LADOS;
        let (columnas, celda, ficha) = if self.ajustes.lista {
            (1, vec2(util, alto), vec2(util, alto - 2.0))
        } else {
            let justo = (TAMANOS[self.ajustes.tam] + 36.0).max(104.0);
            let c = ((util / justo) as usize).max(1);
            // Lo que sobra se reparte entre ellas.
            let celda = vec2(util / c as f32, alto);
            (c, celda, vec2((justo + 4.0).min(celda.x - 8.0), alto - 8.0))
        };
        let grupos = if self.ajustes.lista { self.pestanas[self.cual].grupos.clone() } else { Arc::default() };
        Rejilla { n, columnas, celda, ficha, origen: pos2(LADOS, arriba), grupos }
    }

    /// Los archivos. `cabeza` es lo que tapa la cabecera.
    fn archivos(&mut self, ui: &mut Ui, zona: Rect, cabeza: f32) -> Option<Accion> {
        let ctx = ui.ctx().clone();
        let g = self.rejilla(zona.width(), cabeza + 6.0);
        (self.columnas, self.alto) = (g.columnas, zona.height() - cabeza - 12.0);
        // Lo que flota abajo no puede tapar el último para siempre.
        let pie = if self.pestanas[self.cual].ruta == lugares::papelera() { 74.0 } else { 46.0 };
        let total = g.alto() + pie + 6.0;
        let p = &mut self.pestanas[self.cual];
        let maximo = (total - zona.height()).max(0.0);
        // Si aún se está leyendo la carpeta, el foco es de la de antes.
        if p.cargando.is_none()
            && std::mem::take(&mut p.seguir_foco)
            && let Some(f) = p.foco
        {
            let mut r = g.celda_de(f);
            // Con el primero de un grupo, que se vea también su nombre.
            if g.grupos.iter().any(|x| x.0 == f) {
                r.min.y -= GRUPO;
            }
            let en = p.poner_desplaz.unwrap_or(p.desplaz);
            let abajo = r.bottom() + pie - zona.height();
            let a = if abajo - r.top() > -cabeza {
                r.top() - cabeza - 6.0
            } else {
                en.min(r.top() - cabeza - 6.0).max(abajo)
            };
            if a != en {
                p.poner_desplaz = Some(a);
            }
        }
        let mut area = egui::ScrollArea::vertical()
            .id_salt(p.id)
            .auto_shrink(false)
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: egui::scroll_area::DragScroll::Never,
                ..Default::default()
            })
            .scroll_bar_rect(Rect::from_min_max(zona.min + vec2(0.0, cabeza), zona.max - vec2(2.0, 6.0)));
        if p.cargando.is_none()
            && let Some(d) = p.poner_desplaz.take()
        {
            area = area.vertical_scroll_offset(d.clamp(0.0, maximo));
        }
        let mut hijo = ui.new_child(UiBuilder::new().max_rect(zona).id_salt("archivos"));
        hijo.set_clip_rect(zona);
        let cual = (p.id, p.vez, self.ajustes.lista);
        hijo.set_opacity(aparecer(&ctx, Id::unique("archivos").with(cual)));
        self.obras.destinos.push((zona, Some(self.pestanas[self.cual].ruta.clone())));
        self.sitio_foco = None;
        let salida = area.show_viewport(&mut hijo, |ui, _| {
            ui.set_min_size(vec2(zona.width(), total));
            let origen = ui.min_rect().min;
            let hacer = self.raton(ui, zona, origen, &g);
            let (a, b) = (g.linea(zona.top() - origen.y).0, g.linea(zona.bottom() - origen.y).0 + 1);
            for i in (a * g.columnas).min(g.n)..(b * g.columnas).min(g.n) {
                let r = g.ficha_de(i).translate(origen.to_vec2());
                let e = self.pestanas[self.cual].vista[i].clone();
                if e.carpeta && self.obras.encima.is_some() {
                    self.obras.destinos.push((r.intersect(zona), Some(e.ruta.clone())));
                }
                if let Some(Cuadro::Nombre { que: Que::Cambiar(q), junto, .. }) = &mut self.obras.cuadro
                    && *q == e.ruta
                {
                    // En la lista, debajo del nombre y no en medio de la fila.
                    *junto = Some(if self.ajustes.lista { r.with_max_x(r.right().min(r.left() + 420.0)) } else { r });
                }
                let donde = if self.ajustes.lista { self.fila(ui, r, i, &e) } else { self.ficha(ui, r, i, &e) };
                let a_la_vista = zona.with_min_y(zona.top() + cabeza).contains(donde.center());
                if a_la_vista && self.pestanas[self.cual].foco == Some(i) {
                    self.sitio_foco = Some(donde);
                }
            }
            for (n, (_, nombre)) in g.grupos.iter().enumerate() {
                let r = Rect::from_min_size(pos2(LADOS, g.arriba_de(n)), vec2(g.celda.x, GRUPO));
                self.nombre_de_grupo(ui, r.translate(origen.to_vec2()), nombre);
            }
            if let Some((de, _)) = &self.recuadro
                && let Some(a) = ctx.pointer_latest_pos()
            {
                let r = Rect::from_two_pos(*de + origen.to_vec2(), a);
                let c = self.vigia.tema.acento;
                ui.painter().rect(
                    r,
                    3.0,
                    c.gamma_multiply(0.14),
                    Stroke::new(1.0, c.gamma_multiply(0.7)),
                    StrokeKind::Inside,
                );
            }
            hacer
        });
        let p = &mut self.pestanas[self.cual];
        p.desplaz = salida.state.clamped_offset().y;
        // Con algo a cuestas, cerca del borde la vista se mueve.
        if let Some((x, _)) = self.obras.encima.filter(|e| zona.contains(e.0)) {
            let sale = (x.y - zona.bottom() + 40.0).max(0.0) - (zona.top() + cabeza + 30.0 - x.y).max(0.0);
            if sale != 0.0 && x.y > zona.top() + cabeza {
                p.poner_desplaz = Some(p.desplaz + sale * 0.3);
                ctx.request_repaint();
            }
        }
        self.nada(ui, zona, cabeza);
        salida.inner
    }

    fn nombre_de_grupo(&self, ui: &Ui, r: Rect, nombre: &str) {
        if !ui.is_rect_visible(r) {
            return;
        }
        let (tema, y) = (self.vigia.tema, r.bottom() - 13.0);
        let g = recortado(ui.painter(), nombre, 12.5, mezcla(tema.tenue, tema.texto, 0.4), r.width() / 2.0);
        let x = r.left() + 12.0;
        let raya = x + g.size().x + 12.0..=r.right() - 12.0;
        poner(ui.painter(), g, x, y);
        ui.painter().hline(raya, y, Stroke::new(1.0, tema.texto.gamma_multiply(0.09)));
    }

    /// Lo que cambie qué se ve se devuelve, para hacerlo después de dibujar: `g` es de lo que hay ahora.
    fn raton(&mut self, ui: &mut Ui, zona: Rect, origen: Pos2, g: &Rejilla) -> Option<Accion> {
        let ctx = ui.ctx().clone();
        let resp = ui.interact(zona, ui.scope_id().with("fondo"), Sense::click_and_drag());
        // Mientras llega otra carpeta, lo que se ve es la de antes.
        if self.p().cargando.is_some() {
            return None;
        }
        let (m, desde, ahora) = ctx.input(|i| (i.modifiers, i.pointer.press_origin(), i.pointer.latest_pos()));
        let (ctrl, mayus) = (m.command, m.shift);
        let en = |x: Pos2| g.en(x - origen.to_vec2());
        let apretado = |b| resp.contains_pointer() && ctx.input(|i| i.pointer.button_pressed(b));
        let encima = resp.is_pointer_button_down_on() || resp.contains_pointer() && !ctx.egui_is_using_pointer();
        if encima && let Some(x) = ahora {
            if apretado(PointerButton::Primary) && resp.is_pointer_button_down_on() {
                match en(x) {
                    // Si ya estaba elegido no cambia nada todavía: quizá se vayan a arrastrar todos.
                    Some(i) if self.p().elegida(i) && !ctrl && !mayus => self.p().foco = Some(i),
                    Some(i) => self.p().elegir(i, ctrl, mayus),
                    None if !ctrl && !mayus => self.p().ninguna(),
                    None => {}
                }
            }
            if apretado(PointerButton::Secondary) && resp.is_pointer_button_down_on() {
                match en(x) {
                    Some(i) if !self.p().elegida(i) => self.p().elegir(i, false, false),
                    // La vista rápida es del que se pulsa.
                    Some(i) => self.p().foco = Some(i),
                    None => self.p().ninguna(),
                }
                self.menu = Some(Menu::archivos(x));
            }
        }
        if let Some(i) = resp.interact_pointer_pos().and_then(en) {
            // egui cuenta como triple un doble clic que venga justo después de otro clic en otro sitio.
            let doble = resp.double_clicked() || resp.triple_clicked() && self.abierto.elapsed() > TRIPLE;
            if doble && !ctrl && !mayus {
                self.abierto = Instant::now();
                self.p().elegir(i, false, false);
                return Some(Accion::Abrir(false));
            }
            if resp.clicked() && !ctrl && !mayus {
                self.p().elegir(i, false, false);
            }
            if resp.middle_clicked() && self.p().vista[i].carpeta {
                let r = self.p().vista[i].ruta.clone();
                return Some(Accion::EnPestana(r));
            }
        }
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(x) = desde
        {
            match en(x) {
                Some(i) => self.arrastrar(&ctx, i),
                None => {
                    let base = if ctrl || mayus { self.p().elegidas.clone() } else { HashSet::new() };
                    self.recuadro = Some((x - origen.to_vec2(), base));
                }
            }
        }
        if let (Some((de, base)), Some(x)) = (self.recuadro.clone(), ahora) {
            let r = Rect::from_two_pos(de, x - origen.to_vec2());
            let p = &mut self.pestanas[self.cual];
            p.elegidas = base;
            p.elegidas.extend(g.en_recuadro(r).map(|i| p.vista[i].ruta.clone()));
            // Cerca del borde, la vista sigue al ratón.
            let sale = (x.y - zona.bottom() + 30.0).max(0.0) - (zona.top() + 80.0 - x.y).max(0.0);
            if sale != 0.0 {
                p.poner_desplaz = Some(p.desplaz + sale * 0.25);
                ctx.request_repaint();
            }
            if !ctx.input(|i| i.pointer.primary_down()) {
                self.recuadro = None;
            }
        }
        let pasos = ctx.input(|i| i.events.iter().map(rueda).sum::<f32>());
        (pasos != 0.0 && ctrl && resp.contains_pointer()).then(|| Accion::Acercar(pasos.signum() as isize))
    }

    fn arrastrar(&mut self, ctx: &Context, i: usize) {
        let Some(a) = &self.arrastre else { return };
        let p = &self.pestanas[self.cual];
        let v: Vec<PathBuf> = p.que_hay_elegido().iter().map(|e| e.ruta.clone()).collect();
        let lado = self.lado(ctx);
        // Delante va el que se agarró.
        let otros = p.que_hay_elegido().into_iter().filter(|e| e.ruta != p.vista[i].ruta).take(2);
        let dibujos: Vec<_> = std::iter::once(p.vista[i].clone())
            .chain(otros)
            .filter_map(|e| Some((*self.dibujos.de(&e, lado).0?.imagen).clone()))
            .collect();
        let tema = self.vigia.tema;
        let dibujo = crate::asomar::monton(&dibujos, v.len(), tema.acento, tema.en_acento);
        a.empezar(&v, dibujo.as_ref());
        self.llevar(v);
        self.soltar = true;
        ctx.request_repaint();
    }

    /// Los píxeles por lado de los dibujos.
    pub fn lado(&self, ctx: &Context) -> usize {
        let tam = if self.ajustes.lista { FILAS[self.ajustes.fila] - 8.0 } else { TAMANOS[self.ajustes.tam] };
        (tam * ctx.pixels_per_point()).round() as usize
    }

    /// Cuánto está elegido y cuánto tiene el ratón encima, de 0 a 1.
    fn estado(&self, ui: &Ui, r: Rect, e: &Entrada) -> (f32, f32) {
        let elegida = self.pestanas[self.cual].elegidas.contains(&e.ruta);
        let encima = self.recuadro.is_none() && ui.rect_contains_pointer(r) && self.menu.is_none();
        let id = Id::unique(("ficha", &e.ruta));
        (suave(ui.ctx(), id.with("elegida"), elegida), suave(ui.ctx(), id, encima))
    }

    /// Al pasar por encima se aclara; si además está elegida, se aviva su color.
    fn fondo(&self, elegida: f32, encima: f32) -> Color32 {
        let tema = self.vigia.tema;
        mezcla(tema.texto.gamma_multiply(0.07 * encima), tema.acento.gamma_multiply(0.22 + 0.06 * encima), elegida)
    }

    /// Las flechas están aquí, aunque no sea lo único elegido.
    fn con_flechas(&self, i: usize) -> bool {
        let p = &self.pestanas[self.cual];
        p.foco == Some(i) && p.elegidas.len() != 1
    }

    /// Devuelve lo que ocupa de verdad, que casi nunca es todo el cuadro.
    fn dibujo(&mut self, ui: &Ui, r: Rect, e: &Entrada) -> Rect {
        let lado = self.lado(ui.ctx());
        let (d, mini) = self.dibujos.de(e, lado);
        // Muy pequeñas no se distinguirían.
        let asoma = e.carpeta && !self.ajustes.lista && r.width() >= 64.0;
        let con_fotos = if asoma { self.dibujos.con_fotos(e, lado) } else { None };
        let sobre_icono = mini || con_fotos.is_some();
        let Some(d) = con_fotos.or(d) else { return r };
        let ppp = ui.ctx().pixels_per_point();
        let sitio = |d: &Dibujo| {
            // Mientras llega la del tamaño nuevo, la de antes se estira.
            let m: Vec2 = d.textura.resolution_vec2() * (lado as f32 / d.lado as f32) / ppp;
            // En píxeles enteros, para que no salga borroso.
            let min = ((r.center() - m / 2.0).to_vec2() * ppp).round() / ppp;
            Rect::from_min_size(min.to_pos2(), m)
        };
        let donde = sitio(&d);
        let p = ui.painter();
        let ver = llegado(ui.ctx(), d.desde);
        let fuerza = if e.oculta() || self.obras.cortadas.contains(&e.ruta) { 0.5 } else { 1.0 };
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // El icono se va mientras llega lo suyo; al principio poco, para que no se transparente todo a la vez.
        if sobre_icono
            && ver < 1.0
            && let Some(i) = self.dibujos.icono(e, lado)
        {
            let color = Color32::WHITE.gamma_multiply(fuerza * (1.0 - ver.powi(3)));
            p.image(i.textura.id(), sitio(&i), uv, color);
        }
        if mini {
            marcas::miniatura(p, donde, e, &d, &self.vigia.tema, fuerza * ver);
        } else {
            p.image(d.textura.id(), donde, uv, Color32::WHITE.gamma_multiply(fuerza * ver));
        }
        if e.enlace {
            let c = donde.left_bottom() + vec2(9.0, -9.0);
            p.circle_filled(c, 8.0, self.vigia.tema.barra);
            p.text(c, egui::Align2::CENTER_CENTER, "↗", FontId::proportional(11.0), self.vigia.tema.texto);
        }
        // Los iconos casi siempre dejan aire alrededor, que no es suyo.
        let en = |x: Pos2| donde.min + x.to_vec2() * donde.size();
        Rect::from_min_max(en(d.ocupa.min), en(d.ocupa.max))
    }

    /// Devuelve dónde quedó su dibujo.
    fn ficha(&mut self, ui: &Ui, r: Rect, i: usize, e: &Entrada) -> Rect {
        let tema = self.vigia.tema;
        let tam = TAMANOS[self.ajustes.tam];
        let (elegida, encima) = self.estado(ui, r, e);
        // Lo elegido se marca ciñéndose a la imagen y al nombre, no con toda la celda.
        let (marco, pildora) = (ui.painter().add(Shape::Noop), ui.painter().add(Shape::Noop));
        let sitio = Rect::from_center_size(pos2(r.center().x, r.top() + 8.0 + tam / 2.0), Vec2::splat(tam));
        let donde = self.dibujo(ui, sitio, e);
        let caja = Rect::from_center_size(donde.center(), donde.size().max(Vec2::splat(28.0)) + Vec2::splat(12.0));
        if elegida > 0.0 || encima > 0.0 {
            let raya = Stroke::new(1.5, tema.acento.gamma_multiply(0.6 * elegida));
            let fondo = self.fondo(elegida, encima);
            ui.painter().set(marco, RectShape::new(caja, 10.0, fondo, raya, StrokeKind::Inside));
        }
        if self.con_flechas(i) {
            let raya = Stroke::new(1.0, tema.acento.gamma_multiply(0.6));
            ui.painter().rect_stroke(caja, 10.0, raya, StrokeKind::Inside);
        }
        let color = mezcla(if e.oculta() { tema.tenue } else { tema.texto }, tema.en_acento, elegida);
        let texto = |s: &str, letra: f32, color: Color32, filas: usize| {
            let mut j = LayoutJob::simple(s.to_owned(), FontId::proportional(letra), color, r.width() - 10.0);
            j.halign = Align::Center;
            j.wrap = TextWrapping {
                max_width: r.width() - 10.0,
                max_rows: filas,
                break_anywhere: false,
                ..Default::default()
            };
            ui.painter().layout_job(j)
        };
        let filas = if e.dentro.is_empty() { 2 } else { 1 };
        let mut nombre = texto(&e.nombre, 13.0, color, filas);
        let cortado = nombre.elided;
        if cortado && let Some(s) = acortado(&e.nombre, |s| !texto(s, 13.0, color, filas).elided) {
            nombre = texto(&s, 13.0, color, filas);
        }
        let y = r.top() + 8.0 + tam + 11.0;
        if cortado && ui.rect_contains_pointer(r) && self.menu.is_none() && self.recuadro.is_none() {
            self.ayuda(ui, r, i, &e.nombre);
        }
        let baja = nombre.size().y;
        if elegida > 0.0 {
            let r = Rect::from_center_size(pos2(r.center().x, y + baja / 2.0), nombre.rect.size() + vec2(14.0, 5.0));
            ui.painter().set(pildora, RectShape::filled(r, 7.0, tema.acento.gamma_multiply(elegida)));
        }
        ui.painter().galley(pos2(r.center().x, y), nombre, color);
        if !e.dentro.is_empty() {
            ui.painter().galley(pos2(r.center().x, y + baja + 4.0), texto(&e.dentro, 11.5, tema.tenue, 1), tema.tenue);
        }
        donde
    }

    fn fila(&mut self, ui: &Ui, r: Rect, i: usize, e: &Entrada) -> Rect {
        let tema = self.vigia.tema;
        let (elegida, encima) = self.estado(ui, r, e);
        if elegida > 0.0 || encima > 0.0 {
            ui.painter().rect_filled(r, 8.0, self.fondo(elegida, encima));
        }
        if elegida > 0.0 {
            let alto = (r.height() - 14.0) * elegida;
            let raya = Rect::from_center_size(pos2(r.left() + 3.5, r.center().y), vec2(3.0, alto));
            ui.painter().rect_filled(raya, 1.5, tema.acento);
        }
        if self.con_flechas(i) {
            ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, tema.acento.gamma_multiply(0.6)), StrokeKind::Inside);
        }
        let lado = r.height() - 6.0;
        let sitio = Rect::from_center_size(pos2(r.left() + 10.0 + lado / 2.0, r.center().y), Vec2::splat(lado));
        let donde = self.dibujo(ui, sitio, e);
        let col = columnas(r);
        let texto = |s: String, x0: f32, x1: f32, color: Color32, derecha: bool| {
            let mut j = LayoutJob::simple_singleline(s, FontId::proportional(13.5), color);
            j.wrap = TextWrapping::truncate_at_width((x1 - x0).max(10.0));
            let g = ui.painter().layout_job(j);
            let x = if derecha { x1 - g.size().x } else { x0 };
            let ancho = g.size().x;
            let y = r.center().y - g.size().y / 2.0;
            let cortado = g.elided;
            ui.painter().galley(pos2(x, y), g, color);
            (x + ancho, cortado)
        };
        let x = r.left() + 20.0 + lado;
        let color = if e.oculta() { tema.tenue } else { tema.texto };
        let nombre = corto(ui.painter(), &e.nombre, 13.5, col[0] - x);
        let (fin, cortado) = texto(nombre.clone(), x, col[0], color, false);
        let cortado = cortado || nombre != e.nombre;
        if !e.dentro.is_empty() && col[0] - fin > 60.0 {
            texto(e.dentro.clone(), fin + 12.0, col[0], tema.tenue, false);
        }
        if cortado && ui.rect_contains_pointer(r) && self.menu.is_none() && self.recuadro.is_none() {
            self.ayuda(ui, r, i, &e.nombre);
        }
        if col[1] > col[0] {
            texto(descripcion_de(e), col[0] + 14.0, col[1], tema.tenue, false);
        }
        if !e.carpeta {
            texto(peso(e.tam), col[1] + 6.0, col[2], tema.tenue, true);
        }
        if col[3] > col[2]
            && let Some(f) = e.fecha
        {
            texto(fecha(f), col[2] + 24.0, col[3], tema.tenue, false);
        }
        donde
    }

    /// El nombre entero, cuando no cabe.
    fn ayuda(&self, ui: &Ui, r: Rect, i: usize, nombre: &str) {
        let id = Id::unique(("nombre", self.pestanas[self.cual].id, i));
        let resp = ui.interact(r, id, Sense::hover());
        resp.on_hover_ui_at_pointer(|ui| self.globo(ui, nombre));
    }

    /// Lo que se dice cuando no hay nada que enseñar.
    fn nada(&mut self, ui: &Ui, zona: Rect, cabeza: f32) {
        let tema = self.vigia.tema;
        let p = &self.pestanas[self.cual];
        let vacia = Icono::Carpeta;
        let (icono, texto, ademas) = match (&p.cargando, &p.fallo) {
            (Some(c), _) if c.elapsed() < Duration::from_millis(400) => {
                return ui.ctx().request_repaint_after(Duration::from_millis(420));
            }
            (Some(_), _) => (None, t("Leyendo…", "Reading…").to_owned(), ""),
            (_, Some(f)) => (Some(Icono::Cuidado), f.clone(), ""),
            _ if !p.vista.is_empty() => return,
            _ if p.buscando() => (Some(Icono::Buscar), t("Buscando…", "Searching…").to_owned(), ""),
            _ if p.busqueda.as_ref().is_some_and(|b| !b.trim().is_empty()) => (
                Some(Icono::Buscar),
                t("No hay nada con ese nombre", "Nothing has that name").to_owned(),
                t("Ni aquí ni en las subcarpetas", "Neither here nor in the subfolders"),
            ),
            _ if p.ruta == lugares::papelera() => {
                (Some(Icono::Papelera), t("La papelera está vacía", "The trash is empty").to_owned(), "")
            }
            _ if p.solo_ocultos() => (
                Some(vacia),
                t("Aquí solo hay archivos ocultos", "There are only hidden files here").to_owned(),
                t("Ctrl+H los enseña", "Ctrl+H shows them"),
            ),
            _ => (
                Some(vacia),
                t("La carpeta está vacía", "The folder is empty").to_owned(),
                t("Arrastra algo aquí para guardarlo", "Drag something here to keep it"),
            ),
        };
        let c = pos2(zona.center().x, (zona.top() + cabeza + zona.bottom()) / 2.0);
        if p.cargando.is_some() {
            ui.painter().rect_filled(zona, 0.0, tema.panel);
        }
        let mut p = ui.painter().clone();
        p.set_opacity(aparecer(ui.ctx(), Id::unique("nada").with((self.pestanas[self.cual].id, icono))));
        let cabe = zona.height() - cabeza > 220.0;
        if let Some(i) = icono.filter(|_| cabe) {
            let c = c - vec2(0.0, 46.0);
            p.circle_filled(c, 52.0, tema.texto.gamma_multiply(0.045));
            dibujar_a(&p, i, c, 58.0, tema.tenue.gamma_multiply(0.8));
        }
        let y = c.y + if icono.is_some() && cabe { 32.0 } else { 0.0 };
        p.text(pos2(c.x, y), egui::Align2::CENTER_CENTER, texto, FontId::proportional(16.0), tema.texto);
        let en = pos2(c.x, y + 24.0);
        p.text(en, egui::Align2::CENTER_CENTER, ademas, FontId::proportional(13.0), tema.tenue);
    }
}

const LADOS: f32 = 10.0;
/// Lo que ocupa el nombre de un grupo en la lista.
const GRUPO: f32 = 34.0;
/// La ventana solo avisa de Ctrl+V si cree que hay algo que pegar, y el portapapeles del sistema no lo mira.
const MARCA: &str = "\u{200b}";
/// Un tercer clic tan seguido sobra: que no abra lo que haya salido debajo.
const TRIPLE: Duration = Duration::from_millis(900);

struct Rejilla {
    n: usize,
    columnas: usize,
    celda: Vec2,
    /// Lo que se puede pulsar de cada celda: entre dos queda sitio para empezar un recuadro.
    ficha: Vec2,
    origen: Pos2,
    /// Solo en la lista: el nombre de cada uno ocupa sitio encima de sus filas.
    grupos: Arc<[Grupo]>,
}

impl Rejilla {
    fn celda_de(&self, i: usize) -> Rect {
        let (f, c) = (i / self.columnas, i % self.columnas);
        let nombres = self.grupos.partition_point(|g| g.0 <= i) as f32 * GRUPO;
        let min = self.origen + vec2(c as f32 * self.celda.x, f as f32 * self.celda.y + nombres);
        Rect::from_min_size(min, self.celda)
    }

    fn alto(&self) -> f32 {
        self.origen.y + self.n.div_ceil(self.columnas) as f32 * self.celda.y + self.grupos.len() as f32 * GRUPO
    }

    /// Dónde empieza el nombre de un grupo.
    fn arriba_de(&self, n: usize) -> f32 {
        self.origen.y + self.grupos[n].0 as f32 * self.celda.y + n as f32 * GRUPO
    }

    /// Qué línea hay a esa altura. Con `true`, lo que hay es el nombre de su grupo.
    fn linea(&self, y: f32) -> (usize, bool) {
        let n = (0..self.grupos.len()).take_while(|n| self.arriba_de(*n) <= y).count();
        if n > 0 && y < self.arriba_de(n - 1) + GRUPO {
            return (self.grupos[n - 1].0, true);
        }
        (((y - self.origen.y - n as f32 * GRUPO) / self.celda.y).max(0.0) as usize, false)
    }

    fn ficha_de(&self, i: usize) -> Rect {
        Rect::from_center_size(self.celda_de(i).center(), self.ficha)
    }

    fn en(&self, x: Pos2) -> Option<usize> {
        let c = (x.x - self.origen.x) / self.celda.x;
        let (f, nombre) = self.linea(x.y);
        if c < 0.0 || x.y < self.origen.y || c >= self.columnas as f32 || nombre {
            return None;
        }
        let i = f * self.columnas + c as usize;
        (i < self.n && self.ficha_de(i).contains(x)).then_some(i)
    }

    fn en_recuadro(&self, r: Rect) -> impl Iterator<Item = usize> {
        let (a, b) = (self.linea(r.top()).0 * self.columnas, (self.linea(r.bottom()).0 + 1) * self.columnas);
        (a.min(self.n)..b.min(self.n)).filter(move |i| self.ficha_de(*i).intersects(r))
    }
}

/// Dónde acaban el nombre, el tipo, el tamaño y la fecha. Si no cabe algo, mide cero.
pub fn columnas(r: Rect) -> [f32; 4] {
    let fin = r.right() - 14.0;
    let fecha = if r.width() > 440.0 { 178.0 } else { 0.0 };
    let tipo = if r.width() > 640.0 { 150.0 } else { 0.0 };
    let tam = fin - fecha;
    [tam - 86.0 - tipo, tam - 86.0, tam, fin]
}

fn descripcion_de(e: &Entrada) -> String {
    if e.carpeta { t("Carpeta", "Folder").into() } else { descripcion(&e.tipo, &e.nombre) }
}

fn rueda(e: &Event) -> f32 {
    match e {
        Event::MouseWheel { delta, .. } => delta.y,
        _ => 0.0,
    }
}

pub fn repintar(ctx: &Context) -> impl Fn() + Send + Sync + 'static {
    let ctx = ctx.clone();
    move || ctx.request_repaint()
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &Context, i: &mut egui::RawInput) {
        if let Some(s) = self.texto_pegado.take() {
            i.events.push(Event::Paste(s));
        }
        if std::mem::take(&mut self.soltar) {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            i.events.push(Event::PointerButton { pos: pos2(-9.0, -9.0), button, pressed: false, modifiers });
            i.events.push(Event::PointerGone);
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        self.vigia.tema.panel.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let foco = ctx.input(|i| i.focused);
        if foco && !self.con_foco {
            self.vigia.mirar();
            self.lugares = lugares::lugares();
            // Pudo cambiarse en otra ventana.
            self.ajustes.fondo = Ajustes::leer().fondo;
        }
        self.con_foco = foco;
        self.estilo(&ctx);
        if self.cambio.swap(false, Relaxed) {
            let avisar = repintar(&ctx);
            self.p().pedir(avisar);
        }
        self.atender_discos(&ctx);
        while let Ok(a) = self.avisos.1.try_recv() {
            self.avisar(a);
        }
        self.dibujos.empezar(&ctx);
        self.atender(&ctx);
        let (orden, ocultas) = (self.orden(), self.ajustes.ocultas);
        self.p().recoger(orden, ocultas);
        self.teclas(&ctx);
        let titulo = format!("{} — Filles", self.p().nombre());
        if titulo != self.titulo {
            ctx.send_viewport_cmd(ViewportCommand::Title(titulo.clone()));
            self.titulo = titulo;
        }
        let zona = ui.max_rect();
        ui.painter().rect_filled(zona, 0.0, self.vigia.tema.panel);
        self.medir_pestanas(&ctx);
        let (lateral, dentro) = self.repartir(&ctx, zona);
        let mut hacer: Vec<Accion> = self.archivos(ui, dentro, self.alto_cabeza()).into_iter().collect();
        if let Some(r) = lateral {
            hacer.extend(ui.scope(|ui| self.lateral(ui, r)).inner);
        }
        hacer.extend(self.cabeza(ui, dentro));
        self.elegido(ui, dentro);
        self.avances(ui, dentro);
        hacer.extend(ui.scope(|ui| self.en_la_papelera(ui, dentro)).inner);
        hacer.extend(ui.scope(|ui| self.avisado(ui, dentro)).inner);
        self.resolver(&ctx);
        self.al_soltar(ui, dentro);
        hacer.extend(self.vistazo(&ctx, frame, zona));
        hacer.extend(self.menu(&ctx, zona));
        self.cuadros(&ctx, zona);
        self.ecos.dibujar(&ctx, &["menú", "cuadro", "cuadro del nombre"]);
        hacer.into_iter().for_each(|a| self.hacer(&ctx, a));
        self.dibujos.acabar();
        // Lo que se copie de un campo, también al portapapeles del sistema.
        if let Some(a) = &self.arrastre {
            ctx.output_mut(|o| {
                for c in &mut o.commands {
                    if let OutputCommand::CopyText(s) = c
                        && s != MARCA
                    {
                        a.copiar_texto(std::mem::replace(s, MARCA.into()));
                    }
                }
            });
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.parar();
        self.vistazo.iter_mut().for_each(Vistazo::soltar);
        self.arrastre = None;
        let guardados = Ajustes::leer();
        self.ajustes.fondo = guardados.fondo;
        if self.ajustes != guardados {
            self.ajustes.guardar();
        }
        // Por si se cerró antes de que hubiera otro.
        fondo::dejar();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn rejilla() -> Rejilla {
        let (celda, ficha, origen) = (vec2(100.0, 120.0), vec2(92.0, 112.0), pos2(10.0, 60.0));
        Rejilla { n: 10, columnas: 4, celda, ficha, origen, grupos: Arc::default() }
    }

    #[test]
    fn se_sabe_que_hay_bajo_el_raton() {
        let g = rejilla();
        assert_eq!(g.en(pos2(60.0, 100.0)), Some(0));
        assert_eq!(g.en(pos2(360.0, 200.0)), Some(7));
        // Entre dos, después del último, encima y a la derecha no hay nada.
        for x in [pos2(110.0, 100.0), pos2(260.0, 340.0), pos2(60.0, 20.0), pos2(420.0, 100.0)] {
            assert_eq!(g.en(x), None);
        }
        assert_eq!(g.alto(), 60.0 + 3.0 * 120.0);
    }

    #[test]
    fn los_nombres_de_los_grupos_ocupan_sitio() {
        let grupos = [(0, "a".to_owned()), (2, "b".to_owned()), (3, "c".to_owned())].into();
        let (celda, ficha, origen) = (vec2(500.0, 30.0), vec2(500.0, 28.0), pos2(10.0, 60.0));
        let g = Rejilla { n: 6, columnas: 1, celda, ficha, origen, grupos };
        assert_eq!(g.alto(), 60.0 + 6.0 * 30.0 + 3.0 * GRUPO);
        for i in 0..6 {
            let r = g.celda_de(i);
            assert_eq!((g.en(r.center()), g.linea(r.top() + 1.0)), (Some(i), (i, false)));
        }
        // Encima de un nombre no hay nada, y no se monta con las filas.
        for (n, primero) in [(0, 0), (1, 2), (2, 3)] {
            let y = g.arriba_de(n);
            assert_eq!((g.en(pos2(50.0, y + 5.0)), g.linea(y + 5.0)), (None, (primero, true)));
            assert_eq!(y + GRUPO, g.celda_de(primero).top());
        }
        let r = Rect::from_min_max(pos2(20.0, g.arriba_de(1) + 2.0), pos2(30.0, g.arriba_de(2) + 2.0));
        assert_eq!(g.en_recuadro(r).collect::<Vec<_>>(), [2]);
        assert_eq!((g.linea(0.0), g.linea(9000.0).0 > 6), ((0, false), true));
    }

    #[test]
    fn el_recuadro_elige_lo_que_toca() {
        let g = rejilla();
        let r = Rect::from_min_max(pos2(150.0, 100.0), pos2(250.0, 200.0));
        assert_eq!(g.en_recuadro(r).collect::<Vec<_>>(), [1, 2, 5, 6]);
        assert_eq!(g.en_recuadro(r.translate(vec2(0.0, 900.0))).count(), 0);
    }

    #[test]
    fn las_columnas_se_quitan_si_no_caben() {
        let de = |w: f32| columnas(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 30.0)));
        let [nombre, tipo, tam, fecha] = de(900.0);
        assert!(nombre < tipo && tipo < tam && tam < fecha);
        let [nombre, tipo, tam, fecha] = de(400.0);
        assert!(nombre > 200.0 && nombre == tipo && tam == fecha);
    }
}
