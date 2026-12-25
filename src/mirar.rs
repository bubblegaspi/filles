//! Avisa cuando cambia la carpeta que se está viendo (inotify).

use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Lo que se espera a que terminen de llegar cambios: descomprimir algo da miles.
const CALMA: Duration = Duration::from_millis(120);

pub struct Mirador {
    fd: Option<Arc<OwnedFd>>,
    mirando: Option<i32>,
}

impl Mirador {
    pub fn nuevo(avisar: impl Fn() + Send + 'static) -> Self {
        let fd = inotify::init(CreateFlags::CLOEXEC).ok().map(Arc::new);
        if let Some(fd) = fd.clone() {
            std::thread::spawn(move || {
                let mut sitio = [MaybeUninit::uninit(); 8192];
                let mut lector = inotify::Reader::new(fd, &mut sitio);
                // Dejar de mirar una carpeta también da un aviso, que no dice nada.
                while let Ok(e) = lector.next() {
                    if e.events().contains(ReadFlags::IGNORED) {
                        continue;
                    }
                    std::thread::sleep(CALMA);
                    while !lector.is_buffer_empty() && lector.next().is_ok() {}
                    avisar();
                }
            });
        }
        Self { fd, mirando: None }
    }

    pub fn poner(&mut self, carpeta: &Path) {
        let Some(fd) = &self.fd else { return };
        use WatchFlags as W;
        let que = W::CREATE | W::DELETE | W::MOVE | W::CLOSE_WRITE | W::ATTRIB | W::DELETE_SELF | W::MOVE_SELF;
        let nuevo = inotify::add_watch(fd, carpeta, que | W::ONLYDIR).ok();
        if let Some(viejo) = std::mem::replace(&mut self.mirando, nuevo).filter(|v| Some(*v) != nuevo) {
            _ = inotify::remove_watch(fd, viejo);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn avisa_de_un_archivo_nuevo_y_olvida_la_carpeta_de_antes() {
        let (a, b) = (crate::leer::pruebas::con("mirar-a", &[]), crate::leer::pruebas::con("mirar-b", &[]));
        let (mandar, recibir) = std::sync::mpsc::channel();
        let mut m = Mirador::nuevo(move || _ = mandar.send(()));
        m.poner(&a);
        std::fs::write(a.join("x"), "").unwrap();
        assert!(recibir.recv_timeout(Duration::from_secs(5)).is_ok());
        m.poner(&b);
        std::thread::sleep(CALMA * 2);
        while recibir.try_recv().is_ok() {}
        std::fs::write(a.join("y"), "").unwrap();
        assert!(recibir.recv_timeout(CALMA * 3).is_err());
        std::fs::write(b.join("y"), "").unwrap();
        assert!(recibir.recv_timeout(Duration::from_secs(5)).is_ok());
        [a, b].into_iter().for_each(|d| std::fs::remove_dir_all(d).unwrap());
    }
}
