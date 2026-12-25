//! Los discos: cuáles hay, y montarlos o quitarlos. Se leen de donde los apunta el sistema (udev), sin abrirlos ni
//! pedir permiso. De montarlos se encarga udisks, que es quien pide la contraseña si hace falta.

use crate::idioma::{espanol, t};
use std::collections::{BTreeMap, HashMap};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Clone, PartialEq, Debug)]
pub struct Disco {
    pub nombre: String,
    /// `/dev/sdb2`. Lo que no es un disco de verdad (una carpeta de red ya montada) no tiene.
    pub aparato: Option<PathBuf>,
    pub montado: Option<PathBuf>,
    pub formato: String,
    /// De los que se enchufan y se quitan.
    pub usb: bool,
}

/// Lo que se ve de cada montaje: de dónde sale y dónde está.
struct Montaje {
    numero: String,
    origen: PathBuf,
    en: PathBuf,
    formato: String,
}

/// En `mountinfo` los espacios y demás van como `\040`.
fn sin_escapes(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let (b, mut v, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let octal = b.get(i + 1..i + 4).filter(|_| b[i] == b'\\');
        let octal = octal.and_then(|x| u8::from_str_radix(std::str::from_utf8(x).ok()?, 8).ok());
        v.push(octal.unwrap_or(b[i]));
        i += if octal.is_some() { 4 } else { 1 };
    }
    std::ffi::OsString::from_vec(v).into()
}

fn montajes(mountinfo: &str) -> Vec<Montaje> {
    let uno = |l: &str| {
        let (antes, despues) = l.split_once(" - ")?;
        let mut a = antes.split(' ');
        let (numero, en) = (a.nth(2)?.to_owned(), sin_escapes(a.nth(1)?));
        let mut d = despues.split(' ');
        let formato = d.next()?.to_owned();
        Some(Montaje { numero, origen: sin_escapes(d.next()?), en, formato })
    };
    mountinfo.lines().filter_map(uno).collect()
}

/// Donde se montan los que no son del sistema.
fn de_fuera(r: &Path) -> bool {
    r == Path::new("/mnt") || ["/run/media", "/media", "/mnt"].iter().any(|p| r != Path::new(p) && r.starts_with(p))
}

/// En udev lo raro va como `\x20`.
fn etiqueta(s: &str) -> String {
    let (b, mut v, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let par = s.get(i..i + 2).filter(|x| *x == r"\x").and_then(|_| s.get(i + 2..i + 4));
        let par = par.and_then(|x| u8::from_str_radix(x, 16).ok());
        v.push(par.unwrap_or(b[i]));
        i += if par.is_some() { 4 } else { 1 };
    }
    let s = String::from_utf8_lossy(&v);
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_owned()
}

/// «Disco de 931 GB»: con los mismos números que trae la caja.
fn sin_nombre(bytes: u64) -> String {
    let (n, u) = match bytes {
        b if b >= 1_000_000_000_000 => (b as f64 / 1e12, "TB"),
        b if b >= 1_000_000_000 => (b as f64 / 1e9, "GB"),
        b => (b as f64 / 1e6, "MB"),
    };
    let n = if n < 10.0 && u == "TB" { format!("{n:.1}") } else { format!("{n:.0}") };
    let n = n.trim_end_matches(".0");
    if espanol() { format!("Disco de {} {u}", n.replace('.', ",")) } else { format!("{n} {u} disk") }
}

pub fn discos() -> Vec<Disco> {
    let montados = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    leer(Path::new("/run/udev/data"), Path::new("/sys/dev/block"), &montados)
}

