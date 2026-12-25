//! Lo que cambia archivos, visto desde la ventana: qué se copia, dónde se suelta, qué se está haciendo y cómo se
//! deshace. El trabajo en sí está en `tareas.rs`.

use crate::app::{App, repintar};
use crate::arrastre::{Suceso, Traido};
use crate::comprimidos::{con_final, se_extrae};
use crate::cuadros::{Cuadro, Que};
use crate::idioma::{espanol, t};
use crate::lugares;
use crate::papelera::{Papelera, hay, nota_de, renombrar};
use crate::tareas::{Hecho, Paso, Pedido, Resultado, Tarea, motivo, nombre_libre, partir};
use eframe::egui::{Context, Modifiers, Pos2, Rect, ViewportCommand};
use std::collections::HashSet;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Modo {
    Copiar,
    Mover,
    Tirar,
    /// Hasta que se suelte no se sabe de qué disco viene.
    NoSeSabe,
}

/// Lo que se resalta, a qué carpeta va y cómo.
pub type Destino = (Rect, PathBuf, Modo);

/// A qué lista va lo que haga una tarea para deshacerlo.
#[derive(Clone, Copy, PartialEq)]
enum Va {
    Nueva,
    Deshace,
    Rehace,
}

pub struct Obras {
    papelera: Papelera,
    tareas: Vec<(Tarea, Va)>,
    historia: Vec<Hecho>,
    rehacer: Vec<Hecho>,
    /// Lo que se cortó y aún no se ha pegado.
    pub cortadas: HashSet<PathBuf>,
    /// Lo que se arrastra desde aquí.
    llevando: Option<Vec<PathBuf>>,
    /// Por dónde pasa lo que se arrastra, y si quien lo trae deja moverlo.
    pub encima: Option<(Pos2, bool)>,
    deja_mover: bool,
    /// Dónde se puede soltar en este cuadro. Lo último está encima; `None` tapa lo de debajo.
    pub destinos: Vec<(Rect, Option<PathBuf>)>,
    pub destino: Option<Destino>,
    /// Al soltar vale lo que se veía en ese momento, aunque lo que se lleva tarde en llegar.
    fijo: Option<(Option<Destino>, Modifiers)>,
    soltado: Option<Traido>,
    pub cuadro: Option<Cuadro>,
    /// En la pregunta de los repetidos: lo mismo con los demás.
    pub para_todos: bool,
    cerrar: bool,
}

impl Obras {
    pub fn preparar_papelera(&self) {
        // Si no se puede, ya se dirá al entrar.
        _ = self.papelera.preparar();
    }
}

impl Default for Obras {
    fn default() -> Self {
        Self {
            papelera: Papelera::del_usuario(),
            tareas: vec![],
            historia: vec![],
            rehacer: vec![],
            cortadas: HashSet::new(),
            llevando: None,
            encima: None,
            deja_mover: false,
            destinos: vec![],
            destino: None,
            fijo: None,
            soltado: None,
            cuadro: None,
            para_todos: false,
            cerrar: false,
        }
    }
}

/// Dentro de una papelera, también las de otros discos.
pub fn en_papelera(ruta: &Path) -> bool {
    ruta.starts_with(lugares::papelera())
        || ruta.components().any(|c| c.as_os_str().to_string_lossy().starts_with(".Trash"))
}

pub fn nombre(ruta: &Path) -> String {
    if ruta == lugares::casa() {
        return t("Inicio", "Home").into();
    }
    if ruta == lugares::papelera() {
        return t("Papelera", "Trash").into();
    }
    ruta.file_name().unwrap_or(ruta.as_os_str()).to_string_lossy().into_owned()
}

pub fn entre_comillas(ruta: &Path) -> String {
    let n = nombre(ruta);
    if espanol() { format!("«{n}»") } else { format!("“{n}”") }
}

/// «foto.jpg», o 3 elementos.
pub fn cuantos(v: &[PathBuf]) -> String {
    match v {
        [una] => entre_comillas(una),
        v => format!("{} {}", v.len(), t("elementos", "items")),
    }
}

fn disco(ruta: &Path) -> Option<u64> {
    std::fs::symlink_metadata(ruta).ok().map(|m| m.dev())
}

