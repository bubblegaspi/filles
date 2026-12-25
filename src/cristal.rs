//! El fondo borroso de lo que se dibuja encima de los archivos: se copia lo que ya hay en la ventana, se desenfoca y se
//! vuelve a poner con las esquinas redondas. Es un «dual Kawase»: reducir y ampliar varias veces, muy barato.

use eframe::egui::{Color32, PaintCallback, Rect, Shape, Stroke, epaint::RectShape};
use eframe::egui_glow::{CallbackFn, Painter as Pintor};
use eframe::glow::{self, HasContext};
use std::sync::{Arc, Mutex};

/// Cada pasada reduce a la mitad y dobla el desenfoque.
const PASADAS: usize = 4;
/// Píxeles de alrededor que también cuentan, para que el borde no se note.
const ALREDEDOR: i32 = 48;

const VERTICES: &str = "
out vec2 uv;
void main() {
    uv = vec2(float((gl_VertexID & 1) * 2), float(gl_VertexID & 2));
    gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}";

const REDUCIR: &str = "
in vec2 uv;
out vec4 color;
uniform sampler2D de;
uniform vec2 medio;
void main() {
    vec4 s = texture(de, uv) * 4.0;
    s += texture(de, uv - medio) + texture(de, uv + medio);
    s += texture(de, uv + vec2(medio.x, -medio.y)) + texture(de, uv - vec2(medio.x, -medio.y));
    color = s / 8.0;
}";

const AMPLIAR: &str = "
in vec2 uv;
out vec4 color;
uniform sampler2D de;
uniform vec2 medio;
void main() {
    vec4 s = texture(de, uv + vec2(-medio.x * 2.0, 0.0)) + texture(de, uv + vec2(medio.x * 2.0, 0.0));
    s += texture(de, uv + vec2(0.0, medio.y * 2.0)) + texture(de, uv + vec2(0.0, -medio.y * 2.0));
    s += (texture(de, uv + medio) + texture(de, uv - medio)) * 2.0;
    s += (texture(de, uv + vec2(medio.x, -medio.y)) + texture(de, uv - vec2(medio.x, -medio.y))) * 2.0;
    color = s / 12.0;
}";

const PONER: &str = "
out vec4 color;
uniform sampler2D de;
uniform vec4 copia;
uniform vec4 caja;
uniform float redondeo;
uniform float ver;
void main() {
    vec2 q = abs(gl_FragCoord.xy - caja.xy - caja.zw / 2.0) - caja.zw / 2.0 + redondeo;
    float lejos = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - redondeo;
    float a = clamp(0.5 - lejos, 0.0, 1.0) * ver;
    color = vec4(texture(de, (gl_FragCoord.xy - copia.xy) / copia.zw).rgb * a, a);
}";

struct Motor {
    reducir: glow::Program,
    ampliar: glow::Program,
    poner: glow::Program,
    vao: glow::VertexArray,
    /// La copia y cada reducción, de mayor a menor.
    niveles: Vec<(glow::Texture, glow::Framebuffer)>,
}

/// Se crea la primera vez que hace falta. `None` si la tarjeta no pudo: entonces solo se ve el tinte.
#[derive(Clone, Default)]
pub struct Cristal(Arc<Mutex<Option<Option<Motor>>>>);

impl Cristal {
    /// Una caja borrosa, teñida y con borde. `ver` va de 0 a 1 y es solo del desenfoque: lo demás lo pone el pintor.
    pub fn caja(&self, r: Rect, redondeo: f32, tinte: Color32, borde: Color32, ver: f32) -> Shape {
        let motor = self.0.clone();
        let dibujar = move |info: eframe::egui::PaintCallbackInfo, p: &Pintor| {
            let mut m = motor.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: egui llama aquí con su contexto activo, y después vuelve a poner su estado.
            unsafe {
                let gl = p.gl();
                if let Some(m) = m.get_or_insert_with(|| Motor::nuevo(gl).ok()) {
                    let v = info.viewport_in_pixels();
                    let caja = [v.left_px, v.from_bottom_px, v.width_px, v.height_px];
                    m.dibujar(p, caja, info.screen_size_px, redondeo * info.pixels_per_point, ver);
                }
            }
        };
        let borroso = PaintCallback { rect: r, callback: Arc::new(CallbackFn::new(dibujar)) };
        let encima = RectShape::filled(r, redondeo, tinte);
        let raya = Stroke::new(1.0, borde);
        let raya = RectShape::stroke(r, redondeo, raya, eframe::egui::StrokeKind::Inside);
        Shape::Vec(vec![Shape::Callback(borroso), encima.into(), raya.into()])
    }
}

