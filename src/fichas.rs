//! Dos cuadros más grandes: con qué abrir algo, y sus propiedades.

use crate::animar::suave;
use crate::app::App;
use crate::cuadros::{BORDE, BOTON, Cuadro, Estilo};
use crate::dibujos::Que;
use crate::idioma::{espanol, t};
use crate::leer::Entrada;
use crate::mandos::{corto, editor, poner, recortado};
use crate::ordenes::{cuantos, entre_comillas, nombre};
use crate::papelera::{nota_de, original};
use crate::programas::{self, Lista, Programa};
use crate::texto::{fecha, peso, plano};
use crate::tipos::descripcion;
use eframe::egui::{Color32, Context, Id, Key, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

const PROGRAMA: f32 = 38.0;
/// Cuántos programas se ven a la vez.
const CABEN: f32 = 7.0;
const DATO: f32 = 27.0;

pub struct Con {
    de: Vec<PathBuf>,
    tipo: Arc<str>,
    lista: Lista,
    busca: String,
    cual: usize,
    siempre: bool,
    /// Solo se cambia cuál lo abre, sin abrir nada.
    cambiar: bool,
    desplaz: f32,
}

/// Lo que ocupa una carpeta, contándose.
#[derive(Default)]
struct Cuenta {
    bytes: AtomicU64,
    archivos: AtomicU64,
    fin: AtomicBool,
    parar: AtomicBool,
}

pub struct Datos {
    de: Vec<PathBuf>,
    /// Si es uno solo.
    una: Option<Entrada>,
    filas: Vec<(&'static str, String)>,
    cuenta: Option<Arc<Cuenta>>,
    /// Con qué se abre, si es un archivo.
    abre: Option<Option<Programa>>,
    /// Los permisos, si son del usuario y se pueden cambiar.
    modo: Option<u32>,
    /// De un disco: lo que cabe y lo que queda.
    disco: Option<(u64, u64)>,
}

impl Drop for Datos {
    fn drop(&mut self) {
        self.cuenta.iter().for_each(|c| c.parar.store(true, Relaxed));
    }
}

fn contar(v: &[PathBuf], c: &Cuenta) {
    let mut faltan = v.to_vec();
    while let Some(r) = faltan.pop() {
        if c.parar.load(Relaxed) {
            return;
        }
        let Ok(m) = std::fs::symlink_metadata(&r) else { continue };
        if m.is_dir() {
            for e in std::fs::read_dir(&r).into_iter().flatten().flatten() {
                match e.metadata() {
                    Ok(m) if m.is_dir() => faltan.push(e.path()),
                    Ok(m) => {
                        c.bytes.fetch_add(m.len(), Relaxed);
                        c.archivos.fetch_add(1, Relaxed);
                    }
                    Err(_) => {}
                }
            }
        } else {
            c.bytes.fetch_add(m.len(), Relaxed);
            c.archivos.fetch_add(1, Relaxed);
        }
    }
    c.fin.store(true, Relaxed);
}

impl Datos {
    /// `disco`: su nombre y su formato, si lo que se mira es un disco entero.
    fn de(v: Vec<PathBuf>, disco: Option<(String, String)>) -> Self {
        let mut s = Self { de: v, una: None, filas: vec![], cuenta: None, abre: None, modo: None, disco: None };
        let sitio = |r: &Path| r.parent().map(|p| p.display().to_string()).unwrap_or_default();
        if let ([r], Some((_, formato))) = (s.de.as_slice(), disco) {
            s.disco = rustix::fs::statvfs(r).ok().map(|d| (d.f_blocks * d.f_frsize, d.f_bavail * d.f_frsize));
            s.filas.push((t("Montado en", "Mounted at"), r.display().to_string()));
            s.filas.push((t("Formato", "Format"), formato));
            return s;
        }
        let [r] = s.de.as_slice() else {
            let mismo = s.de.windows(2).all(|p| p[0].parent() == p[1].parent());
            if mismo {
                s.filas.push((t("Está en", "Location"), sitio(&s.de[0])));
            }
            s.contar();
            return s;
        };
        let e = Entrada::de(r.clone());
        let m = std::fs::symlink_metadata(r).ok();
        s.filas.push((
            t("Tipo", "Type"),
            match e.carpeta {
                true => t("Carpeta", "Folder").into(),
                false => format!("{}  ({})", descripcion(&e.tipo, &e.nombre), e.tipo),
            },
        ));
        if e.enlace
            && let Ok(a) = std::fs::read_link(r)
        {
            s.filas.push((t("Enlace a", "Link to"), a.display().to_string()));
        }
        match nota_de(r).and_then(|n| original(&n)) {
            Some(era) => s.filas.push((t("Estaba en", "It was in"), sitio(&era))),
            None => s.filas.push((t("Está en", "Location"), sitio(r))),
        }
        if e.tipo.starts_with("image/")
            && let Ok(i) = image::ImageReader::open(r).and_then(|i| i.with_guessed_format())
            && let Ok((w, h)) = i.into_dimensions()
        {
            s.filas.push((t("Medidas", "Dimensions"), format!("{w} × {h}")));
        }
        if let Some(f) = e.fecha {
            s.filas.push((t("Modificado", "Modified"), fecha(f)));
        }
        if let Some(f) = m.as_ref().and_then(|m| m.created().ok()) {
            s.filas.push((t("Creado", "Created"), fecha(f)));
        }
        let suyo = |m: &std::fs::Metadata| m.is_file() && m.uid() == rustix::process::getuid().as_raw();
        s.modo = m.filter(suyo).map(|m| m.permissions().mode() & 0o7777);
        if !e.carpeta {
            let l = programas::para(&e.tipo);
            s.abre = Some(l.todos.into_iter().next().filter(|_| l.hay_puesto));
        }
        s.una = Some(e);
        s.contar();
        s
    }

    fn contar(&mut self) {
        let c = Arc::new(Cuenta::default());
        let (suya, v) = (c.clone(), self.de.clone());
        std::thread::spawn(move || contar(&v, &suya));
        self.cuenta = Some(c);
    }

    fn tamano(&self, ctx: &Context) -> Option<String> {
        let c = self.cuenta.as_ref()?;
        let (acabo, bytes, n) = (c.fin.load(Relaxed), c.bytes.load(Relaxed), c.archivos.load(Relaxed));
        if !acabo {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        let mut s = peso(bytes);
        if self.una.as_ref().is_none_or(|e| e.carpeta) {
            let que = if n == 1 { t("archivo", "file") } else { t("archivos", "files") };
            s += &format!("  ·  {n} {que}");
        }
        Some(if acabo { s } else { s + "…" })
    }
}

impl App {
    /// Una casilla con su texto. Devuelve si se pulsó.
    pub fn casilla(&self, ui: &Ui, en: Pos2, texto: &str, puesta: bool) -> bool {
        use eframe::egui::StrokeKind;
        let (tema, p) = (self.vigia.tema, ui.painter());
        let g = recortado(p, texto, 13.5, tema.texto, 380.0);
        let r = Rect::from_min_size(en, vec2(g.size().x + 40.0, 26.0));
        let resp = ui.interact(r, ui.scope_id().with(("casilla", texto)), Sense::click());
        self.resaltar(ui, &resp, r);
        let c = Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), Vec2::splat(17.0));
        let ver = suave(ui.ctx(), resp.id.with("puesta"), puesta);
        let raya = Stroke::new(1.5, crate::animar::mezcla(tema.tenue, tema.acento, ver));
        p.rect(c, 4.0, tema.acento.gamma_multiply(ver), raya, StrokeKind::Inside);
        crate::iconos::dibujar(p, crate::iconos::Icono::Hecho, c.center(), tema.en_acento.gamma_multiply(ver));
        poner(p, g, r.left() + 30.0, r.center().y);
        resp.clicked()
    }

    pub fn una_clave(&mut self, ctx: &Context, zona: Rect, c: Cuadro) -> Option<Cuadro> {
        let Cuadro::Clave { de, a, mut texto, mut mala, mut ver } = c else { return None };
        let tema = self.vigia.tema;
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let titulo = match (de.len(), espanol()) {
            (1, true) => format!("{} tiene contraseña", entre_comillas(&de[0])),
            (1, false) => format!("{} has a password", entre_comillas(&de[0])),
            (n, true) => format!("{n} comprimidos tienen contraseña"),
            (n, false) => format!("{n} archives have a password"),
        };
        let alto = 2.0 * BORDE + 32.0 + BOTON + 40.0 + 14.0 + BOTON;
        let pulsado = self.modal(ctx, zona, vec2((zona.width() - 32.0).min(400.0), alto), |ui, r| {
            let p = ui.painter().clone();
            poner(&p, recortado(&p, titulo, 16.0, tema.texto, r.width()), r.left(), r.top() + 10.0);
            let campo = Rect::from_min_size(pos2(r.left(), r.top() + 32.0), vec2(r.width(), BOTON));
            p.rect_filled(campo, 8.0, tema.texto.gamma_multiply(0.1));
            if texto.is_empty() {
                let pista = if mala { t("Esa no es", "That is not it") } else { t("Contraseña", "Password") };
                poner(&p, recortado(&p, pista, 13.5, tema.tenue, 300.0), campo.left() + 10.0, campo.center().y);
            }
            let id = Id::unique("contraseña");
            let resp = ui.put(campo.shrink2(vec2(10.0, 8.0)), editor(&mut texto, id).password(!ver));
            resp.request_focus();
            mala &= !resp.changed();
            ver ^= self.casilla(ui, pos2(r.left() - 4.0, campo.bottom() + 8.0), t("Mostrarla", "Show it"), ver);
            self.botones(
                ui,
                r,
                &[(t("Cancelar", "Cancel"), Estilo::Normal), (t("Extraer", "Extract"), Estilo::Principal)],
            )
        });
        if esc || pulsado == Some(0) {
            return None;
        }
        if (enter || pulsado == Some(1)) && !texto.is_empty() {
            self.extraer_con(ctx, de, a, texto);
            return None;
        }
        Some(Cuadro::Clave { de, a, texto, mala, ver })
    }

    pub fn pedir_con(&mut self, ctx: &Context) {
        let v = self.p().que_hay_elegido();
        let archivos: Vec<_> = v.iter().filter(|e| !e.carpeta).collect();
        let Some(tipo) = archivos.first().map(|e| e.tipo.clone()) else { return };
        let de = archivos.iter().map(|e| e.ruta.clone()).collect();
        self.preparar_con(ctx, de, tipo, false);
    }

    fn preparar_con(&mut self, ctx: &Context, de: Vec<PathBuf>, tipo: Arc<str>, cambiar: bool) {
        let lista = programas::para(&tipo);
        let (busca, cual, siempre) = (String::new(), 0, cambiar);
        self.obras.cuadro =
            Some(Cuadro::Con(Box::new(Con { de, tipo, lista, busca, cual, siempre, cambiar, desplaz: 0.0 })));
        ctx.request_repaint();
    }

    pub fn abrir_con(&mut self, ctx: &Context, zona: Rect, mut c: Box<Con>) -> Option<Cuadro> {
        let tema = self.vigia.tema;
        let busca = plano(&c.busca);
        let ven: Vec<_> =
            (0..c.lista.todos.len()).filter(|i| plano(&c.lista.todos[*i].nombre).contains(&busca)).collect();
        let (mut enter, esc, pasos) = ctx.input_mut(|i| {
            let mut tecla = |k| i.consume_key(Default::default(), k);
            (tecla(Key::Enter), tecla(Key::Escape), tecla(Key::ArrowDown) as isize - tecla(Key::ArrowUp) as isize)
        });
        let fijo = 2.0 * BORDE + 32.0 + BOTON + 10.0 + 10.0 + if c.cambiar { 0.0 } else { 32.0 } + 8.0 + BOTON;
        let alto = (CABEN * PROGRAMA).min(zona.height() - 32.0 - fijo).max(PROGRAMA);
        if pasos != 0 && !ven.is_empty() {
            c.cual = c.cual.saturating_add_signed(pasos).min(ven.len() - 1);
            let y = c.cual as f32 * PROGRAMA;
            c.desplaz = c.desplaz.clamp((y + PROGRAMA - alto).max(0.0), y);
        }
        let titulo = match (c.cambiar, espanol()) {
            (true, true) => format!("Abrir siempre «{}» con…", descripcion(&c.tipo, &nombre(&c.de[0]))),
            (true, false) => format!("Always open “{}” with…", descripcion(&c.tipo, &nombre(&c.de[0]))),
            (false, true) => format!("Abrir {} con…", cuantos(&c.de)),
            (false, false) => format!("Open {} with…", cuantos(&c.de)),
        };
        let si = if c.cambiar { t("Usar este", "Use this one") } else { t("Abrir", "Open") };
        let (id, lado) = (Id::unique("buscar programa"), (24.0 * ctx.pixels_per_point()).round() as usize);
        let medida = vec2((zona.width() - 32.0).min(430.0), fijo + alto);
        let dibujos: Vec<_> = ven
            .iter()
            .skip((c.desplaz / PROGRAMA) as usize)
            .take(CABEN as usize + 2)
            .map(|i| (*i, self.dibujos.pedir(Que::Programa(c.lista.todos[*i].icono.as_str().into()), lado)))
            .collect();
        let pulsado = self.modal(ctx, zona, medida, |ui, r| {
            let p = ui.painter().clone();
            poner(&p, recortado(&p, titulo, 16.0, tema.texto, r.width()), r.left(), r.top() + 10.0);
            let campo = Rect::from_min_size(pos2(r.left(), r.top() + 32.0), vec2(r.width(), BOTON));
            p.rect_filled(campo, 8.0, tema.texto.gamma_multiply(0.1));
            if c.busca.is_empty() {
                let g = recortado(&p, t("Buscar un programa", "Search for a program"), 13.5, tema.tenue, campo.width());
                poner(&p, g, campo.left() + 10.0, campo.center().y);
            }
            let resp = ui.put(campo.shrink2(vec2(10.0, 8.0)), editor(&mut c.busca, id));
            resp.request_focus();
            if resp.changed() {
                (c.cual, c.desplaz) = (0, 0.0);
                ui.ctx().request_repaint();
            }
            let caja = Rect::from_min_size(campo.left_bottom() + vec2(0.0, 10.0), vec2(r.width(), alto));
            let mut hijo = ui.new_child(UiBuilder::new().max_rect(caja));
            hijo.spacing_mut().item_spacing = Vec2::ZERO;
            let zona_lista = ScrollArea::vertical().auto_shrink(false).vertical_scroll_offset(c.desplaz);
            let salida = zona_lista.show_rows(&mut hijo, PROGRAMA, ven.len(), |ui, cuales| {
                for n in cuales {
                    let Some(i) = ven.get(n).copied() else { continue };
                    let a = &c.lista.todos[i];
                    let (_, resp) = ui.allocate_exact_size(vec2(caja.width(), PROGRAMA), Sense::click());
                    let rf = resp.rect.shrink2(vec2(0.0, 1.0));
                    let este = suave(ui.ctx(), Id::unique("programa").with(&a.id), n == c.cual);
                    ui.painter().rect_filled(rf, 8.0, tema.acento.gamma_multiply(0.22 * este));
                    self.resaltar(ui, &resp, rf);
                    if let Some((_, (Some(d), _))) = dibujos.iter().find(|x| x.0 == i) {
                        let en = Rect::from_center_size(pos2(rf.left() + 22.0, rf.center().y), Vec2::splat(24.0));
                        ui.painter().image(
                            d.textura.id(),
                            en,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    let nota = match i {
                        0 if c.lista.hay_puesto => t("el de siempre", "default"),
                        i if i < c.lista.sirven => t("recomendado", "recommended"),
                        _ => "",
                    };
                    let nota = recortado(ui.painter(), nota, 12.0, tema.tenue, 120.0);
                    let hueco = rf.width() - 44.0 - 28.0 - nota.size().x;
                    let g = recortado(ui.painter(), &a.nombre, 13.5, tema.texto, hueco);
                    poner(ui.painter(), g, rf.left() + 44.0, rf.center().y);
                    let x = rf.right() - 14.0 - nota.size().x;
                    poner(ui.painter(), nota, x, rf.center().y);
                    if resp.clicked() {
                        c.cual = n;
                    }
                    enter |= resp.double_clicked();
                }
            });
            c.desplaz = salida.state.clamped_offset().y;
            if ven.is_empty() {
                let g = recortado(
                    &p,
                    t("No hay ninguno con ese nombre", "None with that name"),
                    13.5,
                    tema.tenue,
                    r.width(),
                );
                poner(&p, g, caja.left() + 10.0, caja.top() + PROGRAMA / 2.0);
            }
            if !c.cambiar {
                let texto = match espanol() {
                    true => format!("Usarlo siempre para «{}»", descripcion(&c.tipo, &nombre(&c.de[0]))),
                    false => format!("Always use it for “{}”", descripcion(&c.tipo, &nombre(&c.de[0]))),
                };
                let en = pos2(r.left() - 4.0, caja.bottom() + 8.0);
                c.siempre ^= self.casilla(ui, en, &texto, c.siempre);
            }
            self.botones(ui, r, &[(t("Cancelar", "Cancel"), Estilo::Normal), (si, Estilo::Principal)])
        });
        if esc || pulsado == Some(0) {
            return None;
        }
        if enter || pulsado == Some(1) {
            let a = ven.get(c.cual).map(|i| c.lista.todos[*i].clone())?;
            if c.siempre {
                self.usar_siempre(ctx, &c.tipo, &a);
            }
            if !c.cambiar {
                self.lanzar_con(ctx, &a, c.de);
            }
            return None;
        }
        Some(Cuadro::Con(c))
    }

    pub fn propiedades(&mut self, v: Vec<PathBuf>) {
        let mut v = v;
        if v.is_empty() {
            v = self.p().que_hay_elegido().iter().map(|e| e.ruta.clone()).collect();
        }
        if v.is_empty() {
            v.push(self.p().ruta.clone());
        }
        let disco = match v.as_slice() {
            [r] if r == Path::new("/") => Some((t("Sistema", "System").into(), formato_de_la_raiz())),
            [r] => self
                .lugares
                .iter()
                .flatten()
                .filter_map(|l| l.disco.as_ref())
                .find_map(|d| (d.montado.as_ref() == Some(r)).then(|| (d.nombre.clone(), d.formato.clone()))),
            _ => None,
        };
        self.obras.cuadro = Some(Cuadro::Datos(Box::new(Datos::de(v, disco))));
    }

    pub fn datos(&mut self, ctx: &Context, zona: Rect, mut d: Box<Datos>) -> Option<Cuadro> {
        let tema = self.vigia.tema;
        let cerrar = ctx.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape));
        let mut filas = d.filas.clone();
        // El tamaño va detrás de lo que es, que es lo que más se busca.
        if let Some(s) = d.tamano(ctx) {
            filas.insert(d.una.is_some() as usize, (t("Tamaño", "Size"), s));
        }
        let casillas = if d.modo.is_some() { 34.0 } else { 0.0 };
        let disco = if d.disco.is_some() { 48.0 } else { 0.0 };
        let abre = if d.abre.is_some() { DATO + 6.0 } else { 0.0 };
        let alto = 2.0 * BORDE + 58.0 + DATO * filas.len() as f32 + abre + casillas + disco + 14.0 + BOTON;
        let lado = (44.0 * ctx.pixels_per_point()).round() as usize;
        let dibujo = match &d.una {
            Some(e) => self.dibujos.de(e, lado).0,
            None if d.disco.is_some() => self.dibujos.pedir(Que::icono(&["drive-harddisk"], false), lado).0,
            None => self.dibujos.pedir(Que::icono(&["folder", "text-x-generic"], false), lado).0,
        };
        let titulo = match (d.de.as_slice(), &d.disco) {
            ([r], Some(_)) if r == Path::new("/") => t("Sistema", "System").into(),
            ([r], _) => nombre(r),
            (v, _) => cuantos(v),
        };
        let (mut cambiar, mut modo) = (false, d.modo);
        let medida = vec2((zona.width() - 32.0).min(460.0), alto);
        let pulsado = self.modal(ctx, zona, medida, |ui, r| {
            let p = ui.painter().clone();
            if let Some(i) = dibujo {
                let m = i.textura.resolution_vec2();
                let en = Rect::from_center_size(r.min + Vec2::splat(22.0), m * (44.0 / m.max_elem()));
                p.image(i.textura.id(), en, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            let largo = |ui: &Ui, texto: &str, letra, x: f32, y: f32| {
                let cabe = corto(&p, texto, letra, r.right() - x);
                let g = recortado(&p, &cabe, letra, tema.texto, r.right() - x);
                if g.elided || cabe != texto {
                    let resp = ui.interact(
                        Rect::from_min_size(pos2(x, y - 12.0), vec2(r.right() - x, 24.0)),
                        ui.scope_id().with((texto, y as i32)),
                        Sense::hover(),
                    );
                    resp.on_hover_ui(|ui| self.globo(ui, texto));
                }
                poner(&p, g, x, y);
            };
            largo(ui, &titulo, 16.0, r.left() + 58.0, r.top() + 22.0);
            let (mut y, x) = (r.top() + 58.0 + DATO / 2.0, r.left() + 112.0);
            for (que, valor) in &filas {
                poner(&p, recortado(&p, *que, 13.0, tema.tenue, 104.0), r.left(), y);
                largo(ui, valor, 13.5, x, y);
                y += DATO;
            }
            if let Some((cabe, queda)) = d.disco {
                let usado = cabe.saturating_sub(queda);
                let barra = r.x_range();
                p.hline(barra, y + 2.0, Stroke::new(6.0, tema.texto.gamma_multiply(0.15)));
                let parte = usado as f32 / cabe.max(1) as f32;
                p.hline(barra.min..=barra.min + barra.span() * parte, y + 2.0, Stroke::new(6.0, tema.acento));
                let texto = match espanol() {
                    true => format!("{} usados de {}  ·  {} libres", peso(usado), peso(cabe), peso(queda)),
                    false => format!("{} used of {}  ·  {} free", peso(usado), peso(cabe), peso(queda)),
                };
                poner(&p, recortado(&p, texto, 13.0, tema.tenue, r.width()), r.left(), y + 24.0);
            }
            if let Some(a) = &d.abre {
                poner(&p, recortado(&p, t("Se abre con", "Opens with"), 13.0, tema.tenue, 104.0), r.left(), y + 2.0);
                let n = a.as_ref().map_or(t("Ninguno", "None"), |a| a.nombre.as_str());
                let g = recortado(&p, n, 13.5, tema.texto, r.right() - x - 90.0);
                let fin = x + g.size().x;
                poner(&p, g, x, y + 2.0);
                let g = recortado(&p, t("Cambiar", "Change"), 13.5, tema.acento, 90.0);
                let rb = Rect::from_min_size(pos2(fin + 8.0, y - 11.0), vec2(g.size().x + 16.0, 26.0));
                let resp = ui.interact(rb, ui.scope_id().with("cambiar"), Sense::click());
                p.rect_filled(rb, 8.0, tema.texto.gamma_multiply(0.1));
                self.resaltar(ui, &resp, rb);
                poner(&p, g, rb.left() + 8.0, y + 2.0);
                cambiar = resp.clicked();
                y += DATO + 6.0;
            }
            if let Some(m) = &mut modo {
                let en = pos2(r.left() - 4.0, y - 8.0);
                if self.casilla(ui, en, t("Solo lectura", "Read-only"), *m & 0o200 == 0) {
                    *m = if *m & 0o200 == 0 { *m | 0o200 } else { *m & !0o222 };
                }
                let texto = t("Se puede ejecutar como programa", "Can be run as a program");
                if self.casilla(ui, en + vec2(136.0, 0.0), texto, *m & 0o100 != 0) {
                    // A quien lo puede leer.
                    *m = if *m & 0o100 == 0 { *m | 0o100 | (*m & 0o044) >> 2 } else { *m & !0o111 };
                }
            }
            self.botones(ui, r, &[(t("Cerrar", "Close"), Estilo::Principal)])
        });
        if let Some(m) = modo.filter(|_| modo != d.modo) {
            d.modo = self.poner_permisos(&d.de[0], m).or(d.modo);
        }
        if cambiar && let Some(e) = &d.una {
            self.preparar_con(ctx, d.de.clone(), e.tipo.clone(), true);
            return None;
        }
        (!cerrar && pulsado.is_none()).then_some(Cuadro::Datos(d))
    }

    /// Los permisos que quedan de verdad: hay discos que no los guardan.
    fn poner_permisos(&mut self, r: &Path, modo: u32) -> Option<u32> {
        let queda = || std::fs::symlink_metadata(r).ok().map(|m| m.permissions().mode() & 0o7777);
        let antes = queda()?;
        let hecho = std::fs::set_permissions(r, std::fs::Permissions::from_mode(modo));
        let ahora = queda()?;
        if hecho.is_err() || ahora == antes {
            let no = t("ese disco no guarda permisos", "that disk does not store permissions");
            self.avisar(format!("{}: {no}", entre_comillas(r)));
        } else {
            self.apuntar_permisos(r.to_owned(), antes);
        }
        Some(ahora)
    }
}

fn formato_de_la_raiz() -> String {
    let m = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let suyo = m.lines().rfind(|l| l.split(' ').nth(1) == Some("/")).and_then(|l| l.split(' ').nth(2));
    suyo.unwrap_or_default().to_owned()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_cuenta_lo_de_dentro_sin_seguir_enlaces() {
        let d = crate::leer::pruebas::con("contar", &["a/x", "a/b/y"]);
        std::fs::write(d.join("a/x"), "12345").unwrap();
        std::os::unix::fs::symlink("/usr", d.join("a/enlace")).unwrap();
        let c = Cuenta::default();
        contar(&[d.join("a")], &c);
        let propio = std::fs::metadata(d.join("a/b/y")).unwrap().len() + 4;
        assert_eq!((c.archivos.load(Relaxed), c.bytes.load(Relaxed)), (3, 5 + propio));
        assert!(c.fin.load(Relaxed));
        std::fs::remove_dir_all(d).unwrap();
    }
}
