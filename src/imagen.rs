//! De una imagen a sus píxeles: giro de la cámara, perfil de color, animaciones y reducción.

use crate::idioma::t;
use eframe::egui::{Color32, ColorImage};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image, images::ImageRef};
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{
    AnimationDecoder, DynamicImage, Frame, GrayImage, ImageDecoder, ImageFormat, ImageReader, RgbImage,
    metadata::Orientation,
};
use moxcms::{ColorProfile, Layout, TransformOptions};
use rayon::prelude::*;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// Píxeles por lado. Más no caben en una textura de casi ninguna tarjeta, y son 1 GB.
const MAX_LADO: u32 = 16_384;

type Lector = BufReader<File>;

fn abrir(ruta: &Path) -> Result<Lector, String> {
    File::open(ruta).map(BufReader::new).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => t("El archivo ya no está.", "The file is gone.").to_owned(),
        std::io::ErrorKind::PermissionDenied => {
            t("No tienes permiso para leer este archivo.", "You are not allowed to read this file.").to_owned()
        }
        _ => e.to_string(),
    })
}

/// El formato se mira en el contenido: hay muchos PNG que se llaman .jpg.
fn formato(f: &mut Lector) -> Option<ImageFormat> {
    let mut inicio = vec![];
    f.by_ref().take(64).read_to_end(&mut inicio).ok()?;
    f.rewind().ok()?;
    let cual = image::guess_format(&inicio).ok()?;
    use ImageFormat::*;
    [Png, Jpeg, WebP, Bmp, Gif, Tiff, Ico, Qoi, Pnm].contains(&cual).then_some(cual)
}

pub fn leer(ruta: &Path) -> Result<ColorImage, String> {
    let mut f = abrir(ruta)?;
    let Some(cual) = formato(&mut f) else {
        let d = nucleo::archivo::abrir(ruta).map_err(|e| match crate::idioma::espanol() {
            true => e,
            false => "This file is damaged or is not an image that can be opened.".to_owned(),
        })?;
        let pix = d.componer().pixeles();
        return Ok(pixeles([d.w, d.h], pix.as_flattened()));
    };
    let danada = |_| t("La imagen está dañada o incompleta.", "The image is damaged or incomplete.").to_owned();
    let mut dec = ImageReader::with_format(abrir(ruta)?, cual).into_decoder().map_err(danada)?;
    let (w, h) = dec.dimensions();
    if w > MAX_LADO || h > MAX_LADO {
        return Err(match crate::idioma::espanol() {
            true => format!("Mide {w} × {h} píxeles y el máximo es {MAX_LADO} por lado."),
            false => format!("It is {w} × {h} pixels and the limit is {MAX_LADO} per side."),
        });
    }
    let giro = dec.orientation().unwrap_or(Orientation::NoTransforms);
    let perfil = dec.icc_profile().ok().flatten();
    let gris = !dec.color_type().has_color();
    let img = DynamicImage::from_decoder(dec).map_err(danada)?;
    Ok(derecha(img, giro, perfil.filter(|_| !gris)))
}

/// Con el giro y los colores que pide el archivo.
fn derecha(mut img: DynamicImage, giro: Orientation, perfil: Option<Vec<u8>>) -> ColorImage {
    img.apply_orientation(giro);
    let mut img = img.into_rgba8();
    if let Some(p) = perfil {
        a_srgb(&mut img, &p);
    }
    pixeles([img.width() as usize, img.height() as usize], img.as_raw())
}

/// Una foto ya reducida al leerla, y al menos el doble de grande que `lado` para que quede nítida. Es mucho más rápido que
/// leerla entera. `None` si no es un JPEG grande corriente: entonces hay que leerla como todas.
pub fn leer_chica(ruta: &Path, lado: usize) -> Option<ColorImage> {
    let mut f = abrir(ruta).ok()?;
    if formato(&mut f)? != ImageFormat::Jpeg {
        return None;
    }
    let mut dec = ImageReader::with_format(f, ImageFormat::Jpeg).into_decoder().ok()?;
    let (w, h) = dec.dimensions();
    let parte = [8, 4, 2].into_iter().find(|n| w.max(h) / n >= 2 * lado as u32)?;
    let giro = dec.orientation().unwrap_or(Orientation::NoTransforms);
    let perfil = dec.icc_profile().ok().flatten();
    drop(dec);
    let mut dec = jpeg_decoder::Decoder::new(abrir(ruta).ok()?);
    let quiero = [w, h].map(|v| u16::try_from(v.div_ceil(parte)).ok());
    let (w, h) = dec.scale(quiero[0]?, quiero[1]?).ok()?;
    let v = dec.decode().ok()?;
    let (w, h) = (w.into(), h.into());
    match dec.info()?.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => Some(derecha(RgbImage::from_raw(w, h, v)?.into(), giro, perfil)),
        jpeg_decoder::PixelFormat::L8 => Some(derecha(GrayImage::from_raw(w, h, v)?.into(), giro, None)),
        _ => None,
    }
}