impl Motor {
    /// # Safety
    /// El contexto tiene que estar activo.
    unsafe fn nuevo(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let niveles = (0..=PASADAS).map(|_| {
                let t = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                for (que, valor) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, que, valor as i32);
                }
                Ok((t, gl.create_framebuffer()?))
            });
            Ok(Self {
                niveles: niveles.collect::<Result<_, String>>()?,
                reducir: programa(gl, REDUCIR)?,
                ampliar: programa(gl, AMPLIAR)?,
                poner: programa(gl, PONER)?,
                vao: gl.create_vertex_array()?,
            })
        }
    }

    /// # Safety
    /// El contexto del pintor tiene que estar activo.
    unsafe fn dibujar(&self, p: &Pintor, caja: [i32; 4], [ancho, alto]: [u32; 2], redondeo: f32, ver: f32) {
        let gl = p.gl();
        let (x0, y0) = ((caja[0] - ALREDEDOR).max(0), (caja[1] - ALREDEDOR).max(0));
        let x1 = (caja[0] + caja[2] + ALREDEDOR).min(ancho as i32);
        let y1 = (caja[1] + caja[3] + ALREDEDOR).min(alto as i32);
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 {
            return;
        }
        let medida = |n: usize| [(w >> n).max(1), (h >> n).max(1)];
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(Some(self.vao));
            for (n, (textura, fbo)) in self.niveles.iter().enumerate() {
                let [w, h] = medida(n);
                gl.bind_texture(glow::TEXTURE_2D, Some(*textura));
                if n == 0 {
                    gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8, x0, y0, w, h, 0);
                    continue;
                }
                let nada = glow::PixelUnpackData::Slice(None);
                let formato = glow::RGBA8 as i32;
                gl.tex_image_2d(glow::TEXTURE_2D, 0, formato, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, nada);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(*fbo));
                let (donde, tipo) = (glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D);
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, donde, tipo, Some(*textura), 0);
            }
            let bajada = (0..PASADAS).map(|n| (n, n + 1, self.reducir));
            let subida = (1..PASADAS).rev().map(|n| (n + 1, n, self.ampliar));
            for (de, a, programa) in bajada.chain(subida) {
                let ([w, h], [dw, dh]) = (medida(a), medida(de));
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.niveles[a].1));
                gl.viewport(0, 0, w, h);
                gl.use_program(Some(programa));
                gl.bind_texture(glow::TEXTURE_2D, Some(self.niveles[de].0));
                let medio = gl.get_uniform_location(programa, "medio");
                gl.uniform_2_f32(medio.as_ref(), 0.5 / dw as f32, 0.5 / dh as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, p.intermediate_fbo());
            gl.viewport(caja[0], caja[1], caja[2], caja[3]);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.poner));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.niveles[1].0));
            let en = |nombre| gl.get_uniform_location(self.poner, nombre);
            let [cx, cy, cw, ch] = caja.map(|v| v as f32);
            gl.uniform_4_f32(en("copia").as_ref(), x0 as f32, y0 as f32, w as f32, h as f32);
            gl.uniform_4_f32(en("caja").as_ref(), cx, cy, cw, ch);
            gl.uniform_1_f32(en("redondeo").as_ref(), redondeo);
            gl.uniform_1_f32(en("ver").as_ref(), ver);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
        }
    }
}

/// # Safety
/// El contexto tiene que estar activo.
unsafe fn programa(gl: &glow::Context, pixeles: &str) -> Result<glow::Program, String> {
    unsafe {
        let version = match gl.version().is_embedded {
            true => "#version 300 es\nprecision highp float;\n",
            false => "#version 330\n",
        };
        let p = gl.create_program()?;
        for (tipo, texto) in [(glow::VERTEX_SHADER, VERTICES), (glow::FRAGMENT_SHADER, pixeles)] {
            let s = gl.create_shader(tipo)?;
            gl.shader_source(s, &format!("{version}{texto}"));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(gl.get_shader_info_log(s));
            }
            gl.attach_shader(p, s);
            gl.delete_shader(s);
        }
        gl.link_program(p);
        if gl.get_program_link_status(p) { Ok(p) } else { Err(gl.get_program_info_log(p)) }
    }
}
