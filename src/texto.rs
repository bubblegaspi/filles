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
    fn hoy_y_ayer_se_dicen_asi() {
        let hoy = local(SystemTime::now());
        assert!(escribir_fecha(&hoy, &hoy).contains(t("Hoy", "Today")));
        let mut otro = hoy;
        (otro.tm_year, otro.tm_mon, otro.tm_mday) = (99, 11, 3);
        assert!(escribir_fecha(&otro, &hoy).contains("1999"));
    }
}
