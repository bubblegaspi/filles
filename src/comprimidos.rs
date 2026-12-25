//! Abrir y crear comprimidos. El trabajo lo hace `bsdtar` (libarchive), que sabe de casi todos los formatos y no deja que
//! un archivo se escriba fuera de su carpeta; aquí está cómo se le llama y qué quiso decir cuando falla.

use crate::idioma::t;
use std::ffi::{OsStr, OsString};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// Los que se crean, con lo que se le pide a `bsdtar`. El primero es el de siempre.
const CREA: [(&str, &[&str]); 9] = [
    (".zip", &["--format", "zip"]),
    (".tar.zst", &["--format", "pax", "--zstd", "--options", "zstd:threads=0"]),
    (".tar.xz", &["--format", "pax", "-J", "--options", "xz:threads=0"]),
    (".tar.gz", &["--format", "pax", "-z"]),
    (".tgz", &["--format", "pax", "-z"]),
    (".tar.bz2", &["--format", "pax", "-j"]),
    (".7z", &["--format", "7zip"]),
    (".tar", &["--format", "pax"]),
    (".cbz", &["--format", "zip"]),
];

/// Los demás que se abren.
const ABRE: [&str; 9] = [".rar", ".txz", ".tbz2", ".tbz", ".tzst", ".tar.lz4", ".tar.lzma", ".tar.lz", ".cab"];

/// Un solo archivo comprimido, sin carpeta ni nombre dentro.
const SUELTOS: [&str; 6] = [".gz", ".xz", ".zst", ".bz2", ".lz4", ".lzma"];

fn final_de<'a>(nombre: &str, cuales: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let n = nombre.to_lowercase();
    cuales.filter(|f| n.len() > f.len() && n.ends_with(f)).max_by_key(|f| f.len())
}

/// Si al abrirlo se saca lo que tiene. Un cómic (`.cbz`) tiene su propio programa.
pub fn se_extrae(nombre: &str) -> bool {
    let todos = CREA.iter().map(|x| x.0).filter(|x| *x != ".cbz").chain(ABRE).chain(SUELTOS);
    final_de(nombre, todos).is_some()
}

/// El nombre sin su final: el de la carpeta donde se saca.
pub fn sin_final(nombre: &OsStr) -> OsString {
    let texto = nombre.to_string_lossy();
    let f = final_de(&texto, CREA.iter().map(|x| x.0).chain(ABRE).chain(SUELTOS)).map_or(0, str::len);
    let b = nombre.as_bytes();
    OsStr::from_bytes(&b[..b.len() - f]).to_owned()
}

/// Con el final que diga el nombre; si no dice ninguno, `.zip`.
pub fn con_final(nombre: &str) -> String {
    match final_de(nombre, CREA.iter().map(|x| x.0)) {
        Some(_) => nombre.into(),
        None => format!("{nombre}.zip"),
    }
}

fn programa(cual: &str) -> Command {
    let mut c = Command::new(cual);
    // Con otro idioma cambiarían los errores, y sin UTF-8 se perderían los nombres con acentos.
    c.env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::null());
    c
}

/// Hace falta una contraseña, o la que se dio no es (`mala`).
#[derive(Debug)]
pub struct Clave {
    pub mala: bool,
}

impl std::error::Error for Clave {}

impl std::fmt::Display for Clave {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(t("tiene contraseña", "it has a password"))
    }
}

/// Saca lo de `de` en la carpeta vacía `en`.
pub fn orden_extraer(de: &Path, en: &Path, con_clave: bool) -> Result<Command> {
    let nombre = de.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // De los cifrados, `bsdtar` solo sabe abrir los zip.
    if con_clave && final_de(&nombre, [".zip", ".cbz"].into_iter()).is_none() {
        let mut c = programa("7z");
        let mut a = OsString::from("-o");
        a.push(en);
        c.args(["x", "-y", "-bso0", "-bsp0"]).arg(a).arg("--").arg(de);
        return Ok(c);
    }
    let largo = final_de(&nombre, CREA.iter().map(|x| x.0).chain(ABRE));
    if largo.is_none() && final_de(&nombre, SUELTOS.into_iter()).is_some() {
        let mut c = programa("bsdcat");
        let salida = std::fs::File::create_new(en.join(sin_final(de.file_name().unwrap_or_default())))?;
        c.arg("--").arg(de).stdout(salida);
        return Ok(c);
    }
    let mut c = programa("bsdtar");
    c.args(["-x", "--no-same-owner", "--no-same-permissions", "--no-acls", "--no-xattrs", "--no-fflags"]);
    c.arg("-f").arg(de).arg("-C").arg(en);
    Ok(c)
}

/// Mete lo de `de` en `parte`, con el formato que diga el nombre que tendrá.
pub fn orden_comprimir(de: &[PathBuf], parte: &Path, nombre: &str) -> Command {
    let f = final_de(nombre, CREA.iter().map(|x| x.0)).unwrap_or(".zip");
    let mut c = programa("bsdtar");
    c.args(["-c", "--no-acls", "--no-xattrs", "--no-fflags"]);
    c.args(CREA.iter().find(|x| x.0 == f).map_or(CREA[0].1, |x| x.1)).arg("-f").arg(parte);
    let mut en = None;
    for r in de {
        let (Some(d), Some(n)) = (r.parent(), r.file_name()) else { continue };
        if en != Some(d) {
            c.arg("-C").arg(d);
            en = Some(d);
        }
        // Uno que empiece por «-» o «@» parecería una opción.
        let raro = matches!(n.as_bytes().first(), Some(b'-' | b'@'));
        c.arg(if raro { Path::new(".").join(n).into_os_string() } else { n.to_owned() });
    }
    c
}

