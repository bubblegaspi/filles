//! Lo que rodea a los archivos: la barra de la izquierda, la cabecera, los menús y los avisos.

use crate::ajustes::{FILAS, TAMANOS};
use crate::animar::{aparecer, deslizar, llegado, mezcla, suave};
use crate::app::{Accion, App, columnas};
use crate::comprimidos::se_extrae;
use crate::iconos::{Icono, dibujar};
use crate::idioma::t;
use crate::leer::Por;
use crate::lugares::{Lugar, casa, cercano, papelera};
use crate::ordenes::en_papelera;
use crate::texto::{acortado, peso};
use eframe::egui::{
    Align2, Area, Color32, Context, CursorIcon, FontId, Frame, Id, Key, Order, Painter, Pos2, Rect, RectAlign,
    Response, Sense, Shape, Stroke, TextEdit, Tooltip, Ui, Vec2, pos2, text::LayoutJob, text::TextWrapping, vec2,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LATERAL: f32 = 204.0;
/// La de solo iconos, para cuando la ventana es estrecha.
const ESTRECHA: f32 = 56.0;
const MARGEN: f32 = 8.0;
/// Los de la barra de la izquierda.
const ICONO: f32 = 22.0;
/// El hueco entre el borde de la cabecera y lo que tiene dentro.
const DENTRO: f32 = 7.0;
const FILA: f32 = 30.0;
const LADO: f32 = 30.0;
const PESTANAS: f32 = 28.0;
const TITULOS: f32 = 29.0;
const REDONDEO: f32 = 12.0;
const ESPERA: Duration = Duration::from_millis(600);
/// Con menos, las letras no se leen sobre las miniaturas.
const TINTE: f32 = 0.74;

#[derive(Clone, Copy, PartialEq)]
enum Cual {
    Archivos,
    Opciones,
    /// Algo de la barra de la izquierda.
    Lugar,
}

pub struct Menu {
    en: Pos2,
    cual: Cual,
    lugar: Option<Lugar>,
    /// Hay algo que vaciar en la papelera.
    llena: bool,
    /// El clic que lo abrió no debe cerrarlo.
    nuevo: bool,
}

impl Menu {
    pub fn archivos(en: Pos2) -> Self {
        Self { en, cual: Cual::Archivos, lugar: None, llena: false, nuevo: true }
    }

    pub fn opciones(en: Pos2) -> Self {
        Self { en, cual: Cual::Opciones, lugar: None, llena: false, nuevo: true }
    }

    fn lugar(en: Pos2, l: Lugar, llena: bool) -> Self {
        Self { en, cual: Cual::Lugar, lugar: Some(l), llena, nuevo: true }
    }
}

enum Linea {
    Raya,
    Titulo(&'static str),
    /// Texto, su atajo, si está marcado y qué hace.
    Boton(&'static str, &'static str, bool, Accion),
    Tamano,
}

impl Linea {
    fn alto(&self) -> f32 {
        match self {
            Self::Raya => 11.0,
            Self::Titulo(_) => 24.0,
            Self::Boton(..) => 31.0,
            Self::Tamano => 36.0,
        }
    }
}

pub fn recortado(
    p: &Painter,
    texto: impl Into<String>,
    letra: f32,
    color: Color32,
    ancho: f32,
) -> Arc<eframe::egui::Galley> {
    let mut j = LayoutJob::simple_singleline(texto.into(), FontId::proportional(letra), color);
    j.wrap = TextWrapping::truncate_at_width(ancho.max(8.0));
    p.layout_job(j)
}

/// Un nombre en una línea; si no cabe, sin lo de en medio.
pub fn corto(p: &Painter, nombre: &str, letra: f32, ancho: f32) -> String {
    let cabe = |s: &str| {
        let g = p.layout_no_wrap(s.to_owned(), FontId::proportional(letra), Color32::WHITE);
        g.size().x <= ancho
    };
    let nuevo = if cabe(nombre) { None } else { acortado(nombre, cabe) };
    nuevo.unwrap_or_else(|| nombre.to_owned())
}

/// Lo pone a la izquierda de `x`, centrado en `y`.
pub fn poner(p: &Painter, g: Arc<eframe::egui::Galley>, x: f32, y: f32) {
    let alto = g.size().y;
    p.galley(pos2(x, y - alto / 2.0), g, Color32::WHITE);
}

impl App {
    pub fn estilo(&self, ctx: &Context) {
        let tema = self.vigia.tema;
        ctx.global_style_mut(|s| {
            let v = &mut s.visuals;
            v.override_text_color = Some(tema.texto);
            (v.window_fill, v.window_stroke) = (Color32::TRANSPARENT, Stroke::NONE);
            v.popup_shadow = Default::default();
            v.selection.bg_fill = tema.acento.gamma_multiply(0.35);
            v.selection.stroke.color = tema.texto;
            v.text_cursor.stroke.color = tema.acento;
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                w.fg_stroke.color = tema.texto;
            }
            s.interaction.tooltip_delay = 0.5;
        });
    }

    /// El cristal de todo lo que va encima de los archivos.
    pub fn caja(&self, p: &Painter, r: Rect) -> Shape {
        let tema = self.vigia.tema;
        self.cristal.caja(r, REDONDEO, tema.barra.gamma_multiply(TINTE), tema.texto.gamma_multiply(0.1), p.opacity())
    }

    pub fn globo(&self, ui: &mut Ui, texto: &str) {
        ui.set_opacity(aparecer(ui.ctx(), Id::unique("globo").with(texto)));
        let debajo = ui.painter().add(Shape::Noop);
        let r = ui.label(texto).rect.expand2(ui.spacing().menu_margin.sum() / 2.0);
        ui.set_clip_rect(ui.clip_rect().expand(20.0));
        ui.painter().set(debajo, self.caja(ui.painter(), r));
    }

    /// Un globo a la derecha de algo de la barra, que no tape lo de debajo.
    fn al_lado(&self, resp: &Response, texto: &str) {
        let mut globo = Tooltip::for_enabled(resp);
        globo.popup = globo.popup.align(RectAlign::RIGHT).gap(6.0);
        globo.show(|ui| self.globo(ui, texto));
    }

    /// La barra de la izquierda, si cabe, y lo que queda. Al ponerla o quitarla, se desliza.
    pub fn repartir(&self, ctx: &Context, zona: Rect) -> (Option<Rect>, Rect) {
        let mide = match zona.width() {
            w if !self.ajustes.barra || w < 380.0 => 0.0,
            w if w < 720.0 => ESTRECHA,
            _ => LATERAL,
        };
        let mide = deslizar(ctx, Id::unique("lateral"), mide).round();
        let (a, b) = zona.split_left_right_at_x(zona.left() + mide);
        ((mide > 0.0).then_some(a), b)
    }

    /// Cuánto se ve de la fila de las pestañas, de 0 a 1.
    pub fn medir_pestanas(&mut self, ctx: &Context) {
        self.ver_pestanas = suave(ctx, Id::unique("pestañas"), self.pestanas.len() > 1);
    }

    pub fn alto_cabeza(&self) -> f32 {
        let pestanas = (PESTANAS + DENTRO) * self.ver_pestanas;
        let titulos = if self.ajustes.lista { TITULOS } else { DENTRO };
        MARGEN + DENTRO + FILA + pestanas + titulos
    }

    /// Un fondo al pasar por encima, y la mano.
    pub fn resaltar(&self, ui: &Ui, resp: &Response, r: Rect) {
        let encima = suave(ui.ctx(), resp.id, resp.hovered());
        let pulsado = suave(ui.ctx(), resp.id.with("pulsado"), resp.is_pointer_button_down_on());
        if encima > 0.0 {
            let fuerza = (0.08 + 0.08 * pulsado) * encima;
            ui.painter().rect_filled(r, 8.0, self.vigia.tema.texto.gamma_multiply(fuerza));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }

    pub fn boton(&self, ui: &Ui, r: Rect, icono: Icono, ayuda: &str, vale: bool) -> bool {
        let tema = self.vigia.tema;
        let resp = ui.interact(r, ui.scope_id().with(ayuda), if vale { Sense::click() } else { Sense::hover() });
        if vale {
            self.resaltar(ui, &resp, r);
        }
        let fuerza = 0.3 + 0.7 * suave(ui.ctx(), resp.id.with("vale"), vale);
        dibujar(ui.painter(), icono, r.center(), tema.texto.gamma_multiply(fuerza));
        let pulsado = resp.clicked();
        resp.on_hover_ui(|ui| self.globo(ui, ayuda));
        pulsado
    }

    pub fn lateral(&mut self, ui: &mut Ui, zona: Rect) -> Option<Accion> {
        let tema = self.vigia.tema;
        ui.set_clip_rect(zona);
        // Se encoge hasta dejar solo los iconos, y lo que queda sale por la izquierda.
        let zona = zona.with_min_x(zona.right() - zona.width().max(ESTRECHA));
        let ancha = (zona.width() - ESTRECHA) / (LATERAL - ESTRECHA);
        let p = ui.painter().clone();
        p.rect_filled(zona, 0.0, tema.barra);
        ui.interact(zona, ui.scope_id().with("lateral"), Sense::click());
        self.obras.destinos.push((zona, None));
        let mut hacer = None;
        let mut y = zona.top() + MARGEN + 2.0;
        let aqui = self.p().ruta.clone();
        // Dentro de una de estas carpetas, se marca ella, más suave.
        let cual = cercano(self.lugares.iter().flatten().map(|l| l.ruta.as_path()), &aqui);
        let (mut va, marca) = (0, p.add(Shape::Noop));
        let lado = (ICONO * ui.ctx().pixels_per_point()).round();
        for (n, grupo) in self.lugares.clone().iter().enumerate() {
            if n > 0 {
                p.hline(
                    zona.left() + 18.0..=zona.right() - 18.0,
                    y + 6.0,
                    Stroke::new(1.0, tema.texto.gamma_multiply(0.1)),
                );
                y += 13.0;
            }
            for l in grupo {
                let alto = if l.cabe.is_some() { 42.0 } else { 33.0 };
                let r = Rect::from_min_size(pos2(zona.left() + 8.0, y), vec2(zona.width() - 16.0, alto));
                y += alto + 1.0;
                let sin_montar = l.disco.as_ref().is_some_and(|d| d.montado.is_none());
                let ocupado = self.discos.ocupados.contains(&l.ruta);
                self.obras.destinos.push((r, (!sin_montar).then(|| l.ruta.clone())));
                let resp = ui.interact(r, ui.scope_id().with(&l.ruta), Sense::click());
                if cual == Some(va) {
                    let de = |que: &str, a: f32| deslizar(ui.ctx(), Id::unique("marca lateral").with(que), a);
                    let (arriba, alto) = (zona.top() + de("y", r.top() - zona.top()), de("alto", r.height()));
                    let r = Rect::from_min_size(pos2(r.left(), arriba), vec2(r.width(), alto));
                    let color = tema.acento.gamma_multiply(de("fuerza", if l.ruta == aqui { 0.2 } else { 0.09 }));
                    p.set(marca, eframe::egui::epaint::RectShape::filled(r, 8.0, color));
                }
                va += 1;
                self.resaltar(ui, &resp, r);
                if resp.secondary_clicked()
                    && let Some(x) = resp.interact_pointer_pos()
                {
                    let llena = l.ruta == papelera() && self.hay_tirado();
                    self.menu = Some(Menu::lugar(x, l.clone(), llena));
                }
                let sube = if l.cabe.is_some() { 4.0 * (1.0 - ancha) } else { 0.0 };
                let c = pos2(r.left() + 20.0, r.center().y - sube);
                // Un disco sin montar está ahí, pero apagado.
                let ver = 1.0 - 0.5 * suave(ui.ctx(), resp.id.with("apagado"), sin_montar);
                match self.dibujos.pedir(l.icono.clone(), lado as usize) {
                    (Some(d), _) => {
                        let ppp = ui.ctx().pixels_per_point();
                        let min = ((c - Vec2::splat(ICONO / 2.0)).to_vec2() * ppp).round() / ppp;
                        let donde = Rect::from_min_size(min.to_pos2(), Vec2::splat(lado / ppp));
                        p.image(
                            d.textura.id(),
                            donde,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            Color32::WHITE.gamma_multiply(ver * llegado(ui.ctx(), d.desde)),
                        );
                    }
                    // El tema no lo tiene.
                    (None, true) => dibujar(&p, Icono::Carpeta, c, tema.tenue),
                    (None, false) => {}
                }
                let montado = l.disco.as_ref().filter(|d| d.aparato.is_some() && d.montado.is_some());
                let color = mezcla(tema.tenue, tema.texto, ver * 2.0 - 1.0);
                let nombre = match ocupado {
                    true if sin_montar => t("Montando…", "Mounting…"),
                    true => t("Quitando…", "Removing…"),
                    false => &l.nombre,
                };
                let hueco = if montado.is_some() { 74.0 } else { 48.0 };
                let medio = r.center().y - if l.cabe.is_some() { 5.0 } else { 0.0 };
                if ancha > 0.0 {
                    let color = color.gamma_multiply(ancha);
                    poner(&p, recortado(&p, nombre, 13.5, color, LATERAL - 16.0 - hueco), r.left() + 40.0, medio);
                }
                if let Some((libre, cabe)) = l.cabe {
                    let entre = |estrecha: f32, a: f32| estrecha + (a - estrecha) * ancha;
                    let fin = r.right() - entre(7.0, if montado.is_some() { 36.0 } else { 12.0 });
                    let desde = pos2(r.left() + entre(7.0, 40.0), medio + entre(15.0, 12.0));
                    let pista = Rect::from_min_max(desde, pos2(fin, desde.y + entre(3.0, 4.0)));
                    let lleno = 1.0 - libre as f32 / cabe as f32;
                    let ancho = deslizar(ui.ctx(), resp.id.with("lleno"), lleno).clamp(0.0, 1.0) * pista.width();
                    let color = if lleno > 0.9 { Color32::from_rgb(235, 98, 92) } else { tema.acento };
                    p.rect_filled(pista, 2.0, tema.texto.gamma_multiply(0.14));
                    p.rect_filled(pista.with_max_x(pista.left() + ancho.max(4.0)), 2.0, color.gamma_multiply(0.85));
                    let texto = match crate::idioma::espanol() {
                        true => format!("{} libres de {}", peso(libre), peso(cabe)),
                        false => format!("{} free of {}", peso(libre), peso(cabe)),
                    };
                    let texto = if ancha < 1.0 { format!("{nombre}: {texto}") } else { texto };
                    self.al_lado(&resp, &texto);
                } else if ancha < 1.0 {
                    self.al_lado(&resp, nombre);
                }
                if let Some(d) = montado.filter(|_| !ocupado && ancha == 1.0) {
                    let rb = Rect::from_center_size(pos2(r.right() - 17.0, r.center().y), Vec2::splat(25.0));
                    let ayuda =
                        if d.usb { t("Quitar sin peligro", "Safely remove") } else { t("Desmontar", "Unmount") };
                    if ui.push_id(&l.ruta, |ui| self.boton(ui, rb, Icono::Expulsar, ayuda, true)).inner {
                        hacer = Some(Accion::Quitar(d.clone()));
                        continue;
                    }
                }
                if let Some(d) = l.disco.as_ref().filter(|_| sin_montar) {
                    if (resp.clicked() || resp.middle_clicked()) && !ocupado {
                        hacer = Some(Accion::Montar(d.clone()));
                    }
                } else if resp.middle_clicked() || resp.clicked() && ui.input(|i| i.modifiers.command) {
                    hacer = Some(Accion::EnPestana(l.ruta.clone()));
                } else if resp.clicked() {
                    hacer = Some(Accion::Ir(l.ruta.clone()));
                }
            }
        }
        let n = self.p().vista.len();
        let que = if n == 1 { t("elemento", "item") } else { t("elementos", "items") };
        let libre = self.libre.map(|l| format!("{} {}", peso(l), t("libres", "free")));
        let mut abajo = zona.bottom() - 18.0;
        for texto in [libre, Some(format!("{n} {que}"))].into_iter().flatten() {
            if abajo - 12.0 > y && ancha > 0.0 {
                poner(
                    &p,
                    recortado(&p, texto, 12.0, tema.tenue.gamma_multiply(ancha), LATERAL - 32.0),
                    zona.left() + 18.0,
                    abajo,
                );
            }
            abajo -= 18.0;
        }
        hacer
    }

    pub fn cabeza(&mut self, ui: &mut Ui, zona: Rect) -> Option<Accion> {
        let alto = self.alto_cabeza() - MARGEN;
        let r = Rect::from_min_size(zona.min + Vec2::splat(MARGEN), vec2(zona.width() - 2.0 * MARGEN, alto));
        ui.interact(r, ui.scope_id().with("cabeza"), Sense::click_and_drag());
        self.obras.destinos.push((r, None));
        ui.painter().add(self.caja(ui.painter(), r));
        // El mismo hueco por los cuatro lados, y entre una fila y otra.
        let y = r.top() + DENTRO + FILA / 2.0;
        let sitio = |x: f32| Rect::from_center_size(pos2(x, y), Vec2::splat(LADO));
        let mut hacer = None;
        let (atras, adelante) = (self.p().puede(false), self.p().puede(true));
        let arriba = self.p().ruta.parent().is_some();
        let mut x = r.left() + DENTRO + LADO / 2.0;
        for (icono, ayuda, vale, a) in [
            (Icono::Atras, t("Atrás (Alt+←)", "Back (Alt+←)"), atras, Accion::Volver(false)),
            (Icono::Adelante, t("Adelante (Alt+→)", "Forward (Alt+→)"), adelante, Accion::Volver(true)),
            (Icono::Arriba, t("Subir una carpeta (Alt+↑)", "Up one folder (Alt+↑)"), arriba, Accion::Subir),
        ] {
            if self.boton(ui, sitio(x), icono, ayuda, vale) {
                hacer = Some(a);
            }
            x += LADO;
        }
        let campo_x = x - LADO / 2.0 + DENTRO;
        x = r.right() - DENTRO - LADO / 2.0;
        let lista = self.ajustes.lista;
        let vista = match lista {
            true => (Icono::Cuadricula, t("Ver en cuadrícula (Ctrl+2)", "Show as a grid (Ctrl+2)")),
            false => (Icono::Lista, t("Ver en lista (Ctrl+1)", "Show as a list (Ctrl+1)")),
        };
        let aqui = self.p().ruta.clone();
        for (icono, ayuda, a) in [
            (
                Icono::Menu,
                t("Opciones", "Options"),
                Accion::Opciones(pos2(r.right(), r.top() + FILA + 2.0 * DENTRO + 4.0)),
            ),
            (Icono::Mas, t("Pestaña nueva (Ctrl+T)", "New tab (Ctrl+T)"), Accion::EnPestana(aqui)),
            (vista.0, vista.1, Accion::Vista(!lista)),
            (Icono::Buscar, t("Buscar (o escribe sin más)", "Search (or just type)"), Accion::Buscar),
        ] {
            if self.boton(ui, sitio(x), icono, ayuda, true) {
                hacer = Some(a);
            }
            x -= LADO;
        }
        let campo = Rect::from_min_max(pos2(campo_x, y - FILA / 2.0), pos2(x + LADO / 2.0 - DENTRO, y + FILA / 2.0));
        hacer = hacer.or(self.campo(ui, campo));
        let mut y = r.top() + DENTRO + FILA;
        if self.ver_pestanas > 0.0 {
            let fila = Rect::from_min_size(pos2(r.left(), y + DENTRO), vec2(r.width(), PESTANAS));
            let fila = fila.shrink2(vec2(DENTRO, 0.0));
            let hasta = y + (DENTRO + PESTANAS) * self.ver_pestanas;
            let ver = self.ver_pestanas;
            let suyo = ui.scope(|ui| {
                ui.set_clip_rect(fila.with_max_y(hasta.min(fila.bottom())));
                ui.set_opacity(ver);
                self.pestanas(ui, fila)
            });
            hacer = hacer.or(suyo.inner);
            y = hasta;
        }
        if lista {
            // Las mismas columnas que las filas, que empiezan un poco más a la derecha que la cabecera.
            let fila = Rect::from_min_max(pos2(zona.left() + 10.0, y), pos2(zona.right() - 10.0, y + TITULOS));
            hacer = hacer.or(self.titulos(ui, fila));
        }
        hacer
    }

    /// Dónde se está, o donde se escribe una ruta o una búsqueda.
    fn campo(&mut self, ui: &mut Ui, r: Rect) -> Option<Accion> {
        let tema = self.vigia.tema;
        let ctx = ui.ctx().clone();
        let p = ui.painter().with_clip_rect(r);
        let escribe = suave(&ctx, Id::unique("campo"), self.escribiendo.is_some() || self.p().busqueda.is_some());
        p.rect_filled(r, 8.0, tema.texto.gamma_multiply(0.06 + 0.04 * escribe));
        let id = Id::unique(("campo", self.campo));
        let dentro = Rect::from_min_max(r.min + vec2(12.0, 6.0), r.max - vec2(10.0, 4.0));
        if let Some(mut texto) = self.escribiendo.clone() {
            let completar =
                ctx.memory(|m| m.has_focus(id)) && ctx.input_mut(|i| i.consume_key(Default::default(), Key::Tab));
            if completar && let Some(c) = completada(&texto) {
                texto = c;
                self.campo += 1;
            }
            let id = Id::unique(("campo", self.campo));
            let resp = ui.put(dentro, editor(&mut texto, id));
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            let hecho = resp.lost_focus();
            let ruta = expandida(&texto);
            self.escribiendo = (!hecho).then_some(texto);
            if hecho && ctx.input(|i| i.key_pressed(Key::Enter)) {
                return Some(Accion::Ir(ruta));
            }
            return None;
        }
        if let Some(antes) = self.p().busqueda.clone() {
            let mut texto = antes.clone();
            dibujar(&p, Icono::Buscar, pos2(r.left() + r.height() / 2.0, r.center().y), tema.tenue);
            let dentro = dentro.with_min_x(r.left() + 32.0).with_max_x(r.right() - 32.0);
            let resp = ui.put(dentro, editor(&mut texto, id));
            // Las flechas mueven lo elegido, así que el campo nunca deja de estar activo.
            resp.request_focus();
            if texto.is_empty() {
                let g = recortado(
                    &p,
                    t("Buscar aquí y en las subcarpetas", "Search here and in subfolders"),
                    13.5,
                    tema.tenue,
                    dentro.width(),
                );
                poner(&p, g, dentro.left(), r.center().y);
            }
            let x = Rect::from_center_size(pos2(r.right() - r.height() / 2.0, r.center().y), Vec2::splat(24.0));
            if self.boton(ui, x, Icono::Cerrar, t("Dejar de buscar (Esc)", "Stop searching (Esc)"), true) {
                self.buscar(&ctx, None);
            } else if texto != antes {
                self.buscar(&ctx, Some(texto));
            }
            return None;
        }
        // En el hueco que sobra, un clic deja escribir.
        let fondo = ui.interact(r, ui.scope_id().with("hueco"), Sense::click());
        if fondo.hovered() {
            ctx.set_cursor_icon(CursorIcon::Text);
        }
        let mut hacer = fondo.clicked().then_some(Accion::EscribirRuta);
        let ruta = self.p().ruta.clone();
        let en_disco =
            self.lugares.iter().flatten().filter_map(|l| Some((l.disco.as_ref()?.montado.as_deref()?, &l.nombre)));
        let en_disco = en_disco.filter(|d| ruta.starts_with(d.0)).max_by_key(|d| d.0.as_os_str().len());
        let trozos = trozos(&ruta, en_disco);
        let galeras: Vec<_> = trozos
            .iter()
            .enumerate()
            .map(|(i, (n, _))| {
                let color = if i + 1 == trozos.len() { tema.texto } else { tema.tenue };
                recortado(&p, n, 13.5, color, 220.0)
            })
            .collect();
        // Los que caben, contando desde el último.
        let ancho = |i: usize| if i == 0 { r.height() - 6.0 } else { galeras[i].size().x + 12.0 };
        let mut desde = trozos.len() - 1;
        let mut suma = ancho(desde);
        while desde > 0 && suma + ancho(desde - 1) + 14.0 < r.width() - 16.0 {
            desde -= 1;
            suma += ancho(desde) + 14.0;
        }
        let mut x = r.left() + 3.0;
        for i in desde..trozos.len() {
            let rt = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(ancho(i), r.height() - 6.0));
            self.obras.destinos.push((rt, Some(trozos[i].1.clone())));
            let resp = ui.interact(rt, ui.scope_id().with(("trozo", i)), Sense::click());
            self.resaltar(ui, &resp, rt);
            if i == 0 {
                let icono = if trozos[0].1 == casa() { Icono::Casa } else { Icono::Disco };
                let color = if trozos.len() == 1 { tema.texto } else { tema.tenue };
                dibujar(&p, icono, rt.center(), color);
            } else {
                poner(&p, galeras[i].clone(), rt.left() + 6.0, rt.center().y);
            }
            if resp.middle_clicked() {
                hacer = Some(Accion::EnPestana(trozos[i].1.clone()));
            } else if resp.clicked() {
                let ultimo = i + 1 == trozos.len();
                hacer = Some(if ultimo { Accion::EscribirRuta } else { Accion::Ir(trozos[i].1.clone()) });
            }
            x += ancho(i);
            if i + 1 < trozos.len() {
                let raya = FontId::proportional(13.0);
                p.text(pos2(x + 7.0, r.center().y), Align2::CENTER_CENTER, "/", raya, tema.tenue.gamma_multiply(0.6));
                x += 14.0;
            }
        }
        hacer
    }

    fn pestanas(&mut self, ui: &mut Ui, r: Rect) -> Option<Accion> {
        let tema = self.vigia.tema;
        const ENTRE: f32 = 4.0;
        let ancho = ((r.width() + ENTRE) / self.pestanas.len() as f32).min(230.0);
        let mut hacer = None;
        let encima = self.obras.encima.map(|e| e.0);
        let mut espera = None;
        let marca = ui.painter().add(Shape::Noop);
        let de = |que: Id, a: f32| deslizar(ui.ctx(), Id::unique("pestaña").with(que), a);
        // Todas miden lo mismo; al abrir o cerrar una, las demás se corren.
        let mide = de(Id::unique("ancho"), ancho);
        for (i, pes) in self.pestanas.iter().enumerate() {
            let x = r.left() + de(Id::unique(pes.id), i as f32 * ancho);
            let rp = Rect::from_min_size(pos2(x, r.top()), vec2(mide - ENTRE, r.height()));
            let resp = ui.interact(rp, ui.scope_id().with(("pestaña", pes.id)), Sense::click());
            let esta = i == self.cual;
            self.obras.destinos.push((rp, Some(pes.ruta.clone())));
            // Al pararse sobre otra con algo a cuestas, se abre.
            if !esta && encima.is_some_and(|x| rp.contains(x)) {
                let desde = self.espera.filter(|e| e.0 == i).map_or_else(Instant::now, |e| e.1);
                espera = Some((i, desde));
                if desde.elapsed() > ESPERA {
                    hacer = Some(Accion::Pestana(i));
                } else {
                    ui.ctx().request_repaint_after(ESPERA);
                }
            }
            let aqui = suave(ui.ctx(), resp.id.with("aquí"), esta);
            if esta {
                let x = r.left() + de(Id::unique("marca"), i as f32 * ancho);
                let r = Rect::from_min_size(pos2(x, rp.top()), rp.size());
                let color = tema.texto.gamma_multiply(0.12);
                ui.painter().set(marca, eframe::egui::epaint::RectShape::filled(r, 8.0, color));
            }
            self.resaltar(ui, &resp, rp);
            let color = mezcla(tema.tenue, tema.texto, aqui);
            let g = recortado(ui.painter(), pes.nombre(), 13.0, color, rp.width() - 38.0);
            poner(ui.painter(), g, rp.left() + 11.0, rp.center().y);
            let rx = Rect::from_center_size(pos2(rp.right() - 15.0, rp.center().y), Vec2::splat(22.0));
            let x = ui.interact(rx, ui.scope_id().with(("cerrar", pes.id)), Sense::click());
            let cruz = suave(ui.ctx(), x.id.with("cruz"), esta || ui.rect_contains_pointer(rp));
            if cruz > 0.0 {
                self.resaltar(ui, &x, rx);
                dibujar(ui.painter(), Icono::Cerrar, rx.center(), tema.tenue.gamma_multiply(cruz));
            }
            if x.clicked() || resp.middle_clicked() {
                hacer = Some(Accion::CerrarPestana(i));
            } else if resp.clicked() {
                hacer = Some(Accion::Pestana(i));
            }
        }
        self.espera = espera;
        hacer
    }

    fn titulos(&mut self, ui: &mut Ui, r: Rect) -> Option<Accion> {
        let tema = self.vigia.tema;
        let col = columnas(r);
        let orden = self.orden();
        let mut hacer = None;
        let nombre = r.left() + 20.0 + FILAS[self.ajustes.fila] - 8.0;
        for (texto, x0, x1, por, derecha) in [
            (t("Nombre", "Name"), nombre, col[0], Por::Nombre, false),
            (t("Tipo", "Type"), col[0] + 14.0, col[1], Por::Tipo, false),
            (t("Tamaño", "Size"), col[1] + 6.0, col[2], Por::Tam, true),
            (t("Modificado", "Modified"), col[2] + 24.0, col[3], Por::Fecha, false),
        ] {
            if x1 - x0 < 30.0 {
                continue;
            }
            let rt = Rect::from_min_max(pos2(x0 - 6.0, r.top()), pos2(x1 + 6.0, r.bottom()));
            let resp = ui.interact(rt, ui.scope_id().with(texto), Sense::click());
            let este = orden.por == por;
            let color = mezcla(tema.tenue, tema.texto, suave(ui.ctx(), resp.id, este || resp.hovered()));
            let g = recortado(ui.painter(), texto, 12.5, color, x1 - x0);
            let ancho = g.size().x;
            let x = if derecha { x1 - ancho } else { x0 };
            poner(ui.painter(), g, x, r.center().y);
            if este {
                let icono = if orden.al_reves { Icono::Abajo } else { Icono::Arriba };
                let c = pos2(if derecha { x - 10.0 } else { x + ancho + 11.0 }, r.center().y);
                dibujar(ui.painter(), icono, c, tema.tenue);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                hacer = Some(Accion::Ordenar(por));
            }
        }
        hacer
    }

    /// Abajo a la derecha: cuánto hay elegido.
    pub fn elegido(&mut self, ui: &mut Ui, zona: Rect) {
        let v = self.p().que_hay_elegido();
        let ver = suave(ui.ctx(), Id::unique("elegido"), !v.is_empty());
        // Al irse dice todavía lo último.
        match v.as_slice() {
            [] => {}
            [e] => {
                let nombre = corto(ui.painter(), &e.nombre, 12.5, (zona.width() - 60.0).min(420.0) - 90.0);
                self.que_elegido = if e.carpeta { nombre } else { format!("{nombre}  ·  {}", peso(e.tam)) };
            }
            v => {
                let bytes: u64 = v.iter().filter(|e| !e.carpeta).map(|e| e.tam).sum();
                let cuantos = format!("{} {}", v.len(), t("elegidos", "selected"));
                self.que_elegido = if bytes == 0 { cuantos } else { format!("{cuantos}  ·  {}", peso(bytes)) };
            }
        }
        if ver == 0.0 {
            return;
        }
        let tema = self.vigia.tema;
        let mut p = ui.painter().clone();
        p.set_opacity(ver);
        let g = recortado(&p, &self.que_elegido, 12.5, tema.texto, (zona.width() - 60.0).min(420.0));
        let m = g.size() + vec2(24.0, 14.0);
        let r = Rect::from_min_size(zona.max - m - vec2(14.0, 10.0), m);
        p.add(self.caja(&p, r));
        poner(&p, g, r.left() + 12.0, r.center().y);
    }

    fn lineas(&mut self, cual: Cual) -> Vec<Linea> {
        use Linea::*;
        if cual == Cual::Opciones {
            let o = self.orden();
            let por = |texto, por| Boton(texto, "", o.por == por, Accion::Ordenar(por));
            let mut v = vec![
                Titulo(t("Tamaño", "Size")),
                Tamano,
                Raya,
                Titulo(t("Ordenar por", "Sort by")),
                por(t("Nombre", "Name"), Por::Nombre),
                por(t("Fecha", "Date"), Por::Fecha),
                por(t("Tamaño", "Size"), Por::Tam),
                por(t("Tipo", "Type"), Por::Tipo),
                Boton(t("Al revés", "Reversed"), "", o.al_reves, Accion::AlReves),
                Raya,
                Boton(t("Archivos ocultos", "Hidden files"), "Ctrl+H", self.ajustes.ocultas, Accion::Ocultas),
                Boton(t("Barra lateral", "Sidebar"), "F9", self.ajustes.barra, Accion::Barra),
            ];
            if crate::fondo::se_puede() {
                let texto = t("Dejar en segundo plano", "Keep in the background");
                v.push(Boton(texto, "", self.ajustes.fondo, Accion::Fondo));
            }
            v.extend([
                Raya,
                Boton(t("Carpeta nueva", "New folder"), t("Ctrl+Mayús+N", "Ctrl+Shift+N"), false, Accion::Nueva),
                Boton(t("Deshacer", "Undo"), "Ctrl+Z", false, Accion::Deshacer),
            ]);
            return v;
        }
        if let Some(l) = self.menu.as_ref().and_then(|m| m.lugar.clone()) {
            let boton = |texto, a| Boton(texto, "", false, a);
            let mut v = vec![];
            match &l.disco {
                Some(d) if d.montado.is_none() => {
                    return vec![boton(t("Montar y abrir", "Mount and open"), Accion::Montar(d.clone()))];
                }
                _ => {
                    v.push(boton(t("Abrir", "Open"), Accion::Ir(l.ruta.clone())));
                    v.push(boton(t("Abrir en otra pestaña", "Open in a new tab"), Accion::EnPestana(l.ruta.clone())));
                }
            }
            if let Some(d) = l.disco.filter(|d| d.aparato.is_some()) {
                let texto = if d.usb { t("Quitar sin peligro", "Safely remove") } else { t("Desmontar", "Unmount") };
                v.push(boton(texto, Accion::Quitar(d)));
            }
            if self.menu.as_ref().is_some_and(|m| m.llena) {
                v.push(boton(t("Vaciar la papelera", "Empty the trash"), Accion::Vaciar));
            }
            if l.fijada {
                v.push(boton(t("Quitar de la barra", "Remove from the sidebar"), Accion::Fijar(l.ruta.clone(), false)));
            }
            v.extend([Raya, boton(t("Propiedades", "Properties"), Accion::Propiedades(vec![l.ruta]))]);
            return v;
        }
        let datos = || {
            let atajo = t("Alt+Intro", "Alt+Enter");
            Boton(t("Propiedades", "Properties"), atajo, false, Accion::Propiedades(vec![]))
        };
        let v = self.p().que_hay_elegido();
        let fijar = |r: &Path| {
            let suya = self.lugares.iter().flatten().find(|l| l.ruta == r);
            match suya.map(|l| l.fijada) {
                None => {
                    Some(Boton(t("Fijar en la barra", "Pin to the sidebar"), "", false, Accion::Fijar(r.into(), true)))
                }
                Some(true) => {
                    let texto = t("Quitar de la barra", "Remove from the sidebar");
                    Some(Boton(texto, "", false, Accion::Fijar(r.into(), false)))
                }
                // Inicio, la papelera y los discos están siempre.
                Some(false) => None,
            }
        };
        let se_fija = match v.as_slice() {
            [] => fijar(&self.pestanas[self.cual].ruta),
            [e] if e.carpeta => fijar(&e.ruta),
            _ => None,
        };
        let copiar =
            Boton(t("Copiar la ruta", "Copy path"), t("Ctrl+Mayús+C", "Ctrl+Shift+C"), false, Accion::CopiarRuta);
        let tirada = en_papelera(&self.p().ruta);
        let pegar = (!tirada && self.arrastre.as_ref().is_some_and(|a| a.hay_que_pegar()))
            .then(|| Boton(t("Pegar", "Paste"), "Ctrl+V", false, Accion::Pegar));
        if v.is_empty() {
            let mut l = vec![];
            if tirada {
                if self.hay_tirado() {
                    l.extend([Boton(t("Vaciar la papelera", "Empty the trash"), "", false, Accion::Vaciar), Raya]);
                }
            } else {
                l.push(Boton(
                    t("Carpeta nueva", "New folder"),
                    t("Ctrl+Mayús+N", "Ctrl+Shift+N"),
                    false,
                    Accion::Nueva,
                ));
                l.extend(pegar);
                l.extend(se_fija);
                l.push(Raya);
            }
            l.extend([
                Boton(t("Seleccionar todo", "Select all"), "Ctrl+A", false, Accion::Todas),
                copiar,
                Raya,
                Boton(t("Archivos ocultos", "Hidden files"), "Ctrl+H", self.ajustes.ocultas, Accion::Ocultas),
                Boton(t("Actualizar", "Reload"), "F5", false, Accion::Recargar),
                Raya,
                datos(),
            ]);
            return l;
        }
        let mut l = vec![Boton(t("Abrir", "Open"), t("Intro", "Enter"), false, Accion::Abrir(false))];
        l.push(Boton(t("Vista rápida", "Quick look"), t("Espacio", "Space"), false, Accion::Vistazo));
        if !tirada && v.iter().all(|e| !e.carpeta) {
            l.push(Boton(t("Abrir con…", "Open with…"), "", false, Accion::AbrirCon));
        }
        if v.iter().any(|e| e.carpeta) {
            l.push(Boton(
                t("Abrir en otra pestaña", "Open in a new tab"),
                t("Ctrl+Intro", "Ctrl+Enter"),
                false,
                Accion::Abrir(true),
            ));
        }
        if let ([e], true) = (v.as_slice(), self.p().busqueda.is_some())
            && let Some(d) = e.ruta.parent()
        {
            l.push(Boton(t("Ir a su carpeta", "Go to its folder"), "", false, Accion::Ir(d.to_owned())));
        }
        let supr = t("Supr", "Del");
        l.extend([
            Raya,
            Boton(t("Cortar", "Cut"), "Ctrl+X", false, Accion::Cortar),
            Boton(t("Copiar", "Copy"), "Ctrl+C", false, Accion::Copiar),
        ]);
        l.extend(pegar);
        l.extend([copiar, Raya]);
        if tirada {
            if self.p().ruta == papelera() {
                l.push(Boton(t("Devolver a su sitio", "Put back"), "", false, Accion::Restaurar));
            }
            l.push(Boton(t("Borrar para siempre", "Delete for good"), supr, false, Accion::Tirar));
        } else {
            if v.len() == 1 {
                l.push(Boton(t("Cambiar el nombre", "Rename"), "F2", false, Accion::Renombrar));
            }
            if v.iter().any(|e| se_extrae(&e.nombre)) {
                l.push(Boton(t("Extraer aquí", "Extract here"), "", false, Accion::Extraer));
            }
            l.extend(se_fija);
            l.push(Boton(t("Comprimir…", "Compress…"), "", false, Accion::Comprimir));
            l.push(Boton(t("Mandar a la papelera", "Move to the trash"), supr, false, Accion::Tirar));
        }
        l.extend([Raya, datos()]);
        l
    }

    pub fn menu(&mut self, ctx: &Context, zona: Rect) -> Option<Accion> {
        let (en, cual) = self.menu.as_ref().map(|m| (m.en, m.cual))?;
        let lineas = self.lineas(cual);
        let tema = self.vigia.tema;
        let medida = vec2(
            if cual == Cual::Opciones { 246.0 } else { 254.0 },
            12.0 + lineas.iter().map(Linea::alto).sum::<f32>(),
        );
        // El de opciones cuelga de su botón; el otro sale donde está el ratón, siempre entero dentro de la ventana.
        let x = if cual == Cual::Opciones { en.x - medida.x } else { en.x };
        let x = x.min(zona.right() - medida.x - 6.0).max(zona.left() + 6.0);
        let y = if cual != Cual::Opciones && en.y + medida.y > zona.bottom() - 6.0 { en.y - medida.y } else { en.y };
        let r = Rect::from_min_size(pos2(x, y.max(zona.top() + 6.0)), medida);
        let mut hacer = None;
        let area =
            Area::new(Id::unique("menú")).order(Order::Foreground).fixed_pos(r.min).constrain(false).fade_in(false);
        area.show(ctx, |ui| {
            ui.set_opacity(aparecer(ctx, Id::unique("menú")));
            ui.allocate_exact_size(medida, Sense::click_and_drag());
            ui.painter().add(self.caja(ui.painter(), r));
            let mut y = r.top() + 6.0;
            for l in lineas {
                let rl = Rect::from_min_size(pos2(r.left() + 6.0, y), vec2(r.width() - 12.0, l.alto()));
                y += l.alto();
                match l {
                    Linea::Raya => {
                        let raya = Stroke::new(1.0, tema.texto.gamma_multiply(0.12));
                        ui.painter().hline(rl.x_range().shrink(6.0), rl.center().y, raya);
                    }
                    Linea::Titulo(s) => {
                        let g = recortado(ui.painter(), s, 12.0, tema.tenue, rl.width());
                        poner(ui.painter(), g, rl.left() + 10.0, rl.center().y);
                    }
                    Linea::Boton(s, atajo, marcado, a) => {
                        let resp = ui.interact(rl, ui.scope_id().with(s), Sense::click());
                        self.resaltar(ui, &resp, rl);
                        poner(
                            ui.painter(),
                            recortado(ui.painter(), s, 13.5, tema.texto, rl.width()),
                            rl.left() + 10.0,
                            rl.center().y,
                        );
                        let g = recortado(ui.painter(), atajo, 12.0, tema.tenue, rl.width());
                        let hueco = if marcado { 32.0 } else { 10.0 };
                        let ancho = g.size().x;
                        poner(ui.painter(), g, rl.right() - hueco - ancho, rl.center().y);
                        if marcado {
                            dibujar(ui.painter(), Icono::Hecho, pos2(rl.right() - 17.0, rl.center().y), tema.acento);
                        }
                        if resp.clicked() {
                            hacer = Some(a);
                        }
                    }
                    Linea::Tamano => hacer = hacer.take().or(self.tamano(ui, rl)),
                }
            }
        });
        let nuevo = self.menu.as_mut().is_some_and(|m| std::mem::take(&mut m.nuevo));
        let fuera = ctx.input(|i| i.pointer.any_pressed() && !i.pointer.latest_pos().is_some_and(|p| r.contains(p)));
        // En el de opciones se suelen tocar varias cosas seguidas.
        if fuera && !nuevo || hacer.is_some() && cual != Cual::Opciones {
            self.menu = None;
        }
        hacer
    }

    /// Menos, una barra con sus pasos, y más.
    fn tamano(&self, ui: &mut Ui, r: Rect) -> Option<Accion> {
        let tema = self.vigia.tema;
        let (n, hay) = match self.ajustes.lista {
            true => (self.ajustes.fila, FILAS.len()),
            false => (self.ajustes.tam, TAMANOS.len()),
        };
        let lado = |x: f32| Rect::from_center_size(pos2(x, r.center().y), Vec2::splat(28.0));
        let mut hacer = None;
        for (x, signo, pasos, vale) in [(r.left() + 18.0, "−", -1, n > 0), (r.right() - 18.0, "+", 1, n + 1 < hay)] {
            let resp = ui.interact(lado(x), ui.scope_id().with(signo), Sense::click());
            self.resaltar(ui, &resp, lado(x));
            let color = tema.texto.gamma_multiply(if vale { 1.0 } else { 0.3 });
            ui.painter().text(lado(x).center(), Align2::CENTER_CENTER, signo, FontId::proportional(17.0), color);
            if resp.clicked() {
                hacer = Some(Accion::Acercar(pasos));
            }
        }
        let barra = Rect::from_center_size(r.center(), vec2(r.width() - 88.0, 20.0));
        let resp = ui.interact(barra, ui.scope_id().with("barra"), Sense::click_and_drag());
        let en = |i: usize| barra.left() + barra.width() * i as f32 / (hay - 1) as f32;
        let y = barra.center().y;
        ui.painter().hline(barra.x_range(), y, Stroke::new(3.0, tema.texto.gamma_multiply(0.18)));
        let bola = ui.ctx().animate_value_with_time(resp.id.with(self.ajustes.lista), en(n), 0.1);
        ui.painter().hline(barra.left()..=bola, y, Stroke::new(3.0, tema.acento));
        ui.painter().circle_filled(pos2(bola, y), 7.0, tema.acento);
        if let Some(x) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() || resp.clicked()) {
            let a = ((x.x - barra.left()) / barra.width() * (hay - 1) as f32).round().clamp(0.0, (hay - 1) as f32);
            if a as usize != n {
                hacer = Some(Accion::Acercar(a as isize - n as isize));
            }
        }
        hacer
    }
}

