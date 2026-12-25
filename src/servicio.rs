//! «Mostrar en la carpeta» de los navegadores y otros programas: lo piden por D-Bus, y este proceso contesta abriendo
//! una ventana. Lo arranca el sistema cuando hace falta y se va solo.

use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use zbus::{block_on, connection::Builder};

/// Lo que se queda esperando por si piden algo más.
const ESPERA: Duration = Duration::from_secs(20);
/// Pestañas de una vez: más sería un error de quien lo pide.
const TOPE: usize = 12;

struct Pedido {
    rutas: Vec<PathBuf>,
    /// Con `true`, se abre donde están y se eligen; si no, se entra en ellas.
    mostrar: bool,
}

struct Gestor(Sender<Pedido>);

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl Gestor {
    #[zbus(name = "ShowFolders")]
    fn carpetas(&self, uris: Vec<String>, _startup_id: String) {
        _ = self.0.send(Pedido { rutas: rutas(&uris), mostrar: false });
    }

    #[zbus(name = "ShowItems")]
    fn cosas(&self, uris: Vec<String>, _startup_id: String) {
        _ = self.0.send(Pedido { rutas: una_por_carpeta(rutas(&uris)), mostrar: true });
    }

    #[zbus(name = "ShowItemProperties")]
    fn propiedades(&self, uris: Vec<String>, startup_id: String) {
        self.cosas(uris, startup_id);
    }
}

/// Solo archivos de aquí, y con la ruta entera: así ninguna se confunde con una opción.
fn rutas(uris: &[String]) -> Vec<PathBuf> {
    let r = uris.iter().filter_map(|u| u.strip_prefix("file://")).map(crate::lugares::descifrar);
    r.filter(|r| r.is_absolute()).take(TOPE).collect()
}

fn una_por_carpeta(v: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut r: Vec<PathBuf> = vec![];
    for x in v {
        if r.iter().all(|y| y.parent() != x.parent()) {
            r.push(x);
        }
    }
    r
}

pub fn atender() -> Result<(), Box<dyn std::error::Error>> {
    let (manda, pedidos) = channel();
    let conexion = block_on(
        Builder::session()
            .serve_at("/org/freedesktop/FileManager1", Gestor(manda))
            .name("org.freedesktop.FileManager1")
            .build(),
    )?;
    let yo = std::env::current_exe()?;
    // El sistema puede cerrar con este proceso las ventanas que abrió: dura lo que ellas.
    let mut ventanas: Vec<Child> = vec![];
    loop {
        let pedido = match pedidos.recv_timeout(ESPERA) {
            Ok(p) => p,
            Err(_) => {
                ventanas.retain_mut(|v| matches!(v.try_wait(), Ok(None)));
                if !ventanas.is_empty() {
                    continue;
                }
                // Lo que se pida desde ahora arranca otro; lo que llegó justo antes se atiende.
                block_on(conexion.release_name("org.freedesktop.FileManager1"))?;
                match pedidos.recv_timeout(Duration::from_millis(200)) {
                    Ok(p) => {
                        block_on(conexion.request_name("org.freedesktop.FileManager1"))?;
                        p
                    }
                    Err(_) => return Ok(()),
                }
            }
        };
        if !pedido.rutas.is_empty() {
            let mut c = Command::new(&yo);
            c.env(crate::fondo::DEL_SERVICIO, "1");
            c.args(pedido.mostrar.then_some("--mostrar")).args(&pedido.rutas);
            ventanas.extend(c.spawn());
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_valen_los_archivos_de_aqui() {
        let u =
            ["file:///a/mi%20foto.png", "https://x.org/a", "file://--version", "/a/b", "file:///a/otra", "file:///b/c"];
        let v = rutas(&u.map(String::from));
        assert_eq!(v, ["/a/mi foto.png", "/a/otra", "/b/c"].map(PathBuf::from));
        assert_eq!(una_por_carpeta(v), ["/a/mi foto.png", "/b/c"].map(PathBuf::from));
    }
}
