//! Lo que pregunta o cuenta la ventana mientras cambia archivos: los nombres, los repetidos, la papelera y el avance.

use crate::animar::{aparecer, mezcla, suave};
use crate::app::{Accion, App};
use crate::comprimidos::con_final;
use crate::iconos::{Icono, dibujar};
use crate::idioma::{espanol, t};
use crate::leer::Entrada;
use crate::lugares::papelera;
use crate::mandos::{editor, poner, recortado};
use crate::ordenes::{cuantos, entre_comillas, nombre};
use crate::papelera::hay;
use crate::tareas::{Pedido, Pregunta, Respuesta, Tarea, partir};
use crate::texto::{fecha, peso};
use eframe::egui::{
    self, Area, Color32, Context, CursorIcon, FontId, Id, Key, Order, Rect, Sense, Stroke, Ui, Vec2, pos2,
    text::LayoutJob, text_edit::TextEditState, vec2,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BOTON: f32 = 34.0;
const BORDE: f32 = 20.0;
/// Lo que dura menos no se enseña: solo distraería.
const TARDA: Duration = Duration::from_millis(300);
const SE_APAGA: Duration = Duration::from_millis(220);

/// Para qué se pide un nombre.
#[derive(Clone, PartialEq, Debug)]
pub enum Que {
    Cambiar(PathBuf),
    Carpeta,
    Comprimir(Vec<PathBuf>),
}

pub enum Cuadro {
    Nombre {
        que: Que,
        texto: String,
        /// Lo que se deja señalado al abrirlo: el nombre sin su final.
        senalar: Option<usize>,
        /// Dónde está dibujado.
        junto: Option<Rect>,
        fallo: String,
    },
    /// Con `true`, es todo lo que hay en la papelera.
    Destruir(Vec<PathBuf>, bool),
    Fallos(Vec<(PathBuf, String)>),
    Cerrar,
}

impl Cuadro {
    pub fn nombre(que: Que, texto: String, carpeta: bool) -> Self {
        let base = if carpeta { texto.as_ref() } else { partir(texto.as_ref()).0 };
        let senalar = Some(base.to_string_lossy().chars().count());
        Self::Nombre { que, texto, senalar, junto: None, fallo: String::new() }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Estilo {
    Normal,
    Principal,
    Peligro,
}

impl App {
    /// Mientras haya uno, el teclado es suyo.
    pub fn hay_cuadro(&self) -> bool {
        self.obras.cuadro.is_some() || self.tareas().any(|x| x.avance().pregunta.is_some())
    }

    /// Un cuadro en medio que tapa lo demás. `dentro` recibe el sitio que tiene.
    fn modal<R>(&self, ctx: &Context, zona: Rect, medida: Vec2, dentro: impl FnOnce(&mut Ui, Rect) -> R) -> R {
        let area = Area::new(Id::unique("cuadro")).order(Order::Foreground).fixed_pos(zona.min).constrain(false);
        let salida = area.fade_in(false).show(ctx, |ui| {
            ui.set_opacity(aparecer(ctx, Id::unique("cuadro")));
            ui.allocate_exact_size(zona.size(), Sense::click_and_drag());
            ui.painter().rect_filled(zona, 0.0, Color32::from_black_alpha(90));
            let r = Rect::from_center_size(zona.center(), medida);
            ui.painter().add(self.caja(ui.painter(), r));
            dentro(ui, r.shrink(BORDE))
        });
        salida.inner
    }

    /// Los botones de abajo, a la derecha. Devuelve el pulsado.
    fn botones(&self, ui: &Ui, r: Rect, cuales: &[(&str, Estilo)]) -> Option<usize> {
        let tema = self.vigia.tema;
        let mut x = r.right();
        let mut pulsado = None;
        for (i, (texto, estilo)) in cuales.iter().enumerate().rev() {
            let (fondo, letra) = match estilo {
                Estilo::Normal => (tema.texto.gamma_multiply(0.12), tema.texto),
                Estilo::Principal => (tema.acento, tema.en_acento),
                Estilo::Peligro => (Color32::from_rgb(200, 52, 56), Color32::WHITE),
            };
            let g = recortado(ui.painter(), *texto, 13.5, letra, r.width());
            let ancho = g.size().x + 30.0;
            let b = Rect::from_min_size(pos2(x - ancho, r.bottom() - BOTON), vec2(ancho, BOTON));
            let resp = ui.interact(b, ui.scope_id().with(("botón", i)), Sense::click());
            ui.painter().rect_filled(
                b,
                8.0,
                fondo.gamma_multiply(0.86 + 0.14 * suave(ui.ctx(), resp.id, resp.hovered())),
            );
            poner(ui.painter(), g, b.left() + 15.0, b.center().y);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                pulsado = Some(i);
            }
            x -= ancho + 8.0;
        }
        pulsado
    }

    pub fn cuadros(&mut self, ctx: &Context, zona: Rect) {
        let pregunta = self.tareas().position(|x| x.avance().pregunta.is_some());
        let cerrando = matches!(self.obras.cuadro, Some(Cuadro::Cerrar));
        if let Some(i) = pregunta.filter(|_| !cerrando) {
            self.menu = None;
            return self.repetido(ctx, zona, i);
        }
        let Some(c) = self.obras.cuadro.take() else { return };
        self.menu = None;
        let queda = match c {
            Cuadro::Nombre { .. } => self.un_nombre(ctx, zona, c),
            Cuadro::Destruir(v, todo) => self.para_siempre(ctx, zona, v, todo),
            Cuadro::Fallos(v) => self.fallos(ctx, zona, v),
            Cuadro::Cerrar => self.al_cerrar(ctx, zona),
        };
        // Lo que se haya hecho puede haber abierto otro.
        self.obras.cuadro = self.obras.cuadro.take().or(queda);
    }

    fn un_nombre(&mut self, ctx: &Context, zona: Rect, c: Cuadro) -> Option<Cuadro> {
        let Cuadro::Nombre { que, mut texto, mut senalar, junto, mut fallo } = c else { return None };
        let tema = self.vigia.tema;
        let medida = vec2(340.0, if fallo.is_empty() { 54.0 } else { 78.0 });
        // Debajo de lo que cambia, o encima si no cabe; la carpeta nueva, arriba en medio.
        let centro = junto.map_or(pos2(zona.center().x, zona.top() + 120.0), |r| r.center_bottom());
        let mut min = pos2(centro.x - medida.x / 2.0, centro.y + 6.0);
        if min.y + medida.y > zona.bottom() - 8.0 {
            min.y = junto.map_or(min.y, |r| r.top()) - medida.y - 6.0;
        }
        min.x = min.x.min(zona.right() - medida.x - 8.0).max(zona.left() + 8.0);
        let r = Rect::from_min_size(min.max(zona.min + Vec2::splat(8.0)), medida);
        let id = Id::unique("nombre nuevo");
        let aceptar = ctx.input(|i| i.key_pressed(Key::Enter));
        let mut no = ctx.input_mut(|i| i.consume_key(Default::default(), Key::Escape));
        let area = Area::new(Id::unique("cuadro del nombre")).order(Order::Foreground).fixed_pos(zona.min);
        let hecho = area.constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_opacity(aparecer(ctx, Id::unique("cuadro del nombre")));
            // Pulsar fuera es dejarlo como estaba.
            let (_, fuera) = ui.allocate_exact_size(zona.size(), Sense::click_and_drag());
            let p = ui.painter().clone();
            p.add(self.caja(&p, r));
            ui.interact(r, ui.scope_id().with("dentro"), Sense::click_and_drag());
            no |= fuera.is_pointer_button_down_on();
            let boton = match que {
                Que::Cambiar(_) => t("Cambiar", "Rename"),
                Que::Carpeta => t("Crear", "Create"),
                Que::Comprimir(_) => t("Comprimir", "Compress"),
            };
            let fila = Rect::from_min_size(r.min + Vec2::splat(10.0), vec2(r.width() - 20.0, BOTON));
            let pulsado = self.botones(ui, fila, &[(boton, Estilo::Principal)]).is_some();
            let campo = fila.with_max_x(fila.right() - recortado(&p, boton, 13.5, tema.texto, 200.0).size().x - 38.0);
            p.rect_filled(campo, 8.0, tema.texto.gamma_multiply(0.1));
            let resp = ui.put(campo.shrink2(vec2(10.0, 8.0)), editor(&mut texto, id));
            resp.request_focus();
            if let Some(n) = senalar.take() {
                let mut e = TextEditState::load(ctx, id).unwrap_or_default();
                e.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(n),
                )));
                e.store(ctx, id);
                ctx.request_repaint();
            }
            if resp.changed() {
                let aqui = &self.pestanas[self.cual].ruta;
                let a = match &que {
                    Que::Cambiar(q) => q.with_file_name(&texto),
                    Que::Carpeta => aqui.join(&texto),
                    Que::Comprimir(_) => aqui.join(con_final(&texto)),
                };
                let ocupado = !texto.is_empty() && que != Que::Cambiar(a.clone()) && hay(&a);
                fallo = if ocupado { t("Ya hay algo con ese nombre", "Something already has that name") } else { "" }
                    .into();
            }
            if !fallo.is_empty() {
                let g = recortado(&p, fallo.as_str(), 12.5, tema.texto, r.width() - 40.0);
                poner(&p, g, r.left() + 20.0, r.bottom() - 18.0);
            }
            pulsado
        });
        if no {
            return None;
        }
        if hecho.inner || aceptar {
            match self.poner_nombre(ctx, &que, &texto) {
                Ok(()) => return None,
                Err(e) => fallo = e,
            }
        }
        Some(Cuadro::Nombre { que, texto, senalar, junto, fallo })
    }

    /// Título, texto y botones. El primer botón es dejarlo (Esc); el último, hacerlo (Intro).
    fn preguntar(
        &self,
        ctx: &Context,
        zona: Rect,
        titulo: &str,
        texto: &str,
        si: (&str, Estilo),
        no: &str,
    ) -> Option<bool> {
        let tema = self.vigia.tema;
        let ancho = (zona.width() - 32.0).min(430.0);
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        // El alto depende del texto: se mide con el mismo ancho.
        let galera = |ctx: &Context, s: &str, letra, color| {
            let j = LayoutJob::simple(s.to_owned(), FontId::proportional(letra), color, ancho - 2.0 * BORDE);
            ctx.fonts_mut(|f| f.layout_job(j))
        };
        let (a, b) = (galera(ctx, titulo, 16.0, tema.texto), galera(ctx, texto, 13.5, tema.tenue));
        let alto = 2.0 * BORDE + a.size().y + 8.0 + b.size().y + 20.0 + BOTON;
        let botones: Vec<_> = [(no, Estilo::Normal), si].into_iter().filter(|x| !x.0.is_empty()).collect();
        let hay = botones.len();
        let pulsado = self.modal(ctx, zona, vec2(ancho, alto), |ui, r| {
            let y = r.top() + a.size().y + 8.0;
            ui.painter().galley(r.min, a, tema.texto);
            ui.painter().galley(pos2(r.left(), y), b, tema.tenue);
            self.botones(ui, r, &botones)
        });
        match pulsado {
            Some(i) => Some(i + 1 == hay),
            None if esc => Some(false),
            None if enter => Some(true),
            None => None,
        }
    }

    fn para_siempre(&mut self, ctx: &Context, zona: Rect, v: Vec<PathBuf>, todo: bool) -> Option<Cuadro> {
        let que = cuantos(&v);
        let titulo = match (todo, espanol()) {
            (true, true) => format!("¿Vaciar la papelera? ({que})"),
            (true, false) => format!("Empty the trash? ({que})"),
            (false, true) => format!("¿Borrar {que} para siempre?"),
            (false, false) => format!("Delete {que} for good?"),
        };
        let texto = t("Esto no se puede deshacer.", "This cannot be undone.");
        let si = if todo { t("Vaciar", "Empty") } else { t("Borrar", "Delete") };
        match self.preguntar(ctx, zona, &titulo, texto, (si, Estilo::Peligro), t("Cancelar", "Cancel")) {
            Some(true) => self.destruir(ctx, v),
            Some(false) => {}
            None => return Some(Cuadro::Destruir(v, todo)),
        }
        None
    }

    fn fallos(&mut self, ctx: &Context, zona: Rect, v: Vec<(PathBuf, String)>) -> Option<Cuadro> {
        const CABEN: usize = 8;
        let titulo = match espanol() {
            true => format!("No se pudo con {} elementos", v.len()),
            false => format!("{} items could not be done", v.len()),
        };
        let mut lineas: Vec<_> = v.iter().take(CABEN).map(|(r, por)| format!("{}: {por}", entre_comillas(r))).collect();
        if v.len() > CABEN {
            lineas.push(format!("{} {}", t("y otros", "and"), v.len() - CABEN) + t("", " more"));
        }
        let si = (t("Entendido", "Got it"), Estilo::Principal);
        let hecho = self.preguntar(ctx, zona, &titulo, &lineas.join("\n"), si, "");
        hecho.is_none().then_some(Cuadro::Fallos(v))
    }

    fn al_cerrar(&mut self, ctx: &Context, zona: Rect) -> Option<Cuadro> {
        // Mientras se decidía, acabó.
        self.tareas().next()?;
        let titulo = t("Todavía se está trabajando", "Still working");
        let texto = t(
            "Si cierras ahora se cancela. No queda nada a medias, y lo que falta por mover sigue en su sitio.",
            "Closing now cancels it. Nothing is left half done, and what was not moved yet stays where it was.",
        );
        let si = (t("Cancelar y cerrar", "Cancel and close"), Estilo::Peligro);
        match self.preguntar(ctx, zona, titulo, texto, si, t("Seguir", "Keep going")) {
            Some(true) => self.cerrar_ya(),
            Some(false) => {}
            None => return Some(Cuadro::Cerrar),
        }
        None
    }

    /// Ya hay algo con ese nombre: se ven los dos.
    fn repetido(&mut self, ctx: &Context, zona: Rect, cual: usize) {
        let Some(p) = self.tareas().nth(cual).and_then(|x| x.avance().pregunta.clone()) else { return };
        let tema = self.vigia.tema;
        let Pregunta { llega, esta, carpetas, mas } = &p;
        let donde = nombre(esta.parent().unwrap_or(Path::new("/")));
        let titulo = match espanol() {
            true => format!("Ya hay «{}» en «{donde}»", nombre(esta)),
            false => format!("“{}” is already in “{donde}”", nombre(esta)),
        };
        let nota = match carpetas {
            true => t("Al juntarlas se pregunta por cada archivo repetido.", "Merging asks about every repeated file."),
            false => t("Lo que se reemplaza va a la papelera.", "What gets replaced goes to the trash."),
        };
        let si = if *carpetas { t("Juntar", "Merge") } else { t("Reemplazar", "Replace") };
        let (dos, saltar) = (t("Quedarse con los dos", "Keep both"), t("Saltar", "Skip"));
        let botones = [
            (t("Cancelar", "Cancel"), Estilo::Normal),
            (saltar, Estilo::Normal),
            (dos, Estilo::Principal),
            (si, Estilo::Normal),
        ];
        let ancho = (zona.width() - 32.0).min(500.0);
        let alto = 2.0 * BORDE + 26.0 + 2.0 * 76.0 + 24.0 + if *mas { 30.0 } else { 0.0 } + 14.0 + BOTON;
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let quien = match carpetas {
            true => [t("La que ya está", "The one already there"), t("La que llega", "The new one")],
            false => [t("El que ya está", "The one already there"), t("El que llega", "The new one")],
        };
        let filas = [(Entrada::de(esta.clone()), quien[0]), (Entrada::de(llega.clone()), quien[1])];
        let lado = self.lado(ctx);
        let dibujos = [0, 1].map(|i: usize| self.dibujos.de(&filas[i].0, lado).0);
        // Hay discos que guardan la hora con menos detalle.
        let nueva = |a: &Entrada, b: &Entrada| {
            let hace = a.fecha.zip(b.fecha).and_then(|(a, b)| a.duration_since(b).ok());
            hace.is_some_and(|d| d > Duration::from_secs(2))
        };
        let mut para_todos = self.obras.para_todos;
        let pulsado = self.modal(ctx, zona, vec2(ancho, alto), |ui, r| {
            let pintor = ui.painter().clone();
            poner(&pintor, recortado(&pintor, titulo, 16.0, tema.texto, r.width()), r.left(), r.top() + 10.0);
            let mut y = r.top() + 32.0;
            for (i, (e, cual)) in filas.iter().enumerate() {
                let caja = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 70.0));
                pintor.rect_filled(caja, 8.0, tema.texto.gamma_multiply(0.06));
                if let Some(d) = &dibujos[i] {
                    let m = d.textura.resolution_vec2();
                    let m = m * (56.0 / m.max_elem());
                    let en = Rect::from_center_size(pos2(caja.left() + 40.0, caja.center().y), m);
                    pintor.image(
                        d.textura.id(),
                        en,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                let mut datos = vec![];
                if !e.carpeta {
                    datos.push(peso(e.tam));
                }
                datos.extend(e.fecha.map(fecha));
                if nueva(e, &filas[1 - i].0) {
                    datos.push(t("más nuevo", "newer").into());
                }
                let x = caja.left() + 82.0;
                poner(
                    &pintor,
                    recortado(&pintor, *cual, 13.5, tema.texto, caja.right() - x),
                    x,
                    caja.center().y - 10.0,
                );
                let datos = recortado(&pintor, datos.join("  ·  "), 12.5, tema.tenue, caja.right() - x);
                poner(&pintor, datos, x, caja.center().y + 11.0);
                y += 76.0;
            }
            poner(&pintor, recortado(&pintor, nota, 12.5, tema.tenue, r.width()), r.left(), y + 8.0);
            if *mas {
                let caja = Rect::from_min_size(pos2(r.left() - 4.0, y + 22.0), vec2(r.width(), 26.0));
                let texto = recortado(
                    &pintor,
                    t("Lo mismo con los demás", "Do the same with the rest"),
                    13.5,
                    tema.texto,
                    400.0,
                );
                let caja = caja.with_max_x(caja.left() + texto.size().x + 40.0);
                let resp = ui.interact(caja, ui.scope_id().with("todos"), Sense::click());
                self.resaltar(ui, &resp, caja);
                let c = Rect::from_center_size(pos2(caja.left() + 14.0, caja.center().y), Vec2::splat(17.0));
                let puesto = suave(ui.ctx(), resp.id.with("puesto"), para_todos);
                let raya = Stroke::new(1.5, mezcla(tema.tenue, tema.acento, puesto));
                pintor.rect(c, 4.0, tema.acento.gamma_multiply(puesto), raya, egui::StrokeKind::Inside);
                dibujar(&pintor, Icono::Hecho, c.center(), tema.en_acento.gamma_multiply(puesto));
                poner(&pintor, texto, caja.left() + 30.0, caja.center().y);
                para_todos ^= resp.clicked();
            }
            self.botones(ui, r, &botones)
        });
        self.obras.para_todos = para_todos;
        let pulsado = pulsado.or(esc.then_some(0)).or(enter.then_some(2));
        let Some(ta) = self.tareas().nth(cual) else { return };
        match pulsado {
            None => return,
            Some(0) => ta.cancelar(),
            Some(1) => ta.responder(Respuesta::Saltar, para_todos),
            Some(2) => ta.responder(Respuesta::LosDos, para_todos),
            Some(_) => ta.responder(Respuesta::Reemplazar, para_todos),
        }
        // Cada tarea se contesta aparte; dentro de una, lo marcado sigue marcado.
        ctx.request_repaint();
    }

    /// Abajo a la izquierda, lo que tarda: cuánto lleva, cuánto queda y cómo pararlo.
    pub fn avances(&mut self, ui: &mut Ui, zona: Rect) {
        let tema = self.vigia.tema;
        let mut y = zona.bottom() - 10.0;
        for (i, ta) in self.tareas().enumerate() {
            let a = ta.avance();
            let va = a.inicio.elapsed();
            if a.pregunta.is_some() || a.resultado.is_some() || va < TARDA {
                continue;
            }
            let texto = if ta.cancelada() { String::new() } else { detalle(&a, va) };
            let parte = parte(a.bytes, a.total, a.cosas, a.cuantas);
            drop(a);
            let r =
                Rect::from_min_size(pos2(zona.left() + 14.0, y - 66.0), vec2((zona.width() - 28.0).min(330.0), 66.0));
            y -= 74.0;
            ui.interact(r, ui.scope_id().with(("avance", i)), Sense::click_and_drag());
            let cancelar = ui.scope(|ui| {
                ui.set_opacity(aparecer(ui.ctx(), Id::unique("avance").with(ta.id)));
                let p = ui.painter().clone();
                p.add(self.caja(&p, r));
                poner(
                    &p,
                    recortado(&p, titulo(ta), 13.5, tema.texto, r.width() - 60.0),
                    r.left() + 14.0,
                    r.top() + 17.0,
                );
                poner(&p, recortado(&p, texto, 12.0, tema.tenue, r.width() - 28.0), r.left() + 14.0, r.top() + 36.0);
                let barra = r.x_range().shrink(14.0);
                p.hline(barra, r.bottom() - 13.0, Stroke::new(4.0, tema.texto.gamma_multiply(0.15)));
                let parte = ui.ctx().animate_value_with_time(Id::unique("parte").with(ta.id), parte, 0.2);
                p.hline(barra.min..=barra.min + barra.span() * parte, r.bottom() - 13.0, Stroke::new(4.0, tema.acento));
                let x = Rect::from_center_size(pos2(r.right() - 20.0, r.top() + 18.0), Vec2::splat(24.0));
                let boton = |ui: &mut Ui| self.boton(ui, x, Icono::Cerrar, t("Cancelar", "Cancel"), true);
                !ta.cancelada() && ui.push_id(ta.id, boton).inner
            });
            if cancelar.inner {
                ta.cancelar();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Dónde caería lo que se arrastra.
    pub fn al_soltar(&self, ui: &Ui, zona: Rect) {
        let (Some((r, a, _)), Some(texto)) = (&self.obras.destino, self.se_haria()) else { return };
        let tema = self.vigia.tema;
        let mut p = ui.painter().clone();
        p.set_opacity(aparecer(ui.ctx(), Id::unique("destino").with(a)));
        p.rect(
            r.shrink(1.0),
            10.0,
            tema.acento.gamma_multiply(0.12),
            Stroke::new(2.0, tema.acento),
            egui::StrokeKind::Inside,
        );
        p.set_opacity(aparecer(ui.ctx(), Id::unique("soltar")));
        let g = recortado(&p, texto, 13.5, tema.texto, zona.width() - 60.0);
        let m = g.size() + vec2(28.0, 20.0);
        let r = Rect::from_min_size(pos2(zona.center().x - m.x / 2.0, zona.bottom() - 52.0 - m.y), m);
        p.add(self.caja(&p, r));
        poner(&p, g, r.left() + 14.0, r.center().y);
    }

    /// En la papelera, lo que más se hace en ella.
    pub fn en_la_papelera(&mut self, ui: &mut Ui, zona: Rect) -> Option<Accion> {
        if self.p().ruta != papelera() || self.p().vista.is_empty() {
            return None;
        }
        ui.set_opacity(aparecer(ui.ctx(), Id::unique("papelera")));
        let algo = !self.p().elegidas.is_empty();
        let mut v = vec![(t("Vaciar la papelera", "Empty the trash"), Estilo::Normal, Accion::Vaciar)];
        if algo {
            v.insert(0, (t("Devolver a su sitio", "Put back"), Estilo::Principal, Accion::Restaurar));
        }
        let mide = |s: &str| recortado(ui.painter(), s, 13.5, Color32::WHITE, 400.0).size().x + 38.0;
        let ancho = v.iter().map(|x| mide(x.0)).sum::<f32>() + 8.0;
        let r = Rect::from_center_size(pos2(zona.center().x, zona.bottom() - 35.0), vec2(ancho, BOTON + 16.0));
        ui.interact(r, ui.scope_id().with("papelera"), Sense::click_and_drag());
        ui.painter().add(self.caja(ui.painter(), r));
        let botones: Vec<_> = v.iter().map(|x| (x.0, x.1)).collect();
        let i = ui.push_id("papelera", |ui| self.botones(ui, r.shrink(8.0), &botones)).inner?;
        Some(v.swap_remove(i).2)
    }

    /// Lo que se cuenta un momento, con la forma de volver atrás. Sube un poco al llegar y se apaga al irse.
    pub fn avisado(&mut self, ui: &mut Ui, zona: Rect) -> Option<Accion> {
        let (texto, hasta) = self.aviso.clone()?;
        let queda = hasta.saturating_duration_since(Instant::now());
        // Al arrastrar, en ese sitio va lo que se haría.
        if queda.is_zero() || self.obras.destino.is_some() {
            self.aviso = None;
            return None;
        }
        let llega = aparecer(ui.ctx(), Id::unique("aviso").with(&texto));
        ui.set_opacity(llega.min(queda.as_secs_f32() / SE_APAGA.as_secs_f32()));
        ui.ctx().request_repaint_after(queda.saturating_sub(SE_APAGA));
        let tema = self.vigia.tema;
        let p = ui.painter().clone();
        let boton = self.aviso_deshace.then(|| recortado(&p, t("Deshacer", "Undo"), 13.5, tema.acento, 200.0));
        let extra = boton.as_ref().map_or(0.0, |b| b.size().x + 28.0);
        let g = recortado(&p, texto, 13.5, tema.texto, zona.width() - 60.0 - extra);
        let m = g.size() + vec2(28.0 + extra, 20.0);
        let sube = if self.p().ruta == papelera() { 72.0 } else { 52.0 } - 10.0 * (1.0 - llega);
        let r = Rect::from_min_size(pos2(zona.center().x - m.x / 2.0, zona.bottom() - sube - m.y), m);
        ui.interact(r, ui.scope_id().with("aviso"), Sense::click_and_drag());
        p.add(self.caja(&p, r));
        poner(&p, g, r.left() + 14.0, r.center().y);
        let b = boton?;
        let rb = Rect::from_min_max(pos2(r.right() - b.size().x - 26.0, r.top() + 5.0), r.max - Vec2::splat(5.0));
        let resp = ui.interact(rb, ui.scope_id().with("deshacer"), Sense::click());
        self.resaltar(ui, &resp, rb);
        poner(&p, b.clone(), rb.center().x - b.size().x / 2.0, rb.center().y);
        let pulsado = resp.clicked() && queda > SE_APAGA;
        resp.on_hover_ui(|ui| self.globo(ui, "Ctrl+Z"));
        if pulsado {
            self.despedir();
        }
        pulsado.then_some(Accion::Deshacer)
    }

    /// Que el aviso se vaya ya, sin cortarlo de golpe.
    pub fn despedir(&mut self) {
        if let Some((_, hasta)) = &mut self.aviso {
            *hasta = (*hasta).min(Instant::now() + SE_APAGA);
        }
    }
}

fn parte(bytes: u64, total: u64, cosas: usize, cuantas: usize) -> f32 {
    let p = if total > 0 { bytes as f32 / total as f32 } else { cosas as f32 / cuantas.max(1) as f32 };
    p.clamp(0.0, 1.0)
}

fn titulo(ta: &Tarea) -> String {
    if ta.cancelada() {
        return t("Cancelando…", "Cancelling…").into();
    }
    let con = |a: &str, b: String| format!("{a} {b}");
    match &ta.pedido {
        Pedido::Llevar { de, mover: false, .. } => con(t("Copiando", "Copying"), cuantos(de)),
        Pedido::Llevar { de, .. } => con(t("Moviendo", "Moving"), cuantos(de)),
        Pedido::Tirar(v) => con(t("A la papelera:", "To the trash:"), cuantos(v)),
        Pedido::Recuperar(v) => con(t("Devolviendo", "Putting back"), cuantos(v)),
        Pedido::Destruir(v) => con(t("Borrando", "Deleting"), cuantos(v)),
        Pedido::Extraer { de, .. } => con(t("Extrayendo", "Extracting"), cuantos(de)),
        Pedido::Comprimir { a, .. } => con(t("Creando", "Creating"), entre_comillas(a)),
        Pedido::Deshacer(_) => t("Deshaciendo", "Undoing").into(),
    }
}

fn detalle(a: &crate::tareas::Avance, va: Duration) -> String {
    if a.total == 0 {
        return if a.cosas == 0 {
            t("Preparando…", "Getting ready…").into()
        } else {
            format!("{} / {}", a.cosas, a.cuantas)
        };
    }
    if a.bytes >= a.total {
        return t("Terminando de escribir en el disco…", "Finishing writing to the disk…").into();
    }
    let mut s = format!("{} {} {}", peso(a.bytes), t("de", "of"), peso(a.total));
    // Al principio la velocidad aún no dice nada.
    if va > Duration::from_secs(2) && a.bytes > 0 {
        let queda = va.as_secs_f64() * (a.total - a.bytes) as f64 / a.bytes as f64;
        s += &format!("  ·  {} {}", t("quedan", "left:"), tiempo(queda));
    }
    s
}

fn tiempo(segundos: f64) -> String {
    match segundos.ceil() as u64 {
        s @ 0..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min", s.div_ceil(60)),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lo_que_queda_se_dice_corto() {
        assert_eq!([0.2, 59.0, 61.0, 3700.0].map(tiempo), ["1 s", "59 s", "2 min", "1 h 1 min"]);
        assert_eq!(parte(5, 10, 0, 0), 0.5);
        assert_eq!(parte(0, 0, 1, 4), 0.25);
    }

    #[test]
    fn al_cambiar_un_nombre_se_senala_sin_su_final() {
        let n = |s: &str, c| match Cuadro::nombre(Que::Carpeta, s.into(), c) {
            Cuadro::Nombre { senalar, .. } => senalar.unwrap(),
            _ => 0,
        };
        assert_eq!((n("año.tar.gz", false), n("a.b", true), n(".oculto", false)), (3, 3, 7));
    }
}
