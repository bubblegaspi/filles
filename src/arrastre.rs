//! Llevar archivos con el ratón hasta otro programa. La librería de ventanas no sabe hacerlo en Wayland, así que se
//! habla con el compositor por una cola propia sobre la misma conexión.

use eframe::egui::ColorImage;
use rustix::event::{PollFd, PollFlags, poll};
use std::ffi::c_void;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread::JoinHandle;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_registry, wl_seat::WlSeat, wl_shm, wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child};

const LISTA: &str = "text/uri-list";

struct Estado {
    /// El número del último clic: sin él, el compositor no deja empezar.
    clic: Arc<AtomicU32>,
    oferta: Option<WlDataOffer>,
}

/// Lo que se da a quien lo reciba, y el dibujo que va con el ratón.
struct Carga {
    lista: String,
    dibujo: Option<WlSurface>,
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
    fin: Option<OwnedFd>,
    hilo: Option<JoinHandle<()>>,
}

/// El hilo tiene que acabar antes de que la ventana cierre la conexión, que es la misma.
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
    pub unsafe fn nuevo(display: *mut c_void, ventana: *mut c_void) -> Option<Self> {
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
        let gestor: WlDataDeviceManager = g.bind(&q, 3..=3, ()).ok()?;
        let aparato = gestor.get_data_device(&seat, &q, ());
        let (compositor, shm) = (g.bind(&q, 1..=4, ()).ok()?, g.bind(&q, 1..=1, ()).ok()?);
        let clic = Arc::new(AtomicU32::new(0));
        let mut estado = Estado { clic: clic.clone(), oferta: None };
        let (leer, fin) = rustix::pipe::pipe().ok()?;
        let suya = con.clone();
        let hilo = std::thread::spawn(move || atender(&suya, &mut cola, &mut estado, &leer));
        Some(Self { con, q, gestor, aparato, compositor, shm, ventana, clic, fin: Some(fin), hilo: Some(hilo) })
    }

    /// Desde aquí manda el compositor: la ventana no vuelve a saber del ratón hasta que se suelte.
    pub fn empezar(&self, direcciones: &[String], dibujo: Option<&ColorImage>) {
        let dibujo = dibujo.and_then(|d| self.superficie(d));
        let lista = direcciones.iter().map(|d| format!("{d}\r\n")).collect();
        let fuente = self.gestor.create_data_source(&self.q, Carga { lista, dibujo: dibujo.clone() });
        fuente.offer(LISTA.into());
        // Solo copiar: quien lo recibe nunca se lleva el original.
        fuente.set_actions(DndAction::Copy);
        self.aparato.start_drag(Some(&fuente), &self.ventana, dibujo.as_ref(), self.clic.load(Relaxed));
        if let Some(d) = &dibujo {
            d.commit();
        }
        _ = self.con.flush();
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
        }
    }
}

impl Dispatch<WlDataSource, Carga> for Estado {
    fn event(
        _: &mut Self,
        fuente: &WlDataSource,
        e: wl_data_source::Event,
        carga: &Carga,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_data_source::Event::Send { fd, .. } => {
                // Si quien recibe no lee, que espere otro hilo.
                let lista = carga.lista.clone();
                std::thread::spawn(move || _ = std::fs::File::from(fd).write_all(lista.as_bytes()));
            }
            wl_data_source::Event::DndFinished | wl_data_source::Event::Cancelled => {
                fuente.destroy();
                if let Some(d) = &carga.dibujo {
                    d.destroy();
                }
            }
            _ => {}
        }
    }
}

/// Todavía no se recibe nada: solo se devuelve lo que ofrecen.
impl Dispatch<WlDataDevice, ()> for Estado {
    fn event(s: &mut Self, _: &WlDataDevice, e: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let vieja = match e {
            wl_data_device::Event::Enter { id, .. } => std::mem::replace(&mut s.oferta, id),
            wl_data_device::Event::Leave | wl_data_device::Event::Drop => s.oferta.take(),
            wl_data_device::Event::Selection { id } => id,
            _ => None,
        };
        if let Some(o) = vieja {
            o.destroy();
        }
    }

    event_created_child!(Estado, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())]);
}

macro_rules! sin_eventos {
    ($($t:ty, $d:ty);*) => {$(
        impl Dispatch<$t, $d> for Estado {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &$d, _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
sin_eventos!(wl_registry::WlRegistry, GlobalListContents; WlSeat, (); WlDataDeviceManager, (); WlDataOffer, ();
    WlCompositor, (); wl_shm::WlShm, (); WlShmPool, (); WlBuffer, (); WlSurface, ());
