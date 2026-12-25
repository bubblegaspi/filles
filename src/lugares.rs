//! Lo que hay en la barra de la izquierda: tus carpetas fijadas (las mismas que en Nautilus), los discos y la papelera.

use crate::dibujos::Que;
use crate::discos::{Disco, discos};
use crate::idioma::t;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Lugar {
    pub nombre: String,
    pub ruta: PathBuf,
    /// El del tema del escritorio, como en la cuadrícula.
    pub icono: Que,
    /// Si es un disco. Sin montar, `ruta` es la del aparato, que solo sirve para distinguirlo.
    pub disco: Option<Disco>,
    /// De las que se ponen y se quitan.
    pub fijada: bool,
    /// Lo que queda libre y lo que cabe, si es un disco montado.
    pub cabe: Option<(u64, u64)>,
}

/// Lo que queda libre y lo que cabe en el disco de una carpeta.
pub fn espacio(ruta: &Path) -> Option<(u64, u64)> {
    let s = rustix::fs::statvfs(ruta).ok()?;
    (s.f_blocks > 0).then(|| (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
}

/// Cuál de esos sitios es la carpeta que se ve o, si no es ninguno, el más cercano de los que la tienen dentro.
pub fn cercano<'a>(sitios: impl Iterator<Item = &'a Path>, aqui: &Path) -> Option<usize> {
    let dentro = sitios.enumerate().filter(|(_, r)| aqui.starts_with(r));
    // Si hay dos iguales, el de más arriba.
    dentro.min_by_key(|(_, r)| std::cmp::Reverse(r.components().count())).map(|x| x.0)
}

pub fn casa() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| "/".into())
}

fn config() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").filter(|c| !c.is_empty()).map_or_else(|| casa().join(".config"), PathBuf::from)
}

pub fn papelera() -> PathBuf {
    let datos = std::env::var_os("XDG_DATA_HOME").filter(|c| !c.is_empty()).map(PathBuf::from);
    datos.unwrap_or_else(|| casa().join(".local/share")).join("Trash/files")
}

/// Descargas, Imágenes y demás, que en cada idioma se llaman distinto, con el nombre de su icono.
pub fn del_usuario() -> Vec<(PathBuf, &'static str)> {
    let texto = std::fs::read_to_string(config().join("user-dirs.dirs")).unwrap_or_default();
    let mut v = carpetas_del_usuario(&texto, &casa());
    v.push((casa(), "user-home"));
    v.extend(POR_NOMBRE.iter().map(|(n, icono)| (casa().join(n), *icono)));
    v
}

/// Las que mucha gente tiene en su carpeta personal, y que casi todos los temas saben dibujar.
const POR_NOMBRE: [(&str, &str); 12] = [
    ("juegos", "folder-games"),
    ("Juegos", "folder-games"),
    ("games", "folder-games"),
    ("Games", "folder-games"),
    ("proyectos", "folder-projects"),
    ("Proyectos", "folder-projects"),
    ("projects", "folder-projects"),
    ("Projects", "folder-projects"),
    ("fondos", "folder-image"),
    ("Fondos", "folder-image"),
    ("wallpapers", "folder-image"),
    ("Wallpapers", "folder-image"),
];

fn carpetas_del_usuario(texto: &str, casa: &Path) -> Vec<(PathBuf, &'static str)> {
    const CUALES: [(&str, &str); 8] = [
        ("DOWNLOAD", "folder-download"),
        ("PICTURES", "folder-pictures"),
        ("MUSIC", "folder-music"),
        ("VIDEOS", "folder-videos"),
        ("DOCUMENTS", "folder-documents"),
        ("DESKTOP", "user-desktop"),
        ("TEMPLATES", "folder-templates"),
        ("PUBLICSHARE", "folder-publicshare"),
    ];
    let una = |l: &str| {
        let (k, v) = l.trim().strip_prefix("XDG_")?.split_once("_DIR=")?;
        let v = v.trim_matches('"');
        let ruta = v.strip_prefix("$HOME").map_or_else(|| v.into(), |r| casa.join(r.trim_matches('/')));
        let icono = CUALES.iter().find(|c| c.0 == k)?.1;
        (ruta != casa).then_some((ruta, icono))
    };
    texto.lines().filter_map(una).collect()
}

/// `%20` y demás.
pub fn descifrar(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let (b, mut v, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let par = b.get(i + 1..i + 3).and_then(|x| u8::from_str_radix(std::str::from_utf8(x).ok()?, 16).ok());
        let par = par.filter(|_| b[i] == b'%');
        v.push(par.unwrap_or(b[i]));
        i += if par.is_some() { 3 } else { 1 };
    }
    std::ffi::OsString::from_vec(v).into()
}

/// Las del archivo que comparten Nautilus y los demás programas de GTK. Las de red no.
fn fijadas(texto: &str) -> Vec<(String, PathBuf)> {
    let una = |l: &str| {
        let (dir, nombre) = l.trim().split_once(' ').unwrap_or((l.trim(), ""));
        let ruta = descifrar(dir.strip_prefix("file://")?);
        let suyo = || ruta.file_name().unwrap_or(ruta.as_os_str()).to_string_lossy().into_owned();
        Some((if nombre.is_empty() { suyo() } else { nombre.to_owned() }, ruta))
    };
    texto.lines().filter_map(una).collect()
}

