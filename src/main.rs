mod ajustes;
mod animar;
mod app;
mod arrastre;
mod asomar;
mod comprimidos;
mod cristal;
mod cuadros;
mod dibujos;
mod discos;
mod fichas;
mod fondo;
mod iconos;
mod idioma;
mod imagen;
mod leer;
mod lugares;
mod mandos;
mod marcas;
mod miniaturas;
mod mirar;
mod ordenes;
mod papelera;
mod pestana;
mod programas;
mod servicio;
mod tareas;
mod tema;
mod temas;
mod texto;
mod tipos;
mod video;
mod vista;
mod vistazo;

use eframe::egui::ViewportBuilder;
use fondo::Pedido;
use idioma::t;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Una ruta o una dirección «file://», que es lo que mandan algunos programas.
fn ruta(a: &std::ffi::OsStr) -> PathBuf {
    let dicha = a.to_str().and_then(|s| s.strip_prefix("file://")).map(lugares::descifrar);
    let r = dicha.unwrap_or_else(|| a.into());
    std::path::absolute(&r).unwrap_or(r)
}

fn main() -> eframe::Result {
    let mut rutas: Vec<PathBuf> = vec![];
    let mut mostrar = false;
    for a in std::env::args_os().skip(1) {
        match a.to_str() {
            Some("--version") => {
                println!("filles {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            // Abre donde está cada cosa, y la elige: también las carpetas.
            Some("--mostrar") => mostrar = true,
            Some("--servicio") => {
                if let Err(e) = servicio::atender() {
                    eprintln!("filles: {e}");
                    std::process::exit(1);
                }
                return Ok(());
            }
            // Lo pone el propio Filles si se elige en su menú.
            Some("--espera") => {
                return fondo::esperar().map_or(Ok(()), abrir);
            }
            Some(x) if x.starts_with("--") => {
                println!(
                    "{}",
                    t(
                        "filles [--mostrar] [<carpeta> | <archivo>]...\n\nCada carpeta se abre en una pestaña; un archivo, en la suya. Con --mostrar, las carpetas también se eligen en vez de abrirse. Sin nada, tu carpeta personal.",
                        "filles [--mostrar] [<folder> | <file>]...\n\nEach folder opens in a tab, and a file in its own folder. With --mostrar, folders are selected too instead of opened. With nothing, your home folder.",
                    )
                );
                return Ok(());
            }
            _ => rutas.push(ruta(&a)),
        }
    }
    let pedido = Pedido { mostrar, rutas };
    if fondo::pedir(&pedido) { Ok(()) } else { abrir(pedido) }
}

fn abrir(Pedido { mostrar, mut rutas }: Pedido) -> eframe::Result {
    if rutas.is_empty() {
        rutas.push(lugares::casa());
    }
    let abrir = rutas.into_iter().map(|r| match r.parent().map(Path::to_owned) {
        Some(d) if mostrar || r.exists() && !r.is_dir() => (d, Some(r)),
        _ => (r, None),
    });
    let abrir: Vec<_> = abrir.collect();
    // Crear la ventana es casi todo lo que se tarda en abrir: lo demás se va haciendo a la vez.
    pestana::adelantar(abrir[0].0.clone());
    std::thread::spawn(dibujos::tema);
    std::thread::spawn(|| {
        // Cuando ya se vea esta.
        std::thread::sleep(Duration::from_millis(500));
        fondo::dejar();
    });
    let opciones = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Filles")
            .with_app_id("filles")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([360.0, 260.0]),
        renderer: eframe::Renderer::Glow,
        // Cambiaría algunos colores en 1/255.
        dithering: false,
        ..Default::default()
    };
    eframe::run_native("filles", opciones, Box::new(|cc| Ok(Box::new(app::App::nueva(abrir, cc)))))
}
