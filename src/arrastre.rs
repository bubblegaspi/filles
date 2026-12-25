//! Arrastrar archivos y el portapapeles. La librería de ventanas no sabe hacer lo primero en Wayland, y de lo segundo
//! solo el texto, así que se habla con el compositor por una cola propia sobre la misma conexión.

use crate::lugares::descifrar;
use crate::miniaturas::direccion;
use eframe::egui::{ColorImage, Pos2, pos2};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_registry, wl_seat::WlSeat, wl_shm, wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child};

const LISTA: &str = "text/uri-list";
/// La lista de los exploradores de archivos: su primera línea dice si se copian o se cortan.
const COPIADOS: &str = "x-special/gnome-copied-files";
const TEXTOS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// Lo que llega de otro programa, o de esta misma ventana.
#[derive(Default, Debug, PartialEq)]
pub struct Traido {
    pub rutas: Vec<PathBuf>,
    /// Se cortó.
    pub mover: bool,
    /// Una imagen o un archivo que no está en el disco: cómo se llama y lo que tiene.
    pub datos: Option<(String, Vec<u8>)>,
}

pub enum Suceso {
    /// Hay algo que se puede soltar encima de la ventana. `mover`: a quien lo trae le parece bien que se mueva.
    Encima {
        en: Pos2,
        mover: bool,
    },
    Fuera,
    /// Se soltó; en cuanto lo mande el otro programa llega como `Soltado`.
    Cae,
    Soltado(Traido),
    Pegado(Traido),
    /// Para el campo donde se escribe.
    Texto(String),
    /// Se acabó lo que empezó esta ventana.
    Acabado,
    /// Otro copió algo: lo que se cortó aquí ya no cuenta.
    Perdido,
}

#[derive(Clone)]
struct Avisar(Sender<Suceso>, Arc<dyn Fn() + Send + Sync>);

impl Avisar {
    fn dar(&self, s: Suceso) {
        _ = self.0.send(s);
        (self.1)();
    }
}

/// Lo que ofrece otro: en qué formatos, y si deja mover.
#[derive(Default)]
struct Ofrece {
    tipos: Vec<String>,
    mover: bool,
}

type Oferta = Mutex<Ofrece>;
type Compartida = Arc<Mutex<Option<WlDataOffer>>>;

fn abrir<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Estado {
    /// El número del último clic o la última tecla: sin él, el compositor no deja empezar.
    clic: Arc<AtomicU32>,
    pulsado: Arc<AtomicU32>,
    encima: Option<(WlDataOffer, bool)>,
    portapapeles: Compartida,
    avisar: Avisar,
}

/// Lo que se da a quien lo reciba, y el dibujo que va con el ratón.
struct Carga {
    lista: String,
    texto: String,
    cortar: bool,
    dibujo: Option<WlSurface>,
    arrastre: bool,
}

pub struct Arrastre {
    con: Connection,
    q: QueueHandle<Estado>,
    gestor: WlDataDeviceManager,
    aparato: WlDataDevice,
    compositor: WlCompositor,
    shm: wl_shm::WlShm,
    ventana: WlSurface,
    clic: Arc<AtomicU32>,
    pulsado: Arc<AtomicU32>,
    portapapeles: Compartida,
    avisar: Avisar,
    pub sucesos: Receiver<Suceso>,
    fin: Option<OwnedFd>,
    hilo: Option<JoinHandle<()>>,
}

/// El hilo tiene que acabar antes de que la ventana cierre la conexión, que es la misma.
/// Los dos lados de una tubería, sin que los hereden los programas que se abran: mientras vivieran no se cerraría, y quien
/// lee del otro lado esperaría con ellos.
fn tuberia() -> rustix::io::Result<(OwnedFd, OwnedFd)> {
    rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)
}

impl Drop for Arrastre {
    fn drop(&mut self) {
        drop(self.fin.take());
        if let Some(h) = self.hilo.take() {
            _ = h.join();
        }
    }
}