/// Lo normal: mover en el mismo disco y copiar a otro. Con Ctrl siempre se copia, y con Mayús se mueve.
fn modo(rutas: &[PathBuf], a: &Path, deja_mover: bool, ctrl: bool, mayus: bool) -> Modo {
    let mismo =
        || rutas.first().is_some_and(|r| disco(r).is_some() && disco(r) == std::fs::metadata(a).ok().map(|m| m.dev()));
    match deja_mover && !ctrl && (mayus || mismo()) {
        true => Modo::Mover,
        false => Modo::Copiar,
    }
}

/// Si tiene sentido soltar ahí lo que se lleva.
fn cabe(rutas: &[PathBuf], a: &Path, modo: Modo) -> bool {
    let dentro_de_si = rutas.iter().any(|r| a.starts_with(r));
    let ya_esta = modo != Modo::Copiar && rutas.iter().all(|r| r.parent() == Some(a));
    !dentro_de_si && !ya_esta
}

/// Por qué no vale un nombre.
fn mal_nombre(n: &str) -> Option<&'static str> {
    match n {
        "" => Some(""),
        "." | ".." => Some(t("Ese nombre no vale", "That name is not valid")),
        n if n.contains('/') => Some(t("No puede llevar «/»", "It cannot contain “/”")),
        n if n.len() > 255 => Some(t("Es demasiado largo", "It is too long")),
        _ => None,
    }
}

impl App {
    fn empezar(&mut self, ctx: &Context, p: Pedido, va: Va) {
        let ta = Tarea::nueva(p, self.obras.papelera.clone(), repintar(ctx));
        self.obras.tareas.push((ta, va));
        // Lo que tarde se enseña, aunque no avise de nada.
        ctx.request_repaint_after(Duration::from_millis(350));
    }

    pub fn tareas(&self) -> impl Iterator<Item = &Tarea> {
        self.obras.tareas.iter().map(|x| &x.0)
    }

    fn elegidas(&mut self) -> Vec<PathBuf> {
        self.p().que_hay_elegido().iter().map(|e| e.ruta.clone()).collect()
    }

    pub fn copiar(&mut self, cortar: bool) {
        let v = self.elegidas();
        let Some(a) = self.arrastre.as_ref().filter(|_| !v.is_empty()) else { return };
        a.copiar(&v, cortar);
        let texto = match cortar {
            true => format!("{} {}", cuantos(&v), t("para mover: pégalo donde quieras", "to move: paste it anywhere")),
            false => format!("{} {}", cuantos(&v), t("en el portapapeles", "copied")),
        };
        self.obras.cortadas = if cortar { v.into_iter().collect() } else { HashSet::new() };
        self.avisar(texto);
    }

    pub fn pegar(&mut self) {
        if en_papelera(&self.p().ruta.clone()) {
            return self.avisar(t("En la papelera no se pega nada", "Nothing can be pasted in the trash"));
        }
        self.despedir();
        if let Some(a) = &self.arrastre {
            a.pegar();
        }
    }

    pub fn tirar(&mut self, ctx: &Context) {
        let v = self.elegidas();
        if v.is_empty() {
            return;
        }
        if en_papelera(&v[0]) {
            self.obras.cuadro = Some(Cuadro::Destruir(v, false));
        } else {
            self.empezar(ctx, Pedido::Tirar(v), Va::Nueva);
        }
    }

    pub fn restaurar(&mut self, ctx: &Context) {
        let v: Vec<_> = self.elegidas().into_iter().filter(|r| nota_de(r).is_some()).collect();
        if !v.is_empty() {
            self.empezar(ctx, Pedido::Recuperar(v), Va::Nueva);
        }
    }

    pub fn hay_tirado(&self) -> bool {
        !self.obras.papelera.todo().is_empty()
    }

    pub fn vaciar(&mut self) {
        let v = self.obras.papelera.todo();
        if !v.is_empty() {
            self.obras.cuadro = Some(Cuadro::Destruir(v, true));
        }
    }

    pub fn destruir(&mut self, ctx: &Context, v: Vec<PathBuf>) {
        self.empezar(ctx, Pedido::Destruir(v), Va::Nueva);
    }

    pub fn deshacer(&mut self, ctx: &Context, rehacer: bool) {
        // De una en una: la segunda puede depender de la primera.
        if self.obras.tareas.iter().any(|x| x.1 != Va::Nueva) {
            return;
        }
        let (de, va) = match rehacer {
            false => (&mut self.obras.historia, Va::Deshace),
            true => (&mut self.obras.rehacer, Va::Rehace),
        };
        match de.pop() {
            Some(h) => self.empezar(ctx, Pedido::Deshacer(h), va),
            None if rehacer => self.avisar(t("No hay nada que rehacer", "Nothing to redo")),
            None => self.avisar(t("No hay nada que deshacer", "Nothing to undo")),
        }
    }

