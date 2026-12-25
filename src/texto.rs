//! Cómo se comparan y se escriben los nombres, los tamaños y las fechas.

use crate::idioma::{espanol, t};
use std::time::{SystemTime, UNIX_EPOCH};

/// En minúsculas y sin acentos, para buscar. La ñ se queda.
pub fn plano(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).filter_map(sin_acento).collect()
}

fn sin_acento(c: char) -> Option<char> {
    Some(match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ç' => 'c',
        // Acentos sueltos, como los escriben los nombres que vienen de un Mac. La virgulilla no: haría de la ñ una n.
        '\u{300}' | '\u{301}' | '\u{302}' | '\u{308}' => return None,
        c => c,
    })
}

/// Con lo que se ordena un nombre: «foto 9» va antes que «foto 10», sin mirar mayúsculas ni acentos. Es el nombre letra
/// a letra, pero cada número lleva delante un «0» y cuántas cifras tiene: el más largo es el mayor.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Clave(Vec<u32>);

impl Clave {
    pub fn nueva(nombre: &str) -> Self {
        let n: Vec<char> = plano(nombre).chars().collect();
        let (mut v, mut i) = (Vec::with_capacity(n.len() + 4), 0);
        while i < n.len() {
            let cifras = n[i..].iter().take_while(|c| c.is_ascii_digit()).count();
            if cifras > 0 {
                let ceros = n[i..i + cifras].iter().take_while(|c| **c == '0').count();
                v.extend(['0' as u32, (cifras - ceros) as u32]);
                v.extend(n[i + ceros..i + cifras].iter().map(|c| *c as u32));
                i += cifras;
                continue;
            }
            // La ñ va entre la n y la o.
            match n[i] {
                'ñ' => v.extend(['n' as u32, u32::MAX]),
                c => v.push(c as u32),
            }
            i += 1;
        }
        Self(v)
    }

    /// La de un archivo: su final solo cuenta si lo demás es igual. Así «foto.png» va antes que «foto (2).png».
    pub fn de_archivo(nombre: &str) -> Self {
        let base = crate::tareas::partir(nombre.as_ref()).0.len();
        let (Self(mut v), Self(fin)) = (Self::nueva(&nombre[..base]), Self::nueva(&nombre[base..]));
        v.push(0);
        v.extend(fin);
        Self(v)
    }
}

/// Un nombre sin lo de en medio: el principio, y el final, que suele ser lo que distingue a dos parecidos.
pub fn en_medio(nombre: &str, quedan: usize) -> String {
    let n = nombre.chars().count();
    let fin = (n / 3).min(COLA);
    let principio: String = nombre.chars().take(quedan).collect();
    format!("{}…{}", principio.trim_end(), nombre.chars().skip(n - fin).collect::<String>())
}

/// Lo que se guarda del final: una fecha con su «.png».
const COLA: usize = 14;

/// El nombre más largo que cabe, cortado por el medio. `cabe` se llama pocas veces: va probando por mitades.
pub fn acortado(nombre: &str, cabe: impl Fn(&str) -> bool) -> Option<String> {
    let (mut a, mut b) = (0, nombre.chars().count() * 2 / 3);
    while a < b {
        let medio = (a + b).div_ceil(2);
        if cabe(&en_medio(nombre, medio)) { a = medio } else { b = medio - 1 }
    }
    (a > 2).then(|| en_medio(nombre, a))
}

/// En kB de 1000, como los demás programas de escritorio.
pub fn peso(bytes: u64) -> String {
    let (mut v, mut u) = (bytes as f64, 0);
    while v >= 999.5 && u < 4 {
        (v, u) = (v / 1000.0, u + 1);
    }
    let n = if u == 0 || v >= 99.95 { format!("{v:.0}") } else { format!("{v:.1}") };
    let n = if espanol() { n.replace('.', ",") } else { n };
    format!("{n} {}", ["bytes", "kB", "MB", "GB", "TB"][u])
}

fn local(cuando: SystemTime) -> libc::tm {
    let s = match cuando.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as libc::time_t,
        Err(e) => -(e.duration().as_secs() as libc::time_t),
    };
    // SAFETY: `tm` son números y un puntero que puede ser nulo; `localtime_r` solo escribe en él.
    unsafe {
        let mut r = std::mem::zeroed();
        libc::localtime_r(&s, &mut r);
        r
    }
}