fn atender(con: &Connection, cola: &mut EventQueue<Estado>, estado: &mut Estado, fin: &OwnedFd) {
    loop {
        if cola.dispatch_pending(estado).is_err() || con.flush().is_err() {
            return;
        }
        let Some(lectura) = cola.prepare_read() else { continue };
        let fd = lectura.connection_fd();
        let mut v = [PollFd::new(&fd, PollFlags::IN), PollFd::new(fin, PollFlags::IN)];
        if poll(&mut v, None).is_err() {
            continue;
        }
        if !v[1].revents().is_empty() || !v[0].revents().is_empty() && lectura.read().is_err() {
            return;
        }
    }
}

impl Arrastre {
    /// # Safety
    /// Los punteros son el `wl_display` y la `wl_surface` de la ventana, y siguen vivos mientras viva el `Arrastre`.
    pub unsafe fn nuevo(
        display: *mut c_void,
        ventana: *mut c_void,
        repintar: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        // SAFETY: lo garantiza quien llama.
        let (con, id) = unsafe {
            let con = Connection::from_backend(Backend::from_foreign_display(display.cast()));
            (con, ObjectId::from_ptr(WlSurface::interface(), ventana.cast()).ok()?)
        };
        let ventana = WlSurface::from_id(&con, id).ok()?;
        let (g, mut cola) = registry_queue_init::<Estado>(&con).ok()?;
        let q = cola.handle();
        let seat: WlSeat = g.bind(&q, 1..=5, ()).ok()?;
        seat.get_pointer(&q, ());
        seat.get_keyboard(&q, ());
        let gestor: WlDataDeviceManager = g.bind(&q, 3..=3, ()).ok()?;
        let aparato = gestor.get_data_device(&seat, &q, ());
        let (compositor, shm) = (g.bind(&q, 1..=4, ()).ok()?, g.bind(&q, 1..=1, ()).ok()?);
        let (clic, pulsado, portapapeles) =
            (Arc::<AtomicU32>::default(), Arc::<AtomicU32>::default(), Compartida::default());
        let (mandar, sucesos) = channel();
        let avisar = Avisar(mandar, Arc::new(repintar));
        let mut estado = Estado {
            clic: clic.clone(),
            pulsado: pulsado.clone(),
            encima: None,
            portapapeles: portapapeles.clone(),
            avisar: avisar.clone(),
        };
        let (leer, fin) = tuberia().ok()?;
        let suya = con.clone();
        let hilo = std::thread::spawn(move || atender(&suya, &mut cola, &mut estado, &leer));
        Some(Self {
            con,
            q,
            gestor,
            aparato,
            compositor,
            shm,
            ventana,
            clic,
            pulsado,
            portapapeles,
            avisar,
            sucesos,
            fin: Some(fin),
            hilo: Some(hilo),
        })
    }

    fn carga(rutas: &[PathBuf], cortar: bool, dibujo: Option<WlSurface>, arrastre: bool) -> Carga {
        let lista = rutas.iter().map(|r| format!("{}\r\n", direccion(r))).collect();
        let texto = rutas.iter().map(|r| r.to_string_lossy()).collect::<Vec<_>>().join("\n");
        Carga { lista, texto, cortar, dibujo, arrastre }
    }

    /// Desde aquí manda el compositor: la ventana no vuelve a saber del ratón hasta que se suelte.
    pub fn empezar(&self, rutas: &[PathBuf], dibujo: Option<&ColorImage>) {
        let dibujo = dibujo.and_then(|d| self.superficie(d));
        let fuente = self.gestor.create_data_source(&self.q, Self::carga(rutas, false, dibujo.clone(), true));
        fuente.offer(LISTA.into());
        // Solo copiar: ningún otro programa se lleva el original. Mover lo hace esta ventana, si se suelta en ella.
        fuente.set_actions(DndAction::Copy);
        self.aparato.start_drag(Some(&fuente), &self.ventana, dibujo.as_ref(), self.clic.load(Relaxed));
        if let Some(d) = &dibujo {
            d.commit();
        }
        _ = self.con.flush();
    }

    pub fn copiar(&self, rutas: &[PathBuf], cortar: bool) {
        let fuente = self.gestor.create_data_source(&self.q, Self::carga(rutas, cortar, None, false));
        [COPIADOS, LISTA].iter().chain(&TEXTOS).for_each(|x| fuente.offer((*x).into()));
        self.aparato.set_selection(Some(&fuente), self.pulsado.load(Relaxed));
        _ = self.con.flush();
    }

