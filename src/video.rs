//! Un vídeo dibujado por libmpv en una textura de la ventana. El motor se crea con el primero y se queda: los demás
//! solo cambian de archivo.

use crate::idioma::t;
use eframe::glow::{self, HasContext};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Arc, Once};

type Puntero = *mut c_void;
type Aviso = extern "C" fn(Puntero);
pub type Buscar = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;
type Avisar = Box<dyn Fn() + Send + Sync>;

#[repr(C)]
struct Parametro {
    tipo: c_int,
    datos: Puntero,
}

#[repr(C)]
struct Evento {
    id: c_int,
    error: c_int,
    respuesta: u64,
    datos: Puntero,
}

#[repr(C)]
struct Propiedad {
    nombre: *const c_char,
    formato: c_int,
    datos: Puntero,
}

#[repr(C)]
struct InicioGl {
    buscar: extern "C" fn(Puntero, *const c_char) -> Puntero,
    datos: Puntero,
}

#[repr(C)]
struct Fbo {
    fbo: c_int,
    ancho: c_int,
    alto: c_int,
    formato: c_int,
}

macro_rules! mpv {
    ($($nombre:ident($($t:ty),*) $(-> $r:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Mpv { $($nombre: unsafe extern "C" fn($($t),*) $(-> $r)?,)* _libreria: libloading::Library }
        impl Mpv {
            fn cargar() -> Result<Self, libloading::Error> {
                // SAFETY: los tipos son los de mpv/client.h y mpv/render.h de la versión 2, que es estable.
                unsafe {
                    let l = libloading::Library::new("libmpv.so.2")?;
                    Ok(Self { $($nombre: *l.get(concat!("mpv_", stringify!($nombre)))?,)* _libreria: l })
                }
            }
        }
    };
}

mpv! {
    create() -> Puntero;
    initialize(Puntero) -> c_int;
    terminate_destroy(Puntero);
    error_string(c_int) -> *const c_char;
    set_option_string(Puntero, *const c_char, *const c_char) -> c_int;
    command_async(Puntero, u64, *const *const c_char) -> c_int;
    observe_property(Puntero, u64, *const c_char, c_int) -> c_int;
    wait_event(Puntero, f64) -> *mut Evento;
    set_wakeup_callback(Puntero, Option<Aviso>, Puntero);
    render_context_create(*mut Puntero, Puntero, *mut Parametro) -> c_int;
    render_context_set_update_callback(Puntero, Option<Aviso>, Puntero);
    render_context_update(Puntero) -> u64;
    render_context_render(Puntero, *mut Parametro) -> c_int;
    render_context_report_swap(Puntero);
    render_context_free(Puntero);
}

const API: c_int = 1;
const INICIO_GL: c_int = 2;
const FBO: c_int = 3;
const VOLTEAR: c_int = 4;
const ESPERAR: c_int = 12;
const SALTAR: c_int = 13;
const SI_O_NO: c_int = 3;
const DECIMAL: c_int = 5;
const EVENTO_FIN: c_int = 7;
const EVENTO_EN_MARCHA: c_int = 21;
const EVENTO_PROPIEDAD: c_int = 22;
const HAY_CUADRO: u64 = 1;

/// Píxeles a partir de los que decodifica la tarjeta gráfica. Arrancarla tarda 150-200 ms, así que se empieza sin ella.
const GRANDE: f32 = 2560.0 * 1440.0;

const OBSERVADAS: [(&CStr, c_int); 6] = [
    (c"time-pos", DECIMAL),
    (c"duration", DECIMAL),
    (c"dwidth", DECIMAL),
    (c"dheight", DECIMAL),
    (c"pause", SI_O_NO),
    (c"mute", SI_O_NO),
];

#[derive(Default)]
pub struct Datos {
    pub segundo: f64,
    pub dura: f64,
    pub medidas: [f32; 2],
    pub pausado: bool,
    pub callado: bool,
    /// De 0 a 100.
    pub volumen: f32,
    /// Ya hay un cuadro de este archivo en la textura.
    pub visible: bool,
    pub fallo: Option<String>,
}

pub struct Video {
    f: Mpv,
    mpv: Puntero,
    dibujo: Puntero,
    gl: Arc<glow::Context>,
    pub textura: glow::Texture,
    fbo: glow::Framebuffer,
    medida: [i32; 2],
    pub datos: Datos,
    en_marcha: bool,
    // Los punteros que tiene mpv apuntan aquí.
    _avisar: Box<Avisar>,
    _buscar: Box<Buscar>,
}

extern "C" fn avisado(datos: Puntero) {
    // SAFETY: `datos` es el `Box<Avisar>` del vídeo, que vive hasta después de quitar los avisos.
    unsafe { (*(datos as *const Avisar))() }
}

extern "C" fn buscar(datos: Puntero, nombre: *const c_char) -> Puntero {
    // SAFETY: `datos` es el `Box<Buscar>` del vídeo y `nombre`, una cadena de mpv.
    unsafe { (*(datos as *const Buscar))(CStr::from_ptr(nombre)) as Puntero }
}

/// Trae libmpv a la memoria en otro hilo (son unos 50 ms), por si se va a ver un vídeo.
pub fn calentar() {
    static UNA_VEZ: Once = Once::new();
    UNA_VEZ.call_once(|| _ = std::thread::spawn(|| Mpv::cargar().map(std::mem::forget)));
}

impl Video {
    /// El contexto de `gl` tiene que estar activo, aquí y en todo lo que dibuja.
    pub fn nuevo(gl: Arc<glow::Context>, buscar_gl: Buscar, avisar: Avisar) -> Result<Self, String> {
        let f = Mpv::cargar().map_err(|_| {
            t("Para ver vídeos hace falta instalar «mpv».", "Install “mpv” to watch videos.").to_owned()
        })?;
        // SAFETY: llamadas a libmpv con punteros válidos; si algo falla se destruye lo creado.
        unsafe {
            // mpv exige que los decimales lleven punto.
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
            let mpv = (f.create)();
            if mpv.is_null() {
                return Err("mpv_create".into());
            }
            for (nombre, valor) in [
                (c"config", c"no"),
                (c"terminal", c"no"),
                (c"load-scripts", c"no"),
                (c"ytdl", c"no"),
                (c"osc", c"no"),
                (c"osd-level", c"0"),
                (c"input-default-bindings", c"no"),
                (c"input-vo-keyboard", c"no"),
                (c"input-media-keys", c"no"),
                (c"audio-client-name", c"Filles"),
                (c"volume-max", c"100"),
                // La portada de una canción ya la pone la miniatura.
                (c"audio-display", c"no"),
                (c"audio-fallback-to-null", c"yes"),
                (c"vo", c"libmpv"),
                (c"idle", c"yes"),
                (c"loop-file", c"inf"),
                (c"keepaspect", c"no"),
                (c"gpu-hwdec-interop", c"no"),
            ] {
                // Una opción que esta versión no tenga no impide seguir.
                (f.set_option_string)(mpv, nombre.as_ptr(), valor.as_ptr());
            }
            let error =
                |que: &str, r: c_int| format!("{que}: {}", CStr::from_ptr((f.error_string)(r)).to_string_lossy());
            let r = (f.initialize)(mpv);
            if r < 0 {
                let e = error("mpv_initialize", r);
                (f.terminate_destroy)(mpv);
                return Err(e);
            }
            let caja_buscar = Box::new(buscar_gl);
            let mut inicio = InicioGl { buscar, datos: &raw const *caja_buscar as Puntero };
            let mut parametros = [
                Parametro { tipo: API, datos: c"opengl".as_ptr() as Puntero },
                Parametro { tipo: INICIO_GL, datos: &raw mut inicio as Puntero },
                Parametro { tipo: 0, datos: std::ptr::null_mut() },
            ];
            let mut dibujo = std::ptr::null_mut();
            let r = (f.render_context_create)(&mut dibujo, mpv, parametros.as_mut_ptr());
            if r < 0 {
                let e = error("mpv_render_context_create", r);
                (f.terminate_destroy)(mpv);
                return Err(e);
            }
            for (i, (p, formato)) in OBSERVADAS.iter().enumerate() {
                (f.observe_property)(mpv, i as u64, p.as_ptr(), *formato);
            }
            let (textura, fbo) = lienzo(&gl)?;
            let avisar = Box::new(avisar);
            let datos = &raw const *avisar as Puntero;
            (f.render_context_set_update_callback)(dibujo, Some(avisado), datos);
            (f.set_wakeup_callback)(mpv, Some(avisado), datos);
            Ok(Self {
                f,
                mpv,
                dibujo,
                gl,
                textura,
                fbo,
                medida: [0, 0],
                datos: Datos::default(),
                en_marcha: false,
                _avisar: avisar,
                _buscar: caja_buscar,
            })
        }
    }

    /// Sin esperar la respuesta: mpv puede estar ocupado y la ventana no debe pararse.
    fn ordenar(&self, orden: &[&CStr]) {
        let v: Vec<_> = orden.iter().map(|o| o.as_ptr()).chain([std::ptr::null()]).collect();
        // SAFETY: lista de cadenas terminada en nulo; mpv la copia.
        unsafe { (self.f.command_async)(self.mpv, 0, v.as_ptr()) };
    }

    pub fn abrir(&mut self, ruta: &Path) {
        let Ok(ruta) = CString::new(ruta.as_os_str().as_bytes()) else { return };
        // Las medidas y el sonido se quedan: mpv solo avisa si cambian.
        (self.datos.visible, self.datos.fallo, self.datos.segundo) = (false, None, 0.0);
        self.en_marcha = false;
        self.ordenar(&[c"set", c"hwdec", c"no"]);
        self.ordenar(&[c"set", c"pause", c"no"]);
        self.ordenar(&[c"loadfile", &ruta]);
    }

    pub fn detener(&mut self) {
        self.datos.visible = false;
        self.en_marcha = false;
        self.ordenar(&[c"stop"]);
    }

    pub fn pausar(&mut self) {
        self.datos.pausado = !self.datos.pausado;
        self.ordenar(&[c"set", c"pause", if self.datos.pausado { c"yes" } else { c"no" }]);
    }

    /// Subirlo o bajarlo quita el silencio: si no, no se oiría el cambio.
    pub fn poner_volumen(&mut self, volumen: f32) {
        self.datos.volumen = volumen.clamp(0.0, 100.0).round();
        if self.datos.callado {
            self.callar();
        }
        let v = CString::new(self.datos.volumen.to_string()).unwrap_or_default();
        self.ordenar(&[c"set", c"volume", &v]);
    }

    pub fn callar(&mut self) {
        self.datos.callado = !self.datos.callado;
        self.ordenar(&[c"set", c"mute", if self.datos.callado { c"yes" } else { c"no" }]);
    }

    pub fn ir_a(&mut self, segundo: f64, exacto: bool) {
        self.datos.segundo = segundo;
        let a = CString::new(format!("{segundo:.3}")).unwrap_or_default();
        self.ordenar(&[c"seek", &a, if exacto { c"absolute+exact" } else { c"absolute+keyframes" }]);
    }

    /// Atiende los avisos de mpv y, si hay un cuadro nuevo o cambió la medida, lo pinta.
    pub fn atender(&mut self, medida: impl FnOnce([f32; 2]) -> [usize; 2]) {
        loop {
            // SAFETY: `mpv` es válido, y el suceso lo es hasta la próxima llamada.
            let e = unsafe { &*(self.f.wait_event)(self.mpv, 0.0) };
            match e.id {
                0 => break,
                EVENTO_EN_MARCHA => self.en_marcha = true,
                EVENTO_FIN if !e.datos.is_null() => {
                    // SAFETY: mpv_event_end_file empieza por dos enteros: motivo y error.
                    let codigo = unsafe { *(e.datos as *const c_int).add(1) };
                    if codigo < 0 {
                        let no = t("No se puede reproducir", "It cannot be played");
                        self.datos.fallo = Some(no.to_owned());
                    }
                }
                EVENTO_PROPIEDAD if !e.datos.is_null() => {
                    // SAFETY: con este suceso, `datos` es un mpv_event_property.
                    let p = unsafe { &*(e.datos as *const Propiedad) };
                    if p.datos.is_null() {
                        continue;
                    }
                    // SAFETY: el formato dice de qué tipo es el valor.
                    let v = unsafe {
                        if p.formato == DECIMAL { *(p.datos as *const f64) } else { *(p.datos as *const c_int) as f64 }
                    };
                    match e.respuesta {
                        0 => self.datos.segundo = v,
                        1 => self.datos.dura = v,
                        2 => self.datos.medidas[0] = v as f32,
                        3 => self.datos.medidas[1] = v as f32,
                        4 => self.datos.pausado = v != 0.0,
                        _ => self.datos.callado = v != 0.0,
                    }
                }
                _ => {}
            }
        }
        // SAFETY: `dibujo` es válido.
        let nuevo = unsafe { (self.f.render_context_update)(self.dibujo) } & HAY_CUADRO != 0;
        if !self.en_marcha || self.datos.medidas.contains(&0.0) {
            if nuevo {
                // Aún puede ser negro o del vídeo de antes. Hay que recogerlo igual, o mpv lo espera 200 ms.
                let mut si: c_int = 1;
                self.render(vec![Parametro { tipo: SALTAR, datos: &raw mut si as Puntero }]);
            }
            return;
        }
        let medida = medida(self.datos.medidas).map(|v| v as i32);
        if nuevo || medida != self.medida || !self.datos.visible {
            self.pintar(medida);
            if !self.datos.visible && self.datos.medidas.iter().product::<f32>() > GRANDE {
                self.ordenar(&[c"set", c"hwdec", c"auto-copy-safe"]);
            }
            self.datos.visible = true;
        }
    }

    fn pintar(&mut self, [ancho, alto]: [i32; 2]) {
        // SAFETY: el contexto está activo.
        unsafe {
            if self.medida != [ancho, alto] {
                self.medida = [ancho, alto];
                self.gl.bind_texture(glow::TEXTURE_2D, Some(self.textura));
                let nada = glow::PixelUnpackData::Slice(None);
                let formato = glow::RGBA8 as i32;
                self.gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    formato,
                    ancho,
                    alto,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    nada,
                );
                self.gl.bind_texture(glow::TEXTURE_2D, None);
            }
        }
        let mut fbo = Fbo { fbo: self.fbo.0.get() as c_int, ancho, alto, formato: 0 };
        let (mut voltear, mut esperar): (c_int, c_int) = (0, 0);
        self.render(vec![
            Parametro { tipo: FBO, datos: &raw mut fbo as Puntero },
            Parametro { tipo: VOLTEAR, datos: &raw mut voltear as Puntero },
            Parametro { tipo: ESPERAR, datos: &raw mut esperar as Puntero },
        ]);
        // SAFETY: igual que arriba.
        unsafe { self.gl.bind_framebuffer(glow::FRAMEBUFFER, None) };
    }

    fn render(&self, parametros: Vec<Parametro>) {
        let nada = Parametro { tipo: 0, datos: std::ptr::null_mut() };
        let mut v: Vec<_> = parametros.into_iter().chain([nada]).collect();
        // SAFETY: el contexto está activo, y los parámetros viven durante la llamada y terminan en 0.
        unsafe {
            (self.f.render_context_render)(self.dibujo, v.as_mut_ptr());
            (self.f.render_context_report_swap)(self.dibujo);
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // SAFETY: con el contexto activo; primero se quitan los avisos y el dibujo, y después mpv.
        // La textura la borra egui, que la tiene registrada.
        unsafe {
            (self.f.set_wakeup_callback)(self.mpv, None, std::ptr::null_mut());
            (self.f.render_context_set_update_callback)(self.dibujo, None, std::ptr::null_mut());
            (self.f.render_context_free)(self.dibujo);
            self.gl.delete_framebuffer(self.fbo);
            (self.f.terminate_destroy)(self.mpv);
        }
    }
}

/// # Safety
/// El contexto de `gl` tiene que estar activo.
unsafe fn lienzo(gl: &glow::Context) -> Result<(glow::Texture, glow::Framebuffer), String> {
    unsafe {
        let textura = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(textura));
        for (que, valor) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, que, valor as i32);
        }
        let nada = glow::PixelUnpackData::Slice(None);
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, 1, 1, 0, glow::RGBA, glow::UNSIGNED_BYTE, nada);
        gl.bind_texture(glow::TEXTURE_2D, None);
        let fbo = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(textura), 0);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        Ok((textura, fbo))
    }
}