fn leer(udev: &Path, bloques: &Path, mountinfo: &str) -> Vec<Disco> {
    let montajes = montajes(mountinfo);
    let mut vistos = vec![];
    let mut v = BTreeMap::new();
    for e in std::fs::read_dir(udev).into_iter().flatten().flatten() {
        let nombre = e.file_name();
        let Some(numero) = nombre.to_str().and_then(|n| n.strip_prefix('b')).filter(|n| n.contains(':')) else {
            continue;
        };
        let texto = std::fs::read(e.path()).unwrap_or_default();
        let texto = String::from_utf8_lossy(&texto);
        let datos: HashMap<_, _> = texto.lines().filter_map(|l| l.strip_prefix("E:")?.split_once('=')).collect();
        let dato = |k: &str| datos.get(k).copied().unwrap_or_default();
        let uevent = std::fs::read_to_string(bloques.join(numero).join("uevent")).unwrap_or_default();
        let Some(suyo) = uevent.lines().find_map(|l| l.strip_prefix("DEVNAME=")) else { continue };
        let aparato = Path::new("/dev").join(suyo);
        // Los cifrados y los lógicos se montan con otro nombre.
        let otro = Path::new("/dev/mapper").join(dato("DM_NAME"));
        let suyos: Vec<_> = (montajes.iter().enumerate())
            .filter(|(_, m)| {
                m.numero == numero || m.origen == aparato || !dato("DM_NAME").is_empty() && m.origen == otro
            })
            .collect();
        let fuera = suyos.iter().find(|(_, m)| de_fuera(&m.en)).map(|(_, m)| m.en.clone());
        vistos.extend(suyos.iter().map(|x| x.0));
        let oculto = dato("UDISKS_IGNORE") == "1" || dato("ID_FS_TYPE") == "squashfs";
        if fuera.is_none() && (dato("ID_FS_USAGE") != "filesystem" || oculto || !suyos.is_empty()) {
            continue;
        }
        let sectores = std::fs::read_to_string(bloques.join(numero).join("size")).unwrap_or_default();
        let nombre = match etiqueta(dato("ID_FS_LABEL_ENC")) {
            n if n.is_empty() => sin_nombre(sectores.trim().parse::<u64>().unwrap_or(0) * 512),
            n => n,
        };
        let (formato, usb) = (dato("ID_FS_TYPE").to_owned(), dato("ID_BUS") == "usb");
        v.insert(aparato.clone(), Disco { nombre, aparato: Some(aparato), montado: fuera, formato, usb });
    }
    let mut v: Vec<_> = v.into_values().collect();
    // Lo que no conoce udev: una carpeta de red, o un teléfono.
    for (i, m) in montajes.into_iter().enumerate() {
        if vistos.contains(&i) || !de_fuera(&m.en) || v.iter().any(|d| d.montado.as_ref() == Some(&m.en)) {
            continue;
        }
        let nombre = m.en.file_name().unwrap_or(m.en.as_os_str()).to_string_lossy().into_owned();
        v.push(Disco { nombre, aparato: None, montado: Some(m.en), formato: m.formato, usb: false });
    }
    v
}

/// Avisa cuando se monta, se quita, se enchufa o se desenchufa algo.
pub fn vigilar(avisar: impl Fn() + Clone + Send + 'static) {
    use rustix::event::{PollFd, PollFlags, poll};
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags as W};
    std::thread::spawn(move || {
        let Ok(montajes) = std::fs::File::open("/proc/self/mountinfo") else { return };
        let udev = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok();
        if let Some(u) = &udev {
            _ = inotify::add_watch(u, "/run/udev/data", W::CREATE | W::DELETE | W::MOVE);
        }
        loop {
            // De los montajes solo avisa de que han cambiado, no hay nada que leer.
            let mut fds = vec![PollFd::new(&montajes, PollFlags::PRI)];
            fds.extend(udev.as_ref().map(|u| PollFd::new(u, PollFlags::IN)));
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(_) => return,
            }
            // Al enchufar algo llegan muchos seguidos.
            std::thread::sleep(Duration::from_millis(150));
            if let Some(u) = &udev {
                let mut sitio = [0u8; 4096];
                while rustix::io::read(u, &mut sitio).is_ok_and(|n| n > 0) {}
            }
            avisar();
        }
    });
}

fn udisks(orden: &str, aparato: &Path) -> Result<(), String> {
    let mut c = Command::new("udisksctl");
    c.arg(orden).arg("-b").arg(aparato).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::null());
    // SAFETY: `setsid` se puede llamar entre `fork` y `exec`. Sin terminal, la contraseña la pide el escritorio.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    let o = c.output().map_err(|_| t("falta el programa udisks2", "udisks2 is not installed").to_owned())?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).into_owned()) }
}

/// Lo que dice udisks, en palabras. Vacío si fue el propio usuario quien lo dejó.
fn motivo(e: &str, formato: &str) -> String {
    let tiene = |v: &[&str]| v.iter().any(|x| e.contains(x));
    if tiene(&["NotAuthorizedDismissed"]) {
        String::new()
    } else if tiene(&["NotAuthorized"]) {
        t("no se dio permiso", "permission was not given").into()
    } else if tiene(&["DeviceBusy", "target is busy"]) {
        t("algún programa lo está usando", "some program is using it").into()
    } else if formato == "ntfs" && tiene(&["wrong fs type", "bad superblock", "dirty", "unclean"]) {
        t(
            "Windows no lo cerró bien. Entra en Windows y apágalo con Mayús pulsada",
            "Windows did not close it properly. Start Windows and shut it down holding Shift",
        )
        .into()
    } else if tiene(&["wrong fs type", "bad superblock"]) {
        t("está dañado o tiene un formato que no se conoce", "it is damaged or has an unknown format").into()
    } else {
        // «Error mounting /dev/x: GDBus.Error:org.…: lo que pasó»
        let l = e.trim().lines().last().unwrap_or_default();
        l.rsplit_once("GDBus.Error:").and_then(|x| x.1.split_once(": ")).map_or(l, |x| x.1).to_owned()
    }
}

fn donde(aparato: &Path) -> Option<PathBuf> {
    discos().into_iter().find(|d| d.aparato.as_deref() == Some(aparato))?.montado
}

/// Dónde quedó montado. Espera a que se escriba la contraseña, así que va en su hilo.
pub fn montar(d: &Disco) -> Result<PathBuf, String> {
    let aparato = d.aparato.as_deref().ok_or_else(String::new)?;
    let hecho = udisks("mount", aparato);
    // Si ya lo estaba, mejor.
    donde(aparato).ok_or_else(|| {
        hecho.err().map_or_else(|| t("no se montó", "it was not mounted").into(), |e| motivo(&e, &d.formato))
    })
}