    pub fn copiar_texto(&self, texto: String) {
        let carga = Carga { lista: String::new(), texto, cortar: false, dibujo: None, arrastre: false };
        let fuente = self.gestor.create_data_source(&self.q, carga);
        TEXTOS.iter().for_each(|x| fuente.offer((*x).into()));
        self.aparato.set_selection(Some(&fuente), self.pulsado.load(Relaxed));
        _ = self.con.flush();
    }

    pub fn pegar_texto(&self) {
        let Some(o) = abrir(&self.portapapeles).clone() else { return };
        let (con, avisar) = (self.con.clone(), self.avisar.clone());
        std::thread::spawn(move || {
            let tipos = o.data::<Oferta>().map(|o| abrir(o).tipos.clone()).unwrap_or_default();
            let tipo = TEXTOS.iter().find(|x| tipos.iter().any(|y| y == *x));
            if let Some(d) = tipo.and_then(|x| recibir(&con, &o, x)) {
                // Los campos son de una sola línea.
                let texto = String::from_utf8_lossy(&d).trim_end().replace(['\r', '\n'], " ");
                avisar.dar(Suceso::Texto(texto));
            }
        });
    }

    /// Lo cortado ya se pegó: no se puede pegar otra vez.
    pub fn vaciar(&self) {
        self.aparato.set_selection(None, self.pulsado.load(Relaxed));
        _ = self.con.flush();
    }

    pub fn hay_que_pegar(&self) -> bool {
        let o = abrir(&self.portapapeles).clone();
        o.and_then(|o| Some(!utiles(&abrir(o.data::<Oferta>()?).tipos).is_empty())).unwrap_or(false)
    }

    /// Lee el portapapeles en otro hilo; llega como `Pegado`.
    pub fn pegar(&self) {
        let Some(o) = abrir(&self.portapapeles).clone() else { return };
        let (con, avisar) = (self.con.clone(), self.avisar.clone());
        std::thread::spawn(move || avisar.dar(Suceso::Pegado(leer(&con, &o))));
    }

    fn superficie(&self, d: &ColorImage) -> Option<WlSurface> {
        let [w, h] = d.resolution().map(|v| v as i32);
        // Un poco transparente, para ver dónde se suelta. En memoria va azul, verde, rojo y opacidad.
        let v: Vec<u8> = (d.pixels().iter())
            .flat_map(|p| {
                let [r, g, b, a] = p.gamma_multiply(0.85).to_array();
                [b, g, r, a]
            })
            .collect();
        let fd = rustix::fs::memfd_create("filles", rustix::fs::MemfdFlags::CLOEXEC).ok()?;
        let mut f = std::fs::File::from(fd);
        f.write_all(&v).ok()?;
        let piscina = self.shm.create_pool(f.as_fd(), v.len() as i32, &self.q, ());
        let imagen = piscina.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.q, ());
        piscina.destroy();
        let s = self.compositor.create_surface(&self.q, ());
        s.attach(Some(&imagen), 0, 0);
        s.damage(0, 0, w, h);
        Some(s)
    }
}

impl Dispatch<WlPointer, ()> for Estado {
    fn event(s: &mut Self, _: &WlPointer, e: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(ButtonState::Pressed), .. } = e {
            s.clic.store(serial, Relaxed);
            s.pulsado.store(serial, Relaxed);
        }
    }
}

impl Dispatch<WlDataSource, Carga> for Estado {
    fn event(
        s: &mut Self,
        fuente: &WlDataSource,
        e: wl_data_source::Event,
        carga: &Carga,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_data_source::Event::Send { fd, mime_type } => {
                let datos = match mime_type.as_str() {
                    LISTA => carga.lista.clone(),
                    COPIADOS => {
                        let como = if carga.cortar { "cut" } else { "copy" };
                        format!("{como}\n{}", carga.lista.trim_end().replace('\r', ""))
                    }
                    _ => carga.texto.clone(),
                };
                // Si quien recibe no lee, que espere otro hilo.
                std::thread::spawn(move || _ = std::fs::File::from(fd).write_all(datos.as_bytes()));
            }
            wl_data_source::Event::DndFinished | wl_data_source::Event::Cancelled => {
                fuente.destroy();
                if let Some(d) = &carga.dibujo {
                    d.destroy();
                }
                s.avisar.dar(if carga.arrastre { Suceso::Acabado } else { Suceso::Perdido });
            }
            _ => {}
        }
    }
}