/// Lo ejecuta hasta el final, o hasta que `sigue` diga que no. Mientras tanto va llamando a `mirar` con su número. La
/// contraseña se le escribe: en sus argumentos la vería cualquiera.
pub fn correr(mut c: Command, clave: Option<&str>, sigue: &dyn Fn() -> bool, mirar: &mut dyn FnMut(u32)) -> Result<()> {
    let es_7z = c.get_program() == "7z";
    if clave.is_some() {
        c.stdin(Stdio::piped());
    }
    // SAFETY: las dos se pueden llamar entre `fork` y `exec`. Sin terminal no se queda esperando una contraseña, y si
    // esta ventana se muere de golpe, él también.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        })
    };
    let mut p = c.stderr(Stdio::piped()).spawn().map_err(|e| match e.kind() {
        ErrorKind::NotFound if es_7z => {
            Error::other(t("para este hace falta instalar «7zip»", "it needs “7zip” installed"))
        }
        ErrorKind::NotFound => {
            Error::other(t("falta el programa bsdtar (libarchive)", "bsdtar (libarchive) is missing"))
        }
        _ => e,
    })?;
    if let (Some(k), Some(mut e)) = (clave, p.stdin.take()) {
        // Si ya acabó, lo dirá él.
        _ = e.write_all(format!("{k}\n").as_bytes());
    }
    let mut tubo = p.stderr.take();
    // La pide una vez; si la vuelve a pedir es que no era esa, y seguiría así mucho rato.
    let sobra = Arc::new(AtomicBool::new(false));
    let (suyo, caben) = (sobra.clone(), clave.is_some() as usize);
    let errores = std::thread::spawn(move || {
        let (mut v, mut sitio) = (vec![], [0; 4096]);
        while let Some(n) = tubo.as_mut().and_then(|t| t.read(&mut sitio).ok()).filter(|n| *n > 0) {
            // Con una contraseña o un archivo roto puede repetir lo mismo miles de veces.
            if v.len() < 1 << 16 {
                v.extend(&sitio[..n]);
                if String::from_utf8_lossy(&v).matches("Enter passphrase").count() > caben {
                    suyo.store(true, Relaxed);
                }
            }
        }
        String::from_utf8_lossy(&v).into_owned()
    });
    let mut espera = 2;
    let fin = loop {
        if let Some(f) = p.try_wait()? {
            break f;
        }
        let pide = sobra.load(Relaxed);
        if pide || !sigue() {
            _ = p.kill();
            _ = p.wait();
            _ = errores.join();
            return Err(if pide { Error::other(Clave { mala: caben > 0 }) } else { ErrorKind::Interrupted.into() });
        }
        mirar(p.id());
        std::thread::sleep(Duration::from_millis(espera));
        espera = (espera * 2).min(50);
    };
    let e = errores.join().unwrap_or_default();
    if fin.success() { Ok(()) } else { Err(motivo(&e, clave.is_some())) }
}

fn motivo(e: &str, con_clave: bool) -> Error {
    let tiene = |v: &[&str]| v.iter().any(|x| e.contains(x));
    let dice = if tiene(&["No space left"]) {
        return ErrorKind::StorageFull.into();
    } else if tiene(&["passphrase", "ncrypted", "ncryption", "Wrong password"]) {
        return Error::other(Clave { mala: con_clave });
    } else if tiene(&["Unrecognized archive", "mtree"]) {
        t("no es un comprimido, o está dañado", "it is not an archive, or it is damaged")
    } else if tiene(&["runcated", "CRC", "amaged", "orrupt", "nexpected end", "checksum", "ad magic", "nvalid"]) {
        t("está dañado o incompleto", "it is damaged or incomplete")
    } else {
        let l = e.lines().find(|l| !l.contains("delayed from previous")).unwrap_or_default();
        let l = l.trim_start_matches("bsdtar: ").trim_start_matches("bsdcat: ");
        return Error::other(if l.is_empty() { t("no se pudo", "it failed") } else { l }.to_owned());
    };
    Error::other(dice)
}

/// Por dónde va leyendo un archivo ese programa.
pub fn leido_de(pid: u32, archivo: &Path) -> Option<u64> {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    let fd = fds.flatten().find(|f| std::fs::read_link(f.path()).is_ok_and(|r| r == archivo))?.file_name();
    let info = std::fs::read_to_string(format!("/proc/{pid}/fdinfo/{}", fd.to_string_lossy())).ok()?;
    info.lines().find_map(|l| l.strip_prefix("pos:"))?.trim().parse().ok()
}

/// Todo lo que ha leído ese programa.
pub fn leido(pid: u32) -> Option<u64> {
    let io = std::fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
    io.lines().find_map(|l| l.strip_prefix("rchar:"))?.trim().parse().ok()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn se_conocen_por_su_final() {
        assert!(["a.zip", "A.ZIP", "x.tar.gz", "x.rar", "nota.txt.gz"].iter().all(|n| se_extrae(n)));
        assert!(["a.jar", "zip", ".zip", "a.docx", "comic.cbz", "a.iso"].iter().all(|n| !se_extrae(n)));
        assert_eq!(sin_final("fotos.de.2024.tar.xz".as_ref()), "fotos.de.2024");
        assert_eq!(sin_final("nota.txt.gz".as_ref()), "nota.txt");
        assert_eq!(
            (con_final("a.b"), con_final("a.7z"), con_final(".tar")),
            ("a.b.zip".into(), "a.7z".into(), ".tar.zip".into())
        );
    }
}