/// En qué parte de la lista va un archivo cuando está ordenada por fechas.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Epoca {
    /// Un reloj mal puesto, o un archivo traído de otro sitio.
    Futuro,
    Hoy,
    Ayer,
    Semana,
    Mes,
    EsteAno,
    Ano(i32),
    Ninguna,
}

/// Cuándo empieza cada una, vistas desde hoy.
pub struct Epocas(Vec<(i64, Epoca)>);

impl Epocas {
    pub fn ahora() -> Self {
        Self::desde(local(SystemTime::now()))
    }

    fn desde(hoy: libc::tm) -> Self {
        // `mktime` arregla solo los días que se salen del mes, y los cambios de hora.
        let empieza = |mes: i32, dia: i32| {
            let mut d = hoy;
            (d.tm_hour, d.tm_min, d.tm_sec, d.tm_isdst) = (0, 0, 0, -1);
            (d.tm_mon, d.tm_mday) = (mes, dia);
            // SAFETY: recibe un `tm` entero y solo escribe en él.
            unsafe { libc::mktime(&mut d) as i64 }
        };
        let (mes, dia) = (hoy.tm_mon, hoy.tm_mday);
        Self(vec![
            (empieza(mes, dia + 1), Epoca::Futuro),
            (empieza(mes, dia), Epoca::Hoy),
            (empieza(mes, dia - 1), Epoca::Ayer),
            // Las semanas empiezan en lunes.
            (empieza(mes, dia - (hoy.tm_wday + 6) % 7), Epoca::Semana),
            (empieza(mes, 1), Epoca::Mes),
            (empieza(0, 1), Epoca::EsteAno),
        ])
    }

    pub fn de(&self, cuando: Option<SystemTime>) -> Epoca {
        let Some(c) = cuando else { return Epoca::Ninguna };
        let s = c.duration_since(UNIX_EPOCH).map_or_else(|e| -(e.duration().as_secs() as i64), |d| d.as_secs() as i64);
        let suya = self.0.iter().find(|x| s >= x.0);
        suya.map_or_else(|| Epoca::Ano(local(c).tm_year + 1900), |x| x.1)
    }
}

impl Epoca {
    pub fn nombre(self) -> String {
        match self {
            Self::Futuro => t("Más adelante", "Later").into(),
            Self::Hoy => t("Hoy", "Today").into(),
            Self::Ayer => t("Ayer", "Yesterday").into(),
            Self::Semana => t("Esta semana", "This week").into(),
            Self::Mes => t("Este mes", "This month").into(),
            Self::EsteAno => t("Este año", "This year").into(),
            Self::Ano(a) => a.to_string(),
            Self::Ninguna => t("Sin fecha", "No date").into(),
        }
    }
}

/// Como la escribe la papelera: 2026-12-25T18:30:05.
pub fn ahora_iso() -> String {
    let d = local(SystemTime::now());
    let (y, m, dia) = (d.tm_year + 1900, d.tm_mon + 1, d.tm_mday);
    format!("{y:04}-{m:02}-{dia:02}T{:02}:{:02}:{:02}", d.tm_hour, d.tm_min, d.tm_sec)
}

pub fn fecha(cuando: SystemTime) -> String {
    escribir_fecha(&local(cuando), &local(SystemTime::now()))
}