    pub fn pedir_nombre(&mut self, nueva: bool) {
        if en_papelera(&self.p().ruta.clone()) {
            return self.avisar(t("En la papelera no se puede", "Not in the trash"));
        }
        if nueva {
            let aqui = self.p().ruta.join(t("Carpeta nueva", "New folder"));
            return self.obras.cuadro = Some(Cuadro::nombre(Que::Carpeta, nombre(&nombre_libre(&aqui)), false));
        }
        match self.p().que_hay_elegido().as_slice() {
            [] => {}
            [e] => {
                self.obras.cuadro = Some(Cuadro::nombre(Que::Cambiar(e.ruta.clone()), e.nombre.clone(), e.carpeta));
                self.p().seguir_foco = true;
            }
            _ => self.avisar(t("Elige solo uno para cambiarle el nombre", "Select only one to rename it")),
        }
    }

    /// Saca los comprimidos elegidos al lado de donde están.
    pub fn extraer(&mut self, ctx: &Context) {
        let v = self.elegidas().into_iter().filter(|r| se_extrae(&nombre(r)));
        // En una búsqueda pueden ser de sitios distintos.
        let mut por_carpeta: Vec<(PathBuf, Vec<PathBuf>)> = vec![];
        for r in v {
            let a = r.parent().unwrap_or(Path::new("/")).to_owned();
            match por_carpeta.iter_mut().find(|x| x.0 == a) {
                Some(x) => x.1.push(r),
                None => por_carpeta.push((a, vec![r])),
            }
        }
        for (a, de) in por_carpeta {
            if en_papelera(&a) {
                self.avisar(t("Sácalo antes de la papelera", "Take it out of the trash first"));
            } else {
                self.empezar(ctx, Pedido::Extraer { de, a, clave: None }, Va::Nueva);
            }
        }
    }

    pub fn extraer_con(&mut self, ctx: &Context, de: Vec<PathBuf>, a: PathBuf, clave: String) {
        self.empezar(ctx, Pedido::Extraer { de, a, clave: Some(clave) }, Va::Nueva);
    }

    pub fn pedir_comprimir(&mut self) {
        let (v, aqui) = (self.elegidas(), self.p().ruta.clone());
        if v.is_empty() || en_papelera(&aqui) {
            return;
        }
        let texto = match v.as_slice() {
            [una] if una.is_dir() => nombre(una),
            [una] => partir(nombre(una).as_ref()).0.to_string_lossy().into_owned(),
            _ => nombre(&aqui),
        };
        let a = nombre_libre(&aqui.join(format!("{texto}.zip")));
        self.obras.cuadro = Some(Cuadro::nombre(Que::Comprimir(v), nombre(&a), false));
    }

    /// Cambia el nombre, crea la carpeta o empieza a comprimir. Si no puede, devuelve por qué.
    pub fn poner_nombre(&mut self, ctx: &Context, que: &Que, texto: &str) -> Result<(), String> {
        if let Some(mal) = mal_nombre(texto) {
            return Err(mal.into());
        }
        let (nueva, paso) = match que {
            Que::Cambiar(r) if nombre(r) == texto => return Ok(()),
            Que::Cambiar(r) => {
                let a = r.with_file_name(texto);
                renombrar(r, &a).map_err(|e| mayuscula(&motivo(&e)))?;
                (a.clone(), Paso::Volver { de: a, a: r.to_owned() })
            }
            Que::Carpeta => {
                let a = self.p().ruta.join(texto);
                std::fs::create_dir(&a).map_err(|e| mayuscula(&motivo(&e)))?;
                (a.clone(), Paso::Sobra(a))
            }
            Que::Comprimir(de) => {
                let a = self.p().ruta.join(con_final(texto));
                if hay(&a) {
                    return Err(t("Ya hay algo con ese nombre", "Something already has that name").into());
                }
                self.empezar(ctx, Pedido::Comprimir { de: de.clone(), a }, Va::Nueva);
                return Ok(());
            }
        };
        let que = if let Que::Cambiar(r) = que { Some(r.as_path()) } else { None };
        self.apuntar(Hecho(vec![paso]), Va::Nueva);
        self.p().cambio(que, Some(&nueva));
        self.p().senalar(vec![nueva]);
        self.p().pedir(repintar(ctx));
        Ok(())
    }