pub fn pixeles(size: [usize; 2], rgba: &[u8]) -> ColorImage {
    let v = (rgba.par_chunks_exact(4)).map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3])).collect();
    ColorImage::new(size, v)
}

/// Con `true` si se mueve; entonces es solo el primer cuadro, y los demás salen de `animar`.
pub fn leer_foto(ruta: &Path) -> Result<(ColorImage, bool), String> {
    let mut f = abrir(ruta)?;
    if let Some(cual) = formato(&mut f)
        && let Some(mut cuadros) = animacion(&mut f, cual)
        && let (Some(Ok(uno)), Some(Ok(_))) = (cuadros.next(), cuadros.next())
    {
        let i = uno.into_buffer();
        return Ok((pixeles([i.width() as usize, i.height() as usize], i.as_raw()), true));
    }
    Ok((leer(ruta)?, false))
}

/// Las fotos de móvil y de cámara suelen traer colores más amplios que los de la pantalla.
fn a_srgb(img: &mut image::RgbaImage, perfil: &[u8]) {
    let Ok(de) = ColorProfile::new_from_slice(perfil) else { return };
    let opciones = TransformOptions::default();
    let Ok(cambio) = de.create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, opciones) else {
        return;
    };
    let fila = img.width() as usize * 4;
    img.par_chunks_exact_mut(fila).for_each(|f| {
        let antes = f.to_vec();
        if cambio.transform(&antes, f).is_err() {
            f.copy_from_slice(&antes);
        }
    });
}

type Cuadros<'a> = Box<dyn Iterator<Item = Result<Frame, ()>> + 'a>;

/// Los cuadros de un GIF, un PNG o un WebP animados.
fn animacion<'a>(f: &'a mut Lector, cual: ImageFormat) -> Option<Cuadros<'a>> {
    let f = std::io::BufReader::new(f);
    let cuadros = match cual {
        ImageFormat::Gif => GifDecoder::new(f).ok()?.into_frames(),
        ImageFormat::Png => {
            PngDecoder::new(f).ok().filter(|d| d.is_apng().unwrap_or(false))?.apng().ok()?.into_frames()
        }
        ImageFormat::WebP => WebPDecoder::new(f).ok().filter(|d| d.has_animation())?.into_frames(),
        _ => return None,
    };
    Some(Box::new(cuadros.map(|c| c.map_err(|_| ()))))
}

/// Va leyendo la animación, una vuelta tras otra, a medida que se piden cuadros: nunca hay más de tres en memoria.
pub fn animar(ruta: &Path, avisar: impl Fn() + Send + 'static) -> mpsc::Receiver<(ColorImage, Duration)> {
    let (mandar, recibir) = mpsc::sync_channel(2);
    let ruta = ruta.to_owned();
    std::thread::spawn(move || {
        loop {
            let Ok(mut f) = abrir(&ruta) else { return };
            let Some(cual) = formato(&mut f) else { return };
            let Some(cuadros) = animacion(&mut f, cual) else { return };
            let mut n = 0;
            for c in cuadros.map_while(Result::ok) {
                let (num, den) = c.delay().numer_denom_ms();
                let ms = num as f32 / den.max(1) as f32;
                // Lo mismo que hacen los navegadores con los que no dicen cuánto dura cada cuadro.
                let dura = Duration::from_secs_f32(if ms <= 10.0 { 0.1 } else { ms / 1000.0 });
                let img = c.into_buffer();
                let cuadro = pixeles([img.width() as usize, img.height() as usize], img.as_raw());
                if mandar.send((cuadro, dura)).is_err() {
                    return;
                }
                avisar();
                n += 1;
            }
            if n < 2 {
                return;
            }
        }
    });
    recibir
}