fn escribir_fecha(d: &libc::tm, hoy: &libc::tm) -> String {
    const ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let hora = format!("{:02}:{:02}", d.tm_hour, d.tm_min);
    if d.tm_year == hoy.tm_year && d.tm_yday == hoy.tm_yday {
        return format!("{}, {hora}", t("Hoy", "Today"));
    }
    if d.tm_year == hoy.tm_year && d.tm_yday + 1 == hoy.tm_yday {
        return format!("{}, {hora}", t("Ayer", "Yesterday"));
    }
    let mes = (if espanol() { ES } else { EN })[d.tm_mon.clamp(0, 11) as usize];
    format!("{} {mes} {}, {hora}", d.tm_mday, d.tm_year + 1900)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn orden_natural() {
        let bien = [
            "a.jpg",
            "a3.jpg",
            "a10.jpg",
            "Ábaco",
            "b2",
            "b2c",
            "b10",
            "Foto 9.png",
            "foto 010.png",
            "foto.png",
            "nz",
            "ñu",
            "oso",
        ];
        let mut v = bien;
        v.reverse();
        v.sort_by_key(|n| Clave::nueva(n));
        assert_eq!(v, bien);
    }

    #[test]
    fn el_final_de_un_archivo_cuenta_lo_ultimo() {
        let bien = ["a", "costa.jpg", "costa.png", "costa (2).png", "costa (10).png", "costa 3.png", "costas.png"];
        let mut v = bien;
        v.reverse();
        v.sort_by_key(|n| Clave::de_archivo(n));
        assert_eq!(v, bien);
        assert!(Clave::de_archivo("año.tar.gz") < Clave::de_archivo("año 2.zip"));
    }

    #[test]
    fn un_nombre_largo_se_corta_por_el_medio() {
        let n = "captura de pantalla con ñ y un nombre larguísimo 2026-12-25.png";
        let de = |max: usize| acortado(n, |s| s.chars().count() <= max);
        let s = de(30).unwrap();
        assert!(s.starts_with("captura de") && s.ends_with("2026-12-25.png") && s.chars().count() <= 30, "{s}");
        // Si no cabe casi nada, no merece la pena.
        assert_eq!(de(16), None);
    }

    #[test]
    fn plano_quita_acentos_pero_no_la_enye() {
        assert_eq!(plano("Canción de Año NUEVO"), "cancion de año nuevo");
        assert_eq!(plano("cancio\u{301}n"), "cancion");
    }

    #[test]
    fn los_tamanos_cambian_de_unidad() {
        assert_eq!(peso(0), "0 bytes");
        assert_eq!(peso(999), "999 bytes");
        assert_eq!(peso(1500).replace(',', "."), "1.5 kB");
        assert_eq!(peso(123_456_789), "123 MB");
        assert_eq!(peso(999_999).replace(',', "."), "1.0 MB");
    }

    #[test]
    fn cada_fecha_va_en_su_epoca() {
        // Un viernes 25 de diciembre de 2026, a mediodía.
        let mut hoy = local(SystemTime::now());
        (hoy.tm_year, hoy.tm_mon, hoy.tm_mday, hoy.tm_hour, hoy.tm_isdst) = (126, 11, 25, 12, -1);
        let s = |ano: i32, mes: i32, dia: i32, hora: i32| {
            let mut d = hoy;
            (d.tm_year, d.tm_mon, d.tm_mday, d.tm_hour, d.tm_min, d.tm_sec) = (ano - 1900, mes - 1, dia, hora, 0, 0);
            // SAFETY: recibe un `tm` entero y solo escribe en él.
            let s = unsafe { libc::mktime(&mut d) };
            (d, UNIX_EPOCH + std::time::Duration::from_secs(s as u64))
        };
        let e = Epocas::desde(s(2026, 12, 25, 12).0);
        let de = |a, m, d, h| e.de(Some(s(a, m, d, h).1));
        assert_eq!([de(2026, 12, 25, 0), de(2026, 12, 25, 23)], [Epoca::Hoy; 2]);
        assert_eq!([de(2026, 12, 24, 0), de(2026, 12, 24, 23)], [Epoca::Ayer; 2]);
        assert_eq!([de(2026, 12, 21, 0), de(2026, 12, 23, 9)], [Epoca::Semana; 2]);
        assert_eq!([de(2026, 12, 1, 0), de(2026, 12, 20, 23)], [Epoca::Mes; 2]);
        assert_eq!([de(2026, 1, 1, 0), de(2026, 11, 30, 23)], [Epoca::EsteAno; 2]);
        assert_eq!((de(2025, 12, 31, 23), de(2026, 12, 26, 0)), (Epoca::Ano(2025), Epoca::Futuro));
        assert_eq!(e.de(None), Epoca::Ninguna);
        // A principio de año, ayer fue el año pasado.
        let e = Epocas::desde(s(2027, 1, 1, 12).0);
        assert_eq!(e.de(Some(s(2026, 12, 31, 5).1)), Epoca::Ayer);
    }

    #[test]
    fn hoy_y_ayer_se_dicen_asi() {
        let hoy = local(SystemTime::now());
        assert!(escribir_fecha(&hoy, &hoy).contains(t("Hoy", "Today")));
        let mut otro = hoy;
        (otro.tm_year, otro.tm_mon, otro.tm_mday) = (99, 11, 3);
        assert!(escribir_fecha(&otro, &hoy).contains("1999"));
    }
}