    fn apuntar(&mut self, h: Hecho, va: Va) {
        let o = &mut self.obras;
        if h.0.is_empty() {
            return;
        }
        if va == Va::Nueva {
            o.rehacer.clear();
        }
        if va == Va::Deshace { &mut o.rehacer } else { &mut o.historia }.push(h);
    }

    pub fn apuntar_permisos(&mut self, r: PathBuf, antes: u32) {
        self.apuntar(Hecho(vec![Paso::Permisos(r, antes)]), Va::Nueva);
    }

    /// Guarda en la carpeta lo que llega sin ser un archivo: una imagen de una página, una captura.
    fn guardar(&mut self, ctx: &Context, (nombre, datos): (String, Vec<u8>), a: &Path) {
        let r = nombre_libre(&a.join(nombre));
        let hecho = std::fs::OpenOptions::new().write(true).create_new(true).open(&r);
        if let Err(e) = hecho.and_then(|mut f| f.write_all(&datos).inspect_err(|_| _ = std::fs::remove_file(&r))) {
            return self.avisar(format!("{}: {}", t("No se pudo guardar", "Could not save it"), motivo(&e)));
        }
        self.apuntar(Hecho(vec![Paso::Sobra(r.clone())]), Va::Nueva);
        self.p().senalar(vec![r]);
        self.p().pedir(repintar(ctx));
    }

