//! Las miniaturas, guardadas donde las guardan los demás programas (~/.cache/thumbnails): lo que ya miró Nautilus no
//! se vuelve a hacer, y al revés.

use crate::imagen::{self, pixeles, reducir};
use eframe::egui::ColorImage;
use md5::{Digest, Md5};
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn tiene(tipo: &str) -> bool {
    matches!(tipo.split('/').next(), Some("image" | "video" | "audio")) || tipo == "application/pdf"
}

/// La dirección de un archivo, escrita como la escriben GLib y los demás: de ella sale el nombre de la miniatura.
pub fn direccion(ruta: &Path) -> String {
    format!("file://{}", cifrar(ruta))
}

pub fn cifrar(ruta: &Path) -> String {
    let mut s = String::new();
    for b in ruta.as_os_str().as_bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => s.push(*b as char),
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b'-' | b'.' | b'/' | b':' | b'=' | b'@'
            | b'_' | b'~' => s.push(*b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

fn guardadas() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME").filter(|c| !c.is_empty()).map(PathBuf::from);
    cache.unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".cache")).join("thumbnails")
}

/// Las dos medidas que se usan: 256 y 512 píxeles por lado.
fn clase(lado: usize) -> (&'static str, usize) {
    if lado <= 256 { ("large", 256) } else { ("x-large", 512) }
}

fn segundos(fecha: SystemTime) -> String {
    fecha.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()).to_string()
}

/// La mayor medida con la misma forma que cabe en un cuadro. Nunca amplía.
pub fn caber([w, h]: [usize; 2], lado: usize) -> [usize; 2] {
    let e = (lado as f64 / w.max(h).max(1) as f64).min(1.0);
    [w, h].map(|v| ((v as f64 * e).round() as usize).max(1))
}

fn a_medida(i: ColorImage, lado: usize) -> ColorImage {
    let m = caber(i.resolution(), lado);
    if m == i.resolution() { i } else { reducir(&i, m).unwrap_or(i) }
}

/// La imagen y, si es un vídeo, los segundos que dura.
pub type Mini = (ColorImage, Option<u32>);