/// El mismo archivo con una carpeta más, al final, o sin ella. Lo demás, aunque no se entienda, se queda como está.
fn con_otra(texto: &str, ruta: &Path, si: bool) -> String {
    let es = |l: &&str| fijadas(l).first().is_some_and(|x| x.1 == ruta);
    let mut v: Vec<String> = texto.lines().filter(|l| si || !es(l)).map(|l| format!("{l}\n")).collect();
    if si && !texto.lines().any(|l| es(&l)) {
        v.push(format!("{}\n", crate::miniaturas::direccion(ruta)));
    }
    v.concat()
}

/// Pone o quita una carpeta de la barra, también para Nautilus y los demás.
pub fn fijar(ruta: &Path, si: bool) -> std::io::Result<()> {
    let r = config().join("gtk-3.0/bookmarks");
    // Puede ser un enlace a otra parte: se cambia lo de allí, y no el enlace.
    let r = std::fs::canonicalize(&r).unwrap_or(r);
    let texto = match std::fs::read_to_string(&r) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        leido => leido?,
    };
    let nuevo = con_otra(&texto, ruta, si);
    if nuevo == texto {
        return Ok(());
    }
    if let Some(d) = r.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Entero o nada: si se corta a medias, queda el de antes.
    let otro = r.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&otro, nuevo).and_then(|()| std::fs::rename(&otro, &r)).inspect_err(|_| {
        _ = std::fs::remove_file(&otro);
    })
}

/// Los grupos de la barra, de arriba abajo.
pub fn lugares() -> Vec<Vec<Lugar>> {
    let nuevo = |nombre: &str, ruta: PathBuf, icono: &[&str]| Lugar {
        nombre: nombre.into(),
        ruta,
        icono: Que::icono(icono, true),
        disco: None,
        fijada: false,
        cabe: None,
    };
    let suyas = del_usuario();
    let icono = |r: &Path| suyas.iter().find(|x| x.0 == r).map_or("folder", |x| x.1);
    let mut arriba = vec![nuevo(t("Inicio", "Home"), casa(), &["user-home", "folder"])];
    let texto = std::fs::read_to_string(config().join("gtk-3.0/bookmarks")).unwrap_or_default();
    let fijadas = fijadas(&texto).into_iter().filter(|(_, r)| r.is_dir());
    arriba.extend(fijadas.map(|(n, r)| Lugar { fijada: true, ..nuevo(&n, r.clone(), &[icono(&r), "folder"]) }));
    let sistema = nuevo(t("Sistema", "System"), "/".into(), &["drive-harddisk"]);
    let mut medio = vec![Lugar { cabe: espacio(Path::new("/")), ..sistema }];
    medio.extend(discos().into_iter().filter_map(|d| {
        let icono = if d.usb { "drive-removable-media" } else { "drive-harddisk" };
        let ruta = d.montado.clone().or(d.aparato.clone())?;
        // Una carpeta de red puede tardar en contestar, y esto se mira al dibujar.
        let cabe = d.montado.as_deref().filter(|_| d.aparato.is_some()).and_then(espacio);
        Some(Lugar { disco: Some(d.clone()), cabe, ..nuevo(&d.nombre, ruta, &[icono, "drive-harddisk"]) })
    }));
    let llena = std::fs::read_dir(papelera()).is_ok_and(|mut d| d.next().is_some());
    let papelera = nuevo(
        t("Papelera", "Trash"),
        papelera(),
        if llena { &["user-trash-full", "user-trash"] } else { &["user-trash"] },
    );
    vec![arriba, medio, vec![papelera]]
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_las_fijadas() {
        let v = fijadas("file:///home/x/M%C3%BAsica Mi música\nsftp://otro/x\nfile:///home/x/con%20espacio\n\n");
        assert_eq!(v[0], ("Mi música".into(), "/home/x/Música".into()));
        assert_eq!(v[1], ("con espacio".into(), "/home/x/con espacio".into()));
        assert_eq!(v.len(), 2);
        assert_eq!(descifrar("100%"), Path::new("100%"));
    }

    #[test]
    fn se_fijan_y_se_quitan_sin_tocar_las_demas() {
        let antes = "file:///home/x/M%C3%BAsica Mi música\nsftp://otro/x\nfile:///b\n";
        let r = Path::new("/home/x/con espacio");
        let con = con_otra(antes, r, true);
        assert_eq!(con, format!("{antes}file:///home/x/con%20espacio\n"));
        assert_eq!(con_otra(&con, r, true), con);
        assert_eq!(con_otra(&con, r, false), antes);
        // También una con otro nombre, o sin el salto del final.
        assert_eq!(con_otra(antes, Path::new("/home/x/Música"), false), "sftp://otro/x\nfile:///b\n");
        assert_eq!(con_otra("file:///b", Path::new("/c"), true), "file:///b\nfile:///c\n");
    }

    #[test]
    fn se_sabe_cual_es_el_sitio_mas_cercano() {
        let v = ["/home/x", "/home/x/Fotos", "/home/x/Fotos", "/", "/mnt/otro"];
        let de = |r: &str| cercano(v.iter().map(Path::new), Path::new(r));
        assert_eq!(de("/home/x/Fotos/2026/mar"), Some(1));
        assert_eq!(de("/home/x/Fotos de antes"), Some(0));
        assert_eq!((de("/usr"), de("/mnt/otro")), (Some(3), Some(4)));
        assert_eq!(cercano(std::iter::empty(), Path::new("/")), None);
    }

    #[test]
    fn las_carpetas_del_usuario_segun_su_idioma() {
        let texto = "# nota\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\nXDG_DESKTOP_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/m\"\n";
        let v = carpetas_del_usuario(texto, Path::new("/home/x"));
        assert_eq!(v, [("/home/x/Descargas".into(), "folder-download"), ("/m".into(), "folder-music")]);
    }
}