    /// Al empezar cada cuadro: lo que haya llegado de fuera y lo que haya acabado.
    pub fn atender(&mut self, ctx: &Context) {
        let sucesos: Vec<_> = self.arrastre.iter().flat_map(|a| a.sucesos.try_iter()).collect();
        for s in sucesos {
            match s {
                Suceso::Encima { en, mover } => self.obras.encima = Some((en, mover)),
                Suceso::Fuera => self.obras.encima = None,
                Suceso::Cae => {
                    self.obras.fijo = Some((self.obras.destino.take(), ctx.input(|i| i.modifiers)));
                    self.obras.encima = None;
                }
                Suceso::Soltado(x) => self.obras.soltado = Some(x),
                // Si se soltó aquí, `resolver` aún tiene que saber que era de esta ventana.
                Suceso::Acabado if self.obras.soltado.is_none() => self.obras.llevando = None,
                Suceso::Acabado => {}
                Suceso::Texto(x) => {
                    self.texto_pegado = Some(x);
                    ctx.request_repaint();
                }
                Suceso::Perdido => self.obras.cortadas.clear(),
                Suceso::Pegado(x) => {
                    let a = self.p().ruta.clone();
                    if !x.rutas.is_empty() {
                        if x.mover
                            && !self.obras.cortadas.is_empty()
                            && let Some(ar) = &self.arrastre
                        {
                            ar.vaciar();
                            self.obras.cortadas.clear();
                        }
                        self.empezar(ctx, Pedido::Llevar { de: x.rutas, a, mover: x.mover }, Va::Nueva);
                    } else if let Some(d) = x.datos {
                        self.guardar(ctx, d, &a);
                    } else {
                        self.avisar(t("No hay ningún archivo que pegar", "There is no file to paste"));
                    }
                }
            }
        }
        let mut i = 0;
        while i < self.obras.tareas.len() {
            let r = self.obras.tareas[i].0.avance().resultado.take();
            match r {
                Some(r) => {
                    let (ta, va) = self.obras.tareas.remove(i);
                    self.acabo(ctx, ta.pedido, r, va);
                }
                None => i += 1,
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.obras.tareas.is_empty() && !self.obras.cerrar {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.obras.cuadro = Some(Cuadro::Cerrar);
        }
        if self.obras.cerrar && self.obras.tareas.is_empty() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.obras.destinos.clear();
    }

    /// Cancela lo que se esté haciendo y cierra cuando ya no quede nada a medias.
    pub fn cerrar_ya(&mut self) {
        self.obras.cerrar = true;
        self.tareas().for_each(Tarea::cancelar);
    }

    /// Lo mismo, si la ventana se cierra sin preguntar.
    pub fn parar(&mut self) {
        self.tareas().for_each(Tarea::cancelar);
        for _ in 0..500 {
            if self.tareas().all(|x| x.avance().resultado.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn acabo(&mut self, ctx: &Context, pedido: Pedido, r: Resultado, va: Va) {
        let algo = !r.hecho.0.is_empty();
        let aqui = self.p().ruta.clone();
        // Los que fallaron no cuentan.
        let bien =
            |v: &[PathBuf]| v.iter().filter(|x| !r.fallos.iter().any(|f| f.0 == **x)).cloned().collect::<Vec<_>>();
        let texto = match &pedido {
            _ if r.cancelada && algo => {
                Some(t("Cancelado; lo que ya estaba se quedó", "Cancelled; what was done stays").into())
            }
            _ if r.cancelada => Some(t("Cancelado", "Cancelled").into()),
            Pedido::Llevar { a, mover, .. } if *a != aqui && !r.nuevas.is_empty() => {
                let como = match mover {
                    true => t("Movido a", "Moved to"),
                    false => t("Copiado a", "Copied to"),
                };
                Some(format!("{como} {}: {}", entre_comillas(a), cuantos(&r.nuevas)))
            }
            Pedido::Extraer { .. } if algo => Some(format!("{}: {}", t("Extraído", "Extracted"), cuantos(&r.nuevas))),
            Pedido::Comprimir { .. } if algo => Some(format!("{} {}", t("Creado", "Created"), cuantos(&r.nuevas))),
            Pedido::Tirar(v) if algo => {
                Some(format!("{} {}", cuantos(&bien(v)), t("a la papelera", "moved to the trash")))
            }
            Pedido::Recuperar(v) if algo => {
                Some(format!("{} {}", cuantos(&bien(v)), t("de vuelta en su sitio", "back in place")))
            }
            Pedido::Destruir(v) if r.fallos.is_empty() => {
                Some(format!("{}: {}", t("Borrado para siempre", "Deleted for good"), cuantos(v)))
            }
            Pedido::Deshacer(_) if algo && va == Va::Deshace => Some(t("Deshecho", "Undone").into()),
            Pedido::Deshacer(_) if algo => Some(t("Hecho otra vez", "Done again").into()),
            _ => None,
        };
        if let Some(x) = texto {
            self.avisar(x);
            self.aviso_deshace = algo && va != Va::Deshace;
        }
        let devueltas: Vec<_> = (r.hecho.0.iter())
            .filter_map(|p| match p {
                Paso::Volver { de: x, .. } | Paso::Sobra(x) => Some(x.clone()),
                Paso::Permisos(x, _) => Some(x.clone()),
                Paso::Sacar(_) => None,
            })
            .collect();
        self.apuntar(r.hecho, va);
        self.fallaron(r.fallos);
        if let (Pedido::Extraer { a, .. }, false) = (&pedido, r.con_clave.is_empty() || r.cancelada) {
            let (de, a, mala) = (r.con_clave, a.clone(), r.clave_mala);
            self.obras.cuadro.get_or_insert(Cuadro::Clave { de, a, texto: String::new(), mala, ver: false });
        }
        self.p().cambio(None, None);
        self.p().senalar(devueltas.into_iter().filter(|r| r.parent() == Some(&aqui)).collect());
        self.p().pedir(repintar(ctx));
        self.lugares = lugares::lugares();
        self.libre = lugares::espacio(&aqui).map(|e| e.0);
    }

    fn fallaron(&mut self, v: Vec<(PathBuf, String)>) {
        match v.as_slice() {
            [] => {}
            [(r, por)] => {
                let texto = format!("{}: {por}", entre_comillas(r));
                self.avisar(texto);
            }
            _ => self.obras.cuadro = Some(Cuadro::Fallos(v)),
        }
    }

    pub fn llevar(&mut self, v: Vec<PathBuf>) {
        self.obras.llevando = Some(v);
    }

    /// Al acabar de dibujar: dónde caería lo que se arrastra, y si se soltó, qué se hace.
    pub fn resolver(&mut self, ctx: &Context) {
        self.obras.destino = self.donde(ctx);
        let Some(x) = self.obras.soltado.take() else { return };
        let propia = self.obras.llevando.take();
        let Some((Some((_, a, como)), m)) = self.obras.fijo.take() else { return };
        let deja = propia.is_some() || self.obras.deja_mover;
        let rutas = propia.unwrap_or(x.rutas);
        if rutas.is_empty() {
            match x.datos {
                Some(d) if como != Modo::Tirar => self.guardar(ctx, d, &a),
                _ => self.avisar(t("Eso no es un archivo", "That is not a file")),
            }
            return;
        }
        let como = if como == Modo::NoSeSabe { modo(&rutas, &a, deja, m.command, m.shift) } else { como };
        if como == Modo::Tirar {
            self.empezar(ctx, Pedido::Tirar(rutas), Va::Nueva);
        } else if cabe(&rutas, &a, como) {
            self.empezar(ctx, Pedido::Llevar { de: rutas, a, mover: como == Modo::Mover }, Va::Nueva);
        }
    }

    fn donde(&mut self, ctx: &Context) -> Option<Destino> {
        let (en, deja) = self.obras.encima?;
        self.obras.deja_mover = deja;
        let (r, a) = self.obras.destinos.iter().rev().find(|(r, _)| r.contains(en)).cloned()?;
        let a = a?;
        let m = ctx.input(|i| i.modifiers);
        let llevando = self.obras.llevando.as_deref();
        if en_papelera(&a) {
            let vale = match llevando {
                Some(v) => !v.iter().any(|x| en_papelera(x)),
                None => deja,
            };
            return (a == lugares::papelera() && vale).then_some((r, a, Modo::Tirar));
        }
        let como = llevando.map_or(Modo::NoSeSabe, |v| modo(v, &a, true, m.command, m.shift));
        let vale = llevando.is_none_or(|v| cabe(v, &a, como));
        (vale && rustix::fs::access(&a, rustix::fs::Access::WRITE_OK).is_ok()).then_some((r, a, como))
    }

    /// Lo que se está a punto de hacer si se suelta.
    pub fn se_haria(&self) -> Option<String> {
        let (_, a, como) = self.obras.destino.as_ref()?;
        // Con uno solo ya se ve cuál es.
        let n = self.obras.llevando.as_ref().map(Vec::len).filter(|n| *n > 1);
        let n = n.map_or(String::new(), |n| format!("{n} "));
        Some(match (como, espanol()) {
            (Modo::Tirar, true) => format!("Mandar {n}a la papelera"),
            (Modo::Tirar, false) => format!("Move {n}to the trash"),
            (Modo::Mover, true) => format!("Mover {n}a «{}»", nombre(a)),
            (Modo::Mover, false) => format!("Move {n}to “{}”", nombre(a)),
            (Modo::Copiar, true) => format!("Copiar {n}a «{}»", nombre(a)),
            (Modo::Copiar, false) => format!("Copy {n}to “{}”", nombre(a)),
            (Modo::NoSeSabe, true) => format!("Soltar en «{}»", nombre(a)),
            (Modo::NoSeSabe, false) => format!("Drop in “{}”", nombre(a)),
        })
    }
}

fn mayuscula(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |p| p.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_mueve_o_se_copia_segun_el_disco_y_las_teclas() {
        let d = crate::leer::pruebas::con("modo", &["a", "b/"]);
        let v = [d.join("a")];
        let de = |deja, ctrl, mayus| modo(&v, &d.join("b"), deja, ctrl, mayus);
        assert_eq!(de(true, false, false), Modo::Mover);
        assert_eq!(de(true, true, false), Modo::Copiar);
        // Lo de otro programa que no deja mover se copia siempre.
        assert_eq!(de(false, false, true), Modo::Copiar);
        assert_eq!(modo(&v, Path::new("/proc"), true, false, false), Modo::Copiar);
        assert_eq!(modo(&v, Path::new("/proc"), true, false, true), Modo::Mover);
        // Ni dentro de sí misma, ni mover a donde ya está.
        assert!(!cabe(&[d.join("b")], &d.join("b/c"), Modo::Copiar));
        assert!(!cabe(&v, &d, Modo::Mover) && cabe(&v, &d, Modo::Copiar) && cabe(&v, &d.join("b"), Modo::Mover));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn los_nombres_que_no_valen() {
        assert!(["", ".", "..", "a/b", &"x".repeat(256)].iter().all(|n| mal_nombre(n).is_some()));
        assert!([".oculto", "a b", "ñ"].iter().all(|n| mal_nombre(n).is_none()));
        assert!(en_papelera(Path::new("/mnt/x/.Trash-1000/files/a")) && !en_papelera(Path::new("/mnt/x/a")));
    }
}