/// Se llama desde otro hilo: puede tardar.
pub fn hacer(ruta: &Path, tipo: &str, fecha: Option<SystemTime>, lado: usize) -> Option<Mini> {
    let (clase, grande) = clase(lado);
    let d = guardadas();
    let uri = direccion(ruta);
    let nombre: String = Md5::digest(uri.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let archivo = d.join(clase).join(nombre + ".png");
    let fecha = segundos(fecha?);
    let es_video = tipo.starts_with("video/");
    if let Some((i, mut dura)) = leer(&archivo, &fecha) {
        // Las de otros programas casi nunca lo dicen: se apunta, para no preguntarlo cada vez.
        if es_video && dura.is_none() {
            dura = duracion(ruta);
            if dura.is_some() {
                _ = guardar(&archivo, &i, &uri, &fecha, dura);
            }
        }
        return Some((a_medida(i, lado), dura));
    }
    let entera = match tipo.split('/').next() {
        Some("image") => {
            let leer = || imagen::leer_chica(ruta, grande).map_or_else(|| imagen::leer(ruta), Ok);
            std::panic::catch_unwind(leer).ok()?.ok()?
        }
        Some("video") => {
            let con = "thumbnail=40,";
            cuadro(ruta, &["-ss", "4"], con, grande).or_else(|| cuadro(ruta, &[], "", grande))?
        }
        Some("audio") => cuadro(ruta, &[], "", grande)?,
        _ => pdf(ruta, grande)?,
    };
    let chica = entera.resolution().iter().all(|v| *v <= 256);
    let i = a_medida(entera, grande);
    let dura = if es_video { duracion(ruta) } else { None };
    // Las muy pequeñas se leen tan rápido como su miniatura; y no se hacen miniaturas de las miniaturas.
    if !(tipo.starts_with("image/") && chica) && !ruta.starts_with(&d) {
        _ = guardar(&archivo, &i, &uri, &fecha, dura);
    }
    Some((a_medida(i, lado), dura))
}

/// Como lo llaman todos los que guardan ahí las suyas.
const DURA: &str = "Thumb::Movie::Length";

fn leer(archivo: &Path, fecha: &str) -> Option<Mini> {
    let mut d = png::Decoder::new(BufReader::new(File::open(archivo).ok()?));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut l = d.read_info().ok()?;
    let dato = |k: &str| Some(l.info().uncompressed_latin1_text.iter().find(|x| x.keyword == k)?.text.clone());
    let (de, dura) = (dato("Thumb::MTime")?, dato(DURA).and_then(|s| s.parse().ok()));
    // Puede llevar decimales.
    if de.split('.').next() != Some(fecha) {
        return None;
    }
    let mut v = vec![0; l.output_buffer_size()?];
    let o = l.next_frame(&mut v).ok()?;
    if o.color_type != png::ColorType::Rgba {
        v = v[..o.buffer_size()].chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect();
    }
    Some((pixeles([o.width as usize, o.height as usize], &v), dura))
}

fn guardar(
    archivo: &Path,
    i: &ColorImage,
    uri: &str,
    fecha: &str,
    dura: Option<u32>,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(archivo.parent().ok_or("sin carpeta")?)?;
    // Con otro nombre hasta que esté entera, por si otro programa la lee a la vez.
    let otro = archivo.with_extension(format!("{}.tmp", std::process::id()));
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&otro)?;
    let [w, h] = i.resolution().map(|v| v as u32);
    let mut e = png::Encoder::new(BufWriter::new(f), w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_compression(png::Compression::Fast);
    e.add_text_chunk("Thumb::URI".into(), uri.into())?;
    e.add_text_chunk("Thumb::MTime".into(), fecha.into())?;
    e.add_text_chunk("Software".into(), "Filles".into())?;
    if let Some(s) = dura {
        e.add_text_chunk(DURA.into(), s.to_string())?;
    }
    let v: Vec<u8> = i.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
    let hecho = e.write_header().and_then(|mut e| e.write_image_data(&v).and_then(|()| e.finish()));
    if hecho.is_err() {
        _ = std::fs::remove_file(&otro);
    }
    hecho?;
    Ok(std::fs::rename(otro, archivo)?)
}

/// Lo que dé otro programa por su salida, si acaba a tiempo.
fn salida(programa: &str, argumentos: &[&std::ffi::OsStr]) -> Option<Vec<u8>> {
    let mut c = Command::new("timeout");
    c.args(["20", "nice", programa]).args(argumentos).stdin(Stdio::null()).stderr(Stdio::null());
    Some(c.output().ok()?.stdout)
}

fn imagen_de(programa: &str, argumentos: &[&std::ffi::OsStr]) -> Option<ColorImage> {
    let i = image::load_from_memory(&salida(programa, argumentos)?).ok()?.into_rgba8();
    Some(pixeles([i.width() as usize, i.height() as usize], i.as_raw()))
}

/// Sin «file:», un nombre raro podría parecer una dirección de internet.
fn como_archivo(ruta: &Path) -> std::ffi::OsString {
    let mut de = std::ffi::OsString::from("file:");
    de.push(ruta);
    de
}

fn duracion(ruta: &Path) -> Option<u32> {
    let de = como_archivo(ruta);
    let mut v: Vec<&std::ffi::OsStr> =
        ["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"].map(AsRef::as_ref).to_vec();
    v.push(&de);
    segundos_de(&String::from_utf8(salida("ffprobe", &v)?).ok()?)
}

/// Uno que dura menos de un segundo dura uno; si no se sabe, dice «N/A».
fn segundos_de(s: &str) -> Option<u32> {
    let n: f64 = s.trim().parse().ok()?;
    (n > 0.0).then(|| n.round().max(1.0) as u32)
}

/// Un cuadro de un vídeo, o la portada de una canción.
fn cuadro(ruta: &Path, desde: &[&str], elegir: &str, lado: usize) -> Option<ColorImage> {
    let de = como_archivo(ruta);
    let filtro = format!("{elegir}scale={lado}:{lado}:force_original_aspect_ratio=decrease");
    let mut v: Vec<&std::ffi::OsStr> = ["-v", "error", "-threads", "2"].map(AsRef::as_ref).to_vec();
    v.extend(desde.iter().map(|d| -> &std::ffi::OsStr { d.as_ref() }));
    v.extend(["-i".as_ref(), de.as_os_str()]);
    v.extend(
        ["-an", "-sn", "-frames:v", "1", "-vf", &filtro, "-c:v", "png", "-f", "image2pipe", "-"]
            .map(|a| -> &std::ffi::OsStr { a.as_ref() }),
    );
    imagen_de("ffmpeg", &v)
}

pub fn pdf(ruta: &Path, lado: usize) -> Option<ColorImage> {
    let lado = lado.to_string();
    let v: [&std::ffi::OsStr; 5] =
        ["-png".as_ref(), "-singlefile".as_ref(), "-scale-to".as_ref(), lado.as_ref(), ruta.as_ref()];
    imagen_de("pdftoppm", &v)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use eframe::egui::Color32;

    #[test]
    fn la_direccion_es_la_de_glib() {
        assert_eq!(direccion(Path::new("/a b/ñ[1]#%;(x)=@~.png")), "file:///a%20b/%C3%B1%5B1%5D%23%25%3B(x)=@~.png");
    }

    #[test]
    fn cabe_sin_deformar_ni_ampliar() {
        assert_eq!(caber([1000, 500], 256), [256, 128]);
        assert_eq!(caber([30, 20], 256), [30, 20]);
        assert_eq!(caber([5000, 1], 256), [256, 1]);
    }

    #[test]
    fn se_guarda_y_deja_de_valer_si_cambia_el_archivo() {
        let d = crate::leer::pruebas::con("mini", &[]);
        let r = d.join("x/a.png");
        let mut i = ColorImage::filled([5, 3], Color32::RED);
        i[(1, 1)] = Color32::from_rgba_unmultiplied(0, 255, 0, 100);
        guardar(&r, &i, "file:///x", "123", Some(75)).unwrap();
        let (l, dura) = leer(&r, "123").unwrap();
        assert_eq!(dura, Some(75));
        assert_eq!((l.resolution(), l[(0, 0)], l[(1, 1)].a()), ([5, 3], Color32::RED, 100));
        assert!(leer(&r, "124").is_none());
        assert_eq!(std::fs::read_dir(d.join("x")).unwrap().count(), 1);
        guardar(&r, &i, "file:///x", "123", None).unwrap();
        assert_eq!(leer(&r, "123").unwrap().1, None);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn lo_que_dura_un_video() {
        assert_eq!(["75.4\n", "0.04", "N/A\n", "", "-1"].map(segundos_de), [Some(75), Some(1), None, None, None]);
    }
}