/// Con `true`, además se apagó y ya se puede desenchufar.
pub fn quitar(d: &Disco) -> Result<bool, String> {
    let aparato = d.aparato.as_deref().ok_or_else(String::new)?;
    let mut hecho = udisks("unmount", aparato);
    // Puede que se estuviera leyendo una miniatura.
    if hecho.as_ref().is_err_and(|e| e.contains("busy")) {
        std::thread::sleep(Duration::from_millis(500));
        hecho = udisks("unmount", aparato);
    }
    if donde(aparato).is_some() {
        return Err(motivo(&hecho.err().unwrap_or_default(), &d.formato));
    }
    // Uno con varias partes no se apaga mientras quede otra en uso: entonces udisks se niega, y está bien.
    Ok(d.usb && udisks("power-off", aparato).is_ok())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::leer::pruebas::con;

    #[test]
    fn se_ven_los_que_se_pueden_montar_y_no_los_del_sistema() {
        let d = con("discos", &[]);
        let (udev, bloques) = (d.join("udev"), d.join("bloques"));
        std::fs::create_dir(&udev).unwrap();
        let poner = |n: &str, aparato: &str, gigas: u64, datos: &str| {
            std::fs::write(udev.join(format!("b{n}")), datos).unwrap();
            std::fs::create_dir_all(bloques.join(n)).unwrap();
            std::fs::write(bloques.join(n).join("uevent"), format!("MAJOR=8\nDEVNAME={aparato}\n")).unwrap();
            std::fs::write(bloques.join(n).join("size"), format!("{}\n", gigas * 1_000_000_000 / 512)).unwrap();
        };
        let fs = "E:ID_FS_USAGE=filesystem\n";
        poner("8:2", "sda2", 500, &format!("{fs}E:ID_FS_TYPE=ext4\n"));
        poner("8:17", "sdb1", 1, &format!("{fs}E:ID_FS_TYPE=vfat\nE:UDISKS_IGNORE=1\n"));
        poner("8:18", "sdb2", 1000, &format!("{fs}E:ID_FS_TYPE=ntfs\nE:ID_FS_LABEL_ENC=Mis\\x20cosas\n"));
        poner("8:34", "sdc2", 999, &format!("{fs}E:ID_FS_TYPE=ntfs\n"));
        poner("8:49", "sdd1", 32, &format!("{fs}E:ID_FS_TYPE=btrfs\nE:ID_BUS=usb\nE:ID_FS_LABEL_ENC=pen\n"));
        poner("8:50", "sdd2", 32, "E:ID_FS_USAGE=other\nE:ID_FS_TYPE=swap\n");
        std::fs::write(udev.join("c1:3"), fs).unwrap();
        let montados = "22 1 8:2 / / rw shared:1 - ext4 /dev/sda2 rw\n\
             23 22 8:2 /x /mnt/dentro\\040x rw - ext4 /dev/otro rw\n\
             30 22 0:44 /sub /run/media/x/pen rw - btrfs /dev/sdd1 rw\n\
             31 22 0:50 / /mnt/red rw - nfs4 casa:/cosas rw\n\
             32 22 0:51 / /run/media rw - tmpfs tmpfs rw\n";
        let sin_x = montados.replace("8:2 /x /mnt/dentro\\040x", "0:9 / /proc/x");
        let v = leer(&udev, &bloques, &sin_x);
        let corto: Vec<_> = v.iter().map(|d| (d.nombre.as_str(), d.montado.as_deref(), d.usb)).collect();
        assert_eq!(corto[0], ("Mis cosas", None, false));
        assert!(corto[1].0.contains("999 GB"), "{corto:?}");
        assert_eq!(corto[2], ("pen", Some(Path::new("/run/media/x/pen")), true));
        assert_eq!(corto[3], ("red", Some(Path::new("/mnt/red")), false));
        assert_eq!((v.len(), &v[3].aparato), (4, &None));
        assert_eq!(montajes(montados)[1].en, Path::new("/mnt/dentro x"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn los_errores_se_entienden() {
        let e = |x: &str| format!("Error mounting /dev/sdb2: GDBus.Error:org.freedesktop.UDisks2.Error.{x}");
        assert_eq!(motivo(&e("NotAuthorizedDismissed: Not authorized"), "ntfs"), "");
        assert!(motivo(&e("Failed: wrong fs type, bad option"), "ntfs").contains("Windows"));
        assert!(!motivo(&e("Failed: wrong fs type, bad option"), "ext4").contains("Windows"));
        assert_eq!(motivo(&e("Failed: algo raro: x"), "ext4"), "algo raro: x");
    }

    #[test]
    fn el_tamano_como_en_la_caja() {
        assert!(sin_nombre(1_000_204_886_016).contains("1 TB"));
        assert!(sin_nombre(999_210_094_592).contains("999 GB"));
        assert!(sin_nombre(64_000_000).contains("64 MB"));
    }
}