pub fn editor(texto: &mut String, id: Id) -> TextEdit<'_> {
    TextEdit::singleline(texto)
        .id(id)
        .frame(Frame::NONE)
        .font(FontId::proportional(13.5))
        .lock_focus(true)
        .desired_width(f32::INFINITY)
}

/// Cada carpeta del camino. La primera es la personal, si se está dentro de ella, o la raíz.
fn trozos(ruta: &Path, disco: Option<(&Path, &String)>) -> Vec<(String, PathBuf)> {
    let base = if ruta.starts_with(casa()) { casa() } else { "/".into() };
    let mut v = vec![(String::new(), base.clone())];
    let mut r = base.clone();
    // Dónde está guardada la papelera no le importa a nadie.
    if ruta.starts_with(papelera()) {
        r = papelera();
        v.push((t("Papelera", "Trash").into(), r.clone()));
    }
    // Ni en qué carpeta se montan los discos.
    if let Some((en, nombre)) = disco {
        r = en.to_owned();
        v.push((nombre.clone(), r.clone()));
    }
    let base = r.clone();
    for c in ruta.strip_prefix(&base).unwrap_or(ruta).components() {
        r.push(c);
        v.push((c.as_os_str().to_string_lossy().into_owned(), r.clone()));
    }
    v
}