/// Reduce con un filtro bueno. La tarjeta gráfica lo haría al instante, pero deja las líneas finas borrosas o a saltos.
pub fn reducir(de: &ColorImage, size: [usize; 2]) -> Option<ColorImage> {
    let [w, h] = de.resolution().map(|v| v as u32);
    let origen = ImageRef::new(w, h, de.as_raw(), PixelType::U8x4).ok()?;
    let mut destino = Image::new(size[0] as u32, size[1] as u32, PixelType::U8x4);
    let como = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3)).use_alpha(false);
    Resizer::new().resize(&origen, &mut destino, &como).ok()?;
    // El filtro puede pasarse un poco: ningún color puede superar a su opacidad.
    let v = (destino.buffer().par_chunks_exact(4))
        .map(|p| Color32::from_rgba_premultiplied(p[0].min(p[3]), p[1].min(p[3]), p[2].min(p[3]), p[3]))
        .collect();
    Some(ColorImage::new(size, v))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn archivo(nombre: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("filles-{}-{nombre}", std::process::id()))
    }

    #[test]
    fn una_foto_grande_se_reduce_al_leerla() {
        let r = archivo("grande.jpg");
        // Un degradado: si se moviera o se girara, se notaría.
        let i = image::RgbImage::from_fn(1601, 1000, |x, y| image::Rgb([(x / 8) as u8, (y / 4) as u8, 90]));
        i.save(&r).unwrap();
        let chica = leer_chica(&r, 100).unwrap();
        assert_eq!(chica.resolution(), [201, 125]);
        let entera = reducir(&leer(&r).unwrap(), [201, 125]).unwrap();
        let lejos = |a: Color32, b: Color32| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
        assert!((chica.pixels().iter().zip(entera.pixels())).all(|(a, b)| lejos(*a, *b) <= 6));
        // Si ya es pequeña no se gana nada.
        assert!(leer_chica(&r, 500).is_none());
        i.save_with_format(&r, ImageFormat::Png).unwrap();
        assert!(leer_chica(&r, 100).is_none());
        std::fs::remove_file(r).unwrap();
    }

    #[test]
    fn lee_por_el_contenido() {
        let r = archivo("mentira.jpg");
        let mut i = RgbaImage::from_pixel(30, 20, Rgba([255, 0, 0, 255]));
        i.put_pixel(3, 2, Rgba([255, 255, 255, 128]));
        i.save_with_format(&r, ImageFormat::Png).unwrap();
        let f = leer(&r).unwrap();
        assert_eq!(f.resolution(), [30, 20]);
        assert_eq!(f[(0, 0)], Color32::RED);
        assert_eq!(f[(3, 2)].a(), 128);
        std::fs::remove_file(r).unwrap();
    }

    #[test]
    fn endereza_las_fotos_de_movil() {
        use image::ImageEncoder;
        let r = archivo("girada.jpg");
        let mut i = image::RgbImage::from_pixel(40, 16, image::Rgb([0, 0, 0]));
        (0..16).for_each(|y| (0..16).for_each(|x| i.put_pixel(x, y, image::Rgb([255, 255, 255]))));
        let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(File::create(&r).unwrap(), 95);
        // EXIF mínimo: orientación 6, girar a la derecha.
        let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        e.set_exif_metadata(exif.to_vec()).unwrap();
        e.write_image(&i, 40, 16, image::ExtendedColorType::Rgb8).unwrap();
        let f = leer(&r).unwrap();
        assert_eq!(f.resolution(), [16, 40]);
        assert!(f[(8, 4)].r() > 200 && f[(8, 30)].r() < 50);
        std::fs::remove_file(r).unwrap();
    }

    #[test]
    fn lo_danado_da_un_mensaje() {
        let r = archivo("rota.png");
        std::fs::write(&r, b"\x89PNG\r\n\x1a\nbasura").unwrap();
        assert!(leer(&r).is_err());
        std::fs::write(&r, b"hola").unwrap();
        assert!(leer(&r).is_err());
        std::fs::remove_file(&r).unwrap();
        assert!(leer(&r).is_err());
    }

    #[test]
    fn el_perfil_de_color_se_convierte() {
        let p3 = ColorProfile::new_display_p3().encode().unwrap();
        let mut i = RgbaImage::from_pixel(2, 2, Rgba([200, 100, 50, 77]));
        a_srgb(&mut i, &p3);
        let p = i.get_pixel(1, 1).0;
        assert!(p[0] > 205 && p[3] == 77, "{p:?}");
        a_srgb(&mut i, b"no es un perfil");
        assert_eq!(i.get_pixel(1, 1).0, p);
    }

    #[test]
    fn reducir_conserva_los_colores_lisos() {
        let i = ColorImage::filled([301, 200], Color32::from_rgba_unmultiplied(10, 200, 90, 128));
        let r = reducir(&i, [77, 51]).unwrap();
        assert_eq!(r.resolution(), [77, 51]);
        assert!(
            r.pixels().iter().all(|p| p
                .to_array()
                .iter()
                .zip(i.pixels()[0].to_array())
                .all(|(a, b)| a.abs_diff(b) <= 1))
        );
    }
}