/// Los formatos que sirven, del mejor al peor.
fn utiles(tipos: &[String]) -> Vec<&String> {
    let vale = |t: &str| match t {
        COPIADOS => Some(0),
        LISTA => Some(1),
        t if t.starts_with("application/octet-stream;name=") => Some(2),
        "image/png" => Some(3),
        "image/jpeg" | "image/webp" | "image/gif" => Some(4),
        _ => None,
    };
    let mut v: Vec<_> = tipos.iter().filter(|t| vale(t).is_some()).collect();
    v.sort_by_key(|t| vale(t));
    v
}

fn entender(tipo: &str, datos: Vec<u8>) -> Traido {
    if tipo == COPIADOS || tipo == LISTA {
        let texto = String::from_utf8_lossy(&datos);
        let una = |l: &str| {
            let r = l.trim().strip_prefix("file://")?;
            // Entre las dos barras puede ir el nombre de este equipo.
            Some(descifrar(&r[r.find('/')?..]))
        };
        let mover = tipo == COPIADOS && texto.lines().next() == Some("cut");
        return Traido { rutas: texto.lines().filter_map(una).collect(), mover, datos: None };
    }
    if datos.is_empty() {
        return Traido::default();
    }
    let suyo = tipo.split_once("name=").map(|x| x.1.trim_matches('"').to_owned());
    // Solo el nombre: lo manda otro programa, y no debe poder elegir la carpeta.
    let suyo = suyo.and_then(|n| Some(Path::new(&n).file_name()?.to_string_lossy().into_owned()));
    let nombre = suyo.unwrap_or_else(|| {
        let ext = tipo.trim_start_matches("image/").replace("jpeg", "jpg");
        format!("{}.{}", crate::idioma::t("imagen", "image"), if tipo.starts_with("image/") { &ext } else { "bin" })
    });
    Traido { datos: Some((nombre, datos)), ..Default::default() }
}

fn leer(con: &Connection, oferta: &WlDataOffer) -> Traido {
    let tipos = oferta.data::<Oferta>().map(|o| abrir(o).tipos.clone()).unwrap_or_default();
    for tipo in utiles(&tipos) {
        let t = recibir(con, oferta, tipo).map(|d| entender(tipo, d)).unwrap_or_default();
        // Una página también da listas, pero de direcciones de internet.
        if t != Traido::default() {
            return t;
        }
    }
    Traido::default()
}

