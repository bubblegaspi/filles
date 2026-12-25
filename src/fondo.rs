//! Filles en segundo plano: un proceso con la tarjeta gráfica ya encendida, que es casi todo lo que se tarda en abrir, a la
//! espera de que se pida una ventana. Al pedirla se convierte en ella, y ella deja otro esperando.

use crate::ajustes::Ajustes;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{FlockOperation, flock};
use std::ffi::{OsStr, c_int, c_void};
use std::fs::File;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Qué se abre, y si las carpetas se eligen en vez de entrar en ellas.
#[derive(PartialEq, Debug)]
pub struct Pedido {
    pub mostrar: bool,
    pub rutas: Vec<PathBuf>,
}

/// Quien no conteste en esto está colgado: se abre como siempre.
const PRISA: Duration = Duration::from_millis(300);
/// La pone el servicio de «mostrar en la carpeta»: el sistema cierra con él todo lo que salga de ahí.
pub const DEL_SERVICIO: &str = "FILLES_SERVICIO";

/// Uno por escritorio abierto. Solo en Wayland.
fn sitio(final_: &str) -> Option<PathBuf> {
    let var = |n| std::env::var_os(n).filter(|v| !v.is_empty());
    let pantalla = PathBuf::from(var("WAYLAND_DISPLAY")?);
    let mut nombre = std::ffi::OsString::from("filles-");
    nombre.push(pantalla.file_name()?);
    nombre.push(final_);
    Some(PathBuf::from(var("XDG_RUNTIME_DIR")?).join(nombre))
}

pub fn se_puede() -> bool {
    sitio("").is_some()
}

/// Este mismo programa: después de actualizarlo, el que espera es el viejo y no vale.
fn programa() -> String {
    std::fs::metadata("/proc/self/exe")
        .map_or_else(|_| String::new(), |m| format!("{} {} {} {}", m.dev(), m.ino(), m.mtime(), m.mtime_nsec()))
}

/// Lo que cambia dónde están las cosas o el idioma.
fn entorno() -> Vec<u8> {
    let de = ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_DATA_DIRS"];
    let idioma = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"];
    let v = de.iter().chain(&idioma).map(|n| std::env::var_os(n).unwrap_or_default().as_bytes().to_vec());
    v.collect::<Vec<_>>().join(&b'\n')
}

/// Separado por ceros, que es lo único que no puede llevar una ruta.
fn a_bytes(p: &Pedido) -> Vec<u8> {
    let (programa, entorno) = (programa(), entorno());
    let mut v = vec![programa.as_bytes(), &entorno, if p.mostrar { b"mostrar" } else { b"abrir" }];
    v.extend(p.rutas.iter().map(|r| r.as_os_str().as_bytes()));
    v.join(&0)
}

#[derive(PartialEq, Debug)]
enum Llega {
    Abrir(Pedido),
    /// De un programa con otras carpetas u otro idioma.
    NoVale,
    /// Ya no se quiere, o hay una versión nueva.
    Fuera,
}

fn de_bytes(b: &[u8]) -> Llega {
    let mut v = b.split(|c| *c == 0);
    if v.next() != Some(programa().as_bytes()) {
        return Llega::Fuera;
    }
    let (suyo, que) = (v.next(), v.next());
    if suyo != Some(&entorno()) {
        return Llega::NoVale;
    }
    let mostrar = match que {
        Some(b"mostrar") => true,
        Some(b"abrir") => false,
        _ => return Llega::NoVale,
    };
    Llega::Abrir(Pedido { mostrar, rutas: v.map(|r| OsStr::from_bytes(r).into()).collect() })
}

fn mandar(b: &[u8]) -> Option<UnixStream> {
    let mut c = UnixStream::connect(sitio(".sock")?).ok()?;
    c.set_read_timeout(Some(PRISA)).ok()?;
    c.set_write_timeout(Some(PRISA)).ok()?;
    c.write_all(b).ok()?;
    c.shutdown(Shutdown::Write).ok()?;
    Some(c)
}

