//! Lo que hay en la barra de la izquierda: tus carpetas fijadas (las mismas que en Nautilus), los discos y la papelera.

use crate::dibujos::Que;
use crate::idioma::t;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Lugar {
    pub nombre: String,
    pub ruta: PathBuf,
    /// El del tema del escritorio, como en la cuadrícula.
    pub icono: Que,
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

/// Los discos montados aparte del sistema.
fn discos(montajes: &str) -> Vec<PathBuf> {
    let sitio = |l: &str| Some(l.split(' ').nth(1)?.replace("\\040", " ").replace("\\134", "\\"));
    let de_fuera = |r: &String| ["/run/media/", "/media/", "/mnt/"].iter().any(|p| r.starts_with(p)) || r == "/mnt";
    montajes.lines().filter_map(sitio).filter(de_fuera).map(PathBuf::from).collect()
}

pub fn discos_montados() -> Vec<PathBuf> {
    discos(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default())
}

/// Los grupos de la barra, de arriba abajo.
pub fn lugares() -> Vec<Vec<Lugar>> {
    let nuevo = |nombre: &str, ruta: PathBuf, icono: &[&str]| Lugar {
        nombre: nombre.into(),
        ruta,
        icono: Que::icono(icono, true),
    };
    let suyas = del_usuario();
    let icono = |r: &Path| suyas.iter().find(|x| x.0 == r).map_or("folder", |x| x.1);
    let mut arriba = vec![nuevo(t("Inicio", "Home"), casa(), &["user-home", "folder"])];
    let texto = std::fs::read_to_string(config().join("gtk-3.0/bookmarks")).unwrap_or_default();
    let fijadas = fijadas(&texto).into_iter().filter(|(_, r)| r.is_dir());
    arriba.extend(fijadas.map(|(n, r)| nuevo(&n, r.clone(), &[icono(&r), "folder"])));
    let mut medio = vec![nuevo(t("Sistema", "System"), "/".into(), &["drive-harddisk"])];
    medio.extend(discos_montados().into_iter().map(|r| {
        let n = r.file_name().unwrap_or(r.as_os_str()).to_string_lossy().into_owned();
        nuevo(&n, r, &["drive-removable-media", "drive-harddisk"])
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
    fn solo_los_discos_de_fuera() {
        let v = discos("/dev/a / ext4 rw 0 0\nproc /proc proc rw 0 0\n/dev/b /run/media/x/Mi\\040disco ntfs3 rw 0 0\n");
        assert_eq!(v, [PathBuf::from("/run/media/x/Mi disco")]);
    }

    #[test]
    fn las_carpetas_del_usuario_segun_su_idioma() {
        let texto = "# nota\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\nXDG_DESKTOP_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/m\"\n";
        let v = carpetas_del_usuario(texto, Path::new("/home/x"));
        assert_eq!(v, [("/home/x/Descargas".into(), "folder-download"), ("/m".into(), "folder-music")]);
    }
}