fn recibir(con: &Connection, oferta: &WlDataOffer, tipo: &str) -> Option<Vec<u8>> {
    /// Lo que cabe en la memoria sin molestar.
    const MAXIMO: usize = 512 << 20;
    let (leer, escribir) = tuberia().ok()?;
    oferta.receive(tipo.into(), escribir.as_fd());
    con.flush().ok()?;
    drop(escribir);
    let mut f = std::fs::File::from(leer);
    let (mut v, mut trozo) = (vec![], vec![0; 1 << 16]);
    loop {
        // Si el otro programa se cuelga no se espera para siempre.
        let espera = Timespec { tv_sec: 10, tv_nsec: 0 };
        if poll(&mut [PollFd::new(&f, PollFlags::IN)], Some(&espera)).ok()? == 0 {
            return None;
        }
        match f.read(&mut trozo).ok()? {
            0 => return Some(v),
            _ if v.len() > MAXIMO => return None,
            n => v.extend(&trozo[..n]),
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Estado {
    fn event(
        s: &mut Self,
        _: &WlDataDevice,
        e: wl_data_device::Event,
        _: &(),
        con: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_data_device::Event::Enter { serial, id: Some(oferta), x, y, .. } => {
                let (tipo, mover) = oferta.data::<Oferta>().map_or((None, false), |o| {
                    let o = abrir(o);
                    (utiles(&o.tipos).first().map(|t| (*t).clone()), o.mover)
                });
                let vale = tipo.is_some();
                oferta.accept(serial, tipo);
                // Aunque aquí se mueva, al otro programa se le dice que se copia: así nunca borra él nada.
                let como = if vale { DndAction::Copy } else { DndAction::None };
                oferta.set_actions(como, como);
                if let Some((vieja, _)) = s.encima.take() {
                    vieja.destroy();
                }
                if vale {
                    s.encima = Some((oferta, mover));
                    s.avisar.dar(Suceso::Encima { en: pos2(x as f32, y as f32), mover });
                } else {
                    oferta.destroy();
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if let Some((_, mover)) = &s.encima {
                    s.avisar.dar(Suceso::Encima { en: pos2(x as f32, y as f32), mover: *mover });
                }
            }
            wl_data_device::Event::Leave => {
                if let Some((o, _)) = s.encima.take() {
                    o.destroy();
                    s.avisar.dar(Suceso::Fuera);
                }
            }
            wl_data_device::Event::Drop => {
                let Some((oferta, _)) = s.encima.take() else { return };
                let (con, avisar) = (con.clone(), s.avisar.clone());
                avisar.dar(Suceso::Cae);
                // En otro hilo: hay que esperar a que el otro programa mande los datos.
                std::thread::spawn(move || {
                    let traido = leer(&con, &oferta);
                    avisar.dar(Suceso::Soltado(traido));
                    oferta.finish();
                    oferta.destroy();
                    _ = con.flush();
                });
            }
            wl_data_device::Event::Selection { id } => {
                if let Some(vieja) = std::mem::replace(&mut *abrir(&s.portapapeles), id) {
                    vieja.destroy();
                }
            }
            _ => {}
        }
    }

    event_created_child!(Estado, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Oferta::default()),
    ]);
}

impl Dispatch<WlDataOffer, Oferta> for Estado {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        e: wl_data_offer::Event,
        o: &Oferta,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_data_offer::Event::Offer { mime_type } => abrir(o).tipos.push(mime_type),
            wl_data_offer::Event::SourceActions { source_actions: WEnum::Value(a) } => {
                abrir(o).mover = a.contains(DndAction::Move);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Estado {
    fn event(s: &mut Self, _: &WlKeyboard, e: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { serial, .. } = e {
            s.pulsado.store(serial, Relaxed);
        }
    }
}

macro_rules! sin_eventos {
    ($($t:ty, $d:ty);*) => {$(
        impl Dispatch<$t, $d> for Estado {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &$d, _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
sin_eventos!(wl_registry::WlRegistry, GlobalListContents; WlSeat, (); WlDataDeviceManager, ();
    WlCompositor, (); wl_shm::WlShm, (); WlShmPool, (); WlBuffer, (); WlSurface, ());

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_entiende_lo_que_traen_los_demas() {
        let rutas = |t: Traido| t.rutas.iter().map(|r| r.display().to_string()).collect::<Vec<_>>();
        let t = entender(COPIADOS, b"cut\nfile:///a%20b\nfile:///c".to_vec());
        assert!(t.mover);
        assert_eq!(rutas(t), ["/a b", "/c"]);
        let t = entender(LISTA, b"# nota\r\nfile://equipo/a\r\nhttps://x.org/b\r\n".to_vec());
        assert!(!t.mover);
        assert_eq!(rutas(t), ["/a"]);
        // El nombre lo pone otro: no puede salirse de la carpeta.
        let t = entender("application/octet-stream;name=\"../../x.png\"", vec![1]);
        assert_eq!(t.datos, Some(("x.png".into(), vec![1])));
        assert!(entender("image/png", vec![]) == Traido::default());
        let v = ["text/html", "image/png", LISTA].map(str::to_owned);
        assert_eq!(utiles(&v), [LISTA, "image/png"]);
    }

    #[test]
    fn los_programas_que_se_abren_no_heredan_la_tuberia() {
        use std::io::Read;
        let (leer, escribir) = tuberia().unwrap();
        let mut otro = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        drop(escribir);
        // Si la tuviera el otro, esto no acabaría hasta que acabase él.
        let antes = std::time::Instant::now();
        assert_eq!(std::fs::File::from(leer).read(&mut [0]).unwrap(), 0);
        assert!(antes.elapsed().as_secs() < 3);
        otro.kill().unwrap();
        otro.wait().unwrap();
    }
}