/// Se lo pide al que espera. `false` si no hay o no puede.
pub fn pedir(p: &Pedido) -> bool {
    let mut si = [0];
    mandar(&a_bytes(p)).is_some_and(|mut c| c.read_exact(&mut si).is_ok() && si == *b"s")
}

/// Que se vaya el que espera.
pub fn quitar() {
    mandar(b"");
}

/// Deja uno esperando, si así se quiere. Si ya hay otro, el nuevo se va solo.
pub fn dejar() {
    if !se_puede() || std::env::var_os(DEL_SERVICIO).is_some() || !Ajustes::leer().fondo {
        return;
    }
    let Ok(yo) = std::env::current_exe() else { return };
    // Así se llama cuando se ha cambiado por otra versión, que es la que se quiere.
    let yo = yo.as_os_str().as_bytes();
    let yo = OsStr::from_bytes(yo.strip_suffix(b" (deleted)").unwrap_or(yo));
    let mut c = Command::new(yo);
    c.arg("--espera").current_dir(crate::lugares::casa()).process_group(0);
    c.env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID");
    if let Ok(mut c) = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        std::thread::spawn(move || c.wait());
    }
}

/// Espera a que se pida una ventana. `None`: ya no hace falta.
pub fn esperar() -> Option<Pedido> {
    let cerrojo = File::create(sitio(".lock")?).ok()?;
    flock(&cerrojo, FlockOperation::NonBlockingLockExclusive).ok()?;
    // Se cierra al acabar la sesión, y entonces no queda nada que esperar.
    let pantalla = std::env::var_os("WAYLAND_DISPLAY")?;
    let pantalla = UnixStream::connect(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(pantalla)).ok()?;
    encender();
    let aqui = sitio(".sock")?;
    _ = std::fs::remove_file(&aqui);
    let oido = UnixListener::bind(&aqui).ok()?;
    // Pudo quitarse mientras se encendía.
    let p = if Ajustes::leer().fondo { atender(&oido, &pantalla) } else { None };
    // En este orden: mientras el cerrojo siga puesto, no hay otro que pueda poner el suyo.
    _ = std::fs::remove_file(&aqui);
    p
}

fn atender(oido: &UnixListener, pantalla: &UnixStream) -> Option<Pedido> {
    loop {
        let mut v = [PollFd::new(oido, PollFlags::IN), PollFd::new(pantalla, PollFlags::empty())];
        match poll(&mut v, None) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return None,
            Ok(_) => {}
        }
        if !v[1].revents().is_empty() {
            return None;
        }
        let Ok((mut c, _)) = oido.accept() else { continue };
        let mut b = vec![];
        _ = c.set_read_timeout(Some(PRISA));
        if (&c).take(1 << 20).read_to_end(&mut b).is_err() {
            continue;
        }
        match de_bytes(&b) {
            // Si quien lo pidió se cansó de esperar, ya la ha abierto él.
            Llega::Abrir(p) if c.write_all(b"s").is_ok() => return Some(p),
            Llega::Fuera => return None,
            _ => {}
        }
    }
}