fn expandida(texto: &str) -> PathBuf {
    let s = texto.trim();
    match s.strip_prefix('~') {
        Some(r) => casa().join(r.trim_start_matches('/')),
        // Se quitan las barras del final, para que no parezca otra carpeta.
        None => PathBuf::from(s).components().collect(),
    }
}

/// Con el tabulador: hasta donde coincidan todas las carpetas que empiezan así.
fn completada(texto: &str) -> Option<String> {
    let (d, inicio) = texto.rsplit_once('/')?;
    let corta = inicio.to_lowercase();
    let mut v: Vec<String> = std::fs::read_dir(expandida(&format!("{d}/")))
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().starts_with(&corta) && (inicio.starts_with('.') || !n.starts_with('.')))
        .collect();
    v.sort();
    let (a, b) = (v.first()?, v.last()?);
    if v.len() == 1 {
        return Some(format!("{d}/{a}/"));
    }
    let comun: String = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x).collect();
    (comun.chars().count() >= inicio.chars().count()).then(|| format!("{d}/{comun}"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_camino_empieza_en_casa_o_en_la_raiz() {
        let v = trozos(&casa().join("a/b"), None);
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["", "a", "b"]);
        assert_eq!((&v[0].1, &v[2].1), (&casa(), &casa().join("a/b")));
        assert_eq!(trozos(Path::new("/"), None).len(), 1);
        assert_eq!(trozos(Path::new("/usr/share"), None)[1], ("usr".into(), "/usr".into()));
        let v = trozos(Path::new("/run/media/x/pen/a"), Some((Path::new("/run/media/x/pen"), &"Mi pen".into())));
        assert_eq!(v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["", "Mi pen", "a"]);
    }

    #[test]
    fn el_tabulador_completa_hasta_donde_se_sabe() {
        let d = crate::leer::pruebas::con("completar", &["Descargas/", "Desechos/", "Musica/", "Mus.txt", ".oculta/"]);
        let c = |s: &str| completada(&format!("{}/{s}", d.display())).map(|r| r[d.as_os_str().len() + 1..].to_owned());
        assert_eq!(c("mu").unwrap(), "Musica/");
        assert_eq!(c("d").unwrap(), "Des");
        assert_eq!(c("x"), None);
        assert_eq!(c(".o").unwrap(), ".oculta/");
        std::fs::remove_dir_all(d).unwrap();
        assert_eq!(expandida("/usr/share/ "), Path::new("/usr/share"));
        assert_eq!(expandida("~/x"), casa().join("x"));
    }
}