/// Crea y suelta un contexto. La primera vez en cada proceso, el controlador de NVIDIA tarda unos 70 ms; las demás, 2.
fn encender() -> Option<()> {
    type P = *mut c_void;
    const NADA: P = std::ptr::null_mut();
    const WAYLAND: u32 = 0x31D8;
    const OPENGL: u32 = 0x30A2;
    // Que se pueda pintar en una ventana, con OpenGL.
    const COMO: [c_int; 5] = [0x3033, 4, 0x3040, 8, 0x3038];
    let con = wayland_client::Connection::connect_to_env().ok()?;
    // SAFETY: son las funciones de EGL con sus tipos, la conexión sigue abierta hasta el final, y la librería se queda
    // cargada: el controlador deja cosas suyas que se usan hasta que acaba el proceso.
    unsafe {
        let egl = std::mem::ManuallyDrop::new(libloading::Library::new("libEGL.so.1").ok()?);
        let pantalla = egl.get::<unsafe extern "C" fn(u32, P, P) -> P>(b"eglGetPlatformDisplay").ok()?;
        let empezar = egl.get::<unsafe extern "C" fn(P, P, P) -> u32>(b"eglInitialize").ok()?;
        let usar = egl.get::<unsafe extern "C" fn(u32) -> u32>(b"eglBindAPI").ok()?;
        type Elegir = unsafe extern "C" fn(P, *const c_int, *mut P, c_int, *mut c_int) -> u32;
        let elegir = egl.get::<Elegir>(b"eglChooseConfig").ok()?;
        let crear = egl.get::<unsafe extern "C" fn(P, P, P, P) -> P>(b"eglCreateContext").ok()?;
        let poner = egl.get::<unsafe extern "C" fn(P, P, P, P) -> u32>(b"eglMakeCurrent").ok()?;
        let soltar = egl.get::<unsafe extern "C" fn(P, P) -> u32>(b"eglDestroyContext").ok()?;
        let acabar = egl.get::<unsafe extern "C" fn(P) -> u32>(b"eglTerminate").ok()?;
        let d = pantalla(WAYLAND, con.backend().display_ptr().cast(), NADA);
        if d.is_null() || empezar(d, NADA, NADA) == 0 {
            return None;
        }
        let (mut cual, mut hay) = (NADA, 0);
        usar(OPENGL);
        if elegir(d, COMO.as_ptr(), &mut cual, 1, &mut hay) != 0 && hay > 0 {
            let c = crear(d, cual, NADA, NADA);
            if !c.is_null() {
                poner(d, NADA, NADA, c);
                poner(d, NADA, NADA, NADA);
                soltar(d, c);
            }
        }
        acabar(d);
    }
    Some(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn uno() -> Pedido {
        Pedido { mostrar: true, rutas: vec!["/con espacio\ny salto".into(), OsStr::from_bytes(b"/raro\xff").into()] }
    }

    #[test]
    fn lo_pedido_llega_igual() {
        assert_eq!(de_bytes(&a_bytes(&uno())), Llega::Abrir(uno()));
        let nada = Pedido { mostrar: false, rutas: vec![] };
        assert_eq!(de_bytes(&a_bytes(&nada)), Llega::Abrir(nada));
        // Otra versión del programa, y otra carpeta personal.
        assert_eq!(de_bytes(b""), Llega::Fuera);
        assert_eq!(de_bytes(b"1 2 3 4\0x\0abrir"), Llega::Fuera);
        let mut otro = programa().into_bytes();
        otro.extend(b"\0/home/otra\0abrir");
        assert_eq!(de_bytes(&otro), Llega::NoVale);
    }

    #[test]
    fn espera_hasta_que_se_pide_o_se_acaba_la_sesion() {
        let d = crate::leer::pruebas::con("fondo", &[]);
        let r = d.join("s");
        let oido = UnixListener::bind(&r).unwrap();
        let (pantalla, compositor) = UnixStream::pair().unwrap();
        let hilo = std::thread::spawn(move || (atender(&oido, &pantalla), atender(&oido, &pantalla)));
        let decir = |b: &[u8]| {
            let mut c = UnixStream::connect(&r).unwrap();
            c.write_all(b).unwrap();
            c.shutdown(Shutdown::Write).unwrap();
            let mut s = String::new();
            c.read_to_string(&mut s).unwrap();
            s
        };
        let mut otro = programa().into_bytes();
        otro.extend(b"\0/home/otra\0abrir");
        assert_eq!(decir(&otro), "");
        assert_eq!(decir(&a_bytes(&uno())), "s");
        drop(compositor);
        assert_eq!(hilo.join().unwrap(), (Some(uno()), None));
        std::fs::remove_dir_all(d).unwrap();
    }
}
