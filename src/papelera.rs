//! La papelera, como la de los demás programas (la norma de freedesktop): los archivos en `files/` y, por cada uno, una
//! nota en `info/` que dice de dónde era. Cada disco tiene la suya, para que borrar nunca sea copiar.

use crate::lugares;
use crate::miniaturas::cifrar;
use crate::texto::ahora_iso;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::ffi::{OsStr, OsString};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Cambia de nombre sin pisar nunca lo que haya en `a`.
pub fn renombrar(de: &Path, a: &Path) -> Result<()> {
    match renameat_with(CWD, de, CWD, a, RenameFlags::NOREPLACE) {
        // Algunos discos no saben hacerlo de una vez: se mira antes.
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) if !hay(a) => std::fs::rename(de, a),
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS) => Err(ErrorKind::AlreadyExists.into()),
        otro => Ok(otro?),
    }
}

/// También cuenta un enlace roto.
pub fn hay(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok()
}

fn disco(ruta: &Path) -> Result<u64> {
    Ok(std::fs::symlink_metadata(ruta)?.dev())
}

fn usuario() -> u32 {
    rustix::process::getuid().as_raw()
}

#[derive(Clone)]
pub struct Papelera {
    casa: PathBuf,
}

impl Papelera {
    pub fn del_usuario() -> Self {
        Self::en(lugares::papelera().parent().map_or_else(PathBuf::new, Path::to_owned))
    }

    pub fn en(casa: PathBuf) -> Self {
        Self { casa }
    }

    /// La crea si aún no está.
    pub fn preparar(&self) -> Result<()> {
        crear(&self.casa)
    }

    /// Manda algo a la papelera de su disco. Devuelve su nota, que sirve para recuperarlo.
    pub fn echar(&self, ruta: &Path) -> Result<PathBuf> {
        let suyo = disco(ruta)?;
        crear(&self.casa)?;
        if self.casa.starts_with(ruta) || ruta.starts_with(&self.casa) {
            return Err(ErrorKind::InvalidInput.into());
        }
        if disco(&self.casa)? == suyo {
            return echar_en(&self.casa, ruta, &cifrar(ruta));
        }
        // En otro disco va en su raíz, y la nota dice el camino desde ahí.
        let dentro = |a: &&Path| disco(a).is_ok_and(|d| d == suyo);
        let raiz = ruta.ancestors().skip(1).take_while(dentro).last().ok_or(ErrorKind::PermissionDenied)?;
        let relativa = cifrar(ruta.strip_prefix(raiz).unwrap_or(ruta));
        let comun = raiz.join(".Trash");
        let vale = std::fs::symlink_metadata(&comun).is_ok_and(|m| m.is_dir() && m.permissions().mode() & 0o1000 != 0);
        if vale && let Ok(info) = echar_en(&comun.join(usuario().to_string()), ruta, &relativa) {
            return Ok(info);
        }
        echar_en(&raiz.join(format!(".Trash-{}", usuario())), ruta, &relativa)
    }

    /// Lo que hay en todas: la tuya y las de los discos montados.
    pub fn todo(&self) -> Vec<PathBuf> {
        let u = usuario();
        let discos: Vec<_> = crate::discos::discos().into_iter().filter_map(|d| d.montado).collect();
        let suyas = discos.iter().flat_map(|d| [d.join(format!(".Trash-{u}")), d.join(format!(".Trash/{u}"))]);
        std::iter::once(self.casa.clone())
            .chain(suyas)
            .filter_map(|r| std::fs::read_dir(r.join("files")).ok())
            .flat_map(|d| d.flatten().map(|e| e.path()))
            .collect()
    }
}

fn crear(raiz: &Path) -> Result<()> {
    for d in ["files", "info"] {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(raiz.join(d))?;
    }
    Ok(())
}

fn echar_en(raiz: &Path, ruta: &Path, escrita: &str) -> Result<PathBuf> {
    crear(raiz)?;
    let nombre = ruta.file_name().ok_or(ErrorKind::InvalidInput)?;
    let nota = format!("[Trash Info]\nPath={escrita}\nDeletionDate={}\n", ahora_iso());
    for n in 1.. {
        let otro = if n == 1 { nombre.to_owned() } else { con_numero(nombre, n) };
        let info = raiz.join("info").join(junto(&otro, ".trashinfo"));
        // La nota va primero y nadie más puede crearla: así el nombre queda reservado.
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            f => f?,
        };
        let hecho = f.write_all(nota.as_bytes()).and_then(|()| renombrar(ruta, &raiz.join("files").join(&otro)));
        match hecho {
            Ok(()) => return Ok(info),
            Err(e) => {
                _ = std::fs::remove_file(&info);
                // Había un archivo sin nota con ese nombre.
                if e.kind() != ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
    unreachable!()
}

fn junto(a: &OsStr, b: &str) -> OsString {
    // Con la nota, el nombre no puede pasar de 255.
    let corto = &a.as_bytes()[..a.len().min(255 - b.len())];
    let mut r = OsStr::from_bytes(corto).to_owned();
    r.push(b);
    r
}

fn con_numero(nombre: &OsStr, n: u32) -> OsString {
    let (base, ext) = crate::tareas::partir(nombre);
    let mut r = OsString::from(base);
    r.push(format!(".{n}"));
    r.push(ext);
    r
}

/// Si está directamente en una papelera, su nota.
pub fn nota_de(archivo: &Path) -> Option<PathBuf> {
    let files = archivo.parent().filter(|p| p.file_name() == Some(OsStr::new("files")))?;
    let info = files.parent()?.join("info").join(junto(archivo.file_name()?, ".trashinfo"));
    info.exists().then_some(info)
}

pub fn archivo_de(nota: &Path) -> Option<PathBuf> {
    Some(nota.parent()?.parent()?.join("files").join(nota.file_stem()?))
}

/// Dónde estaba.
pub fn original(nota: &Path) -> Option<PathBuf> {
    let texto = std::fs::read_to_string(nota).ok()?;
    let ruta = lugares::descifrar(texto.lines().find_map(|l| l.strip_prefix("Path="))?);
    if ruta.is_absolute() {
        return Some(ruta);
    }
    // De la raíz del disco: por encima de `.Trash-1000`, o de `.Trash/1000`.
    let papelera = nota.parent()?.parent()?;
    let comun = papelera.parent().filter(|p| p.file_name() == Some(OsStr::new(".Trash")));
    Some(comun.unwrap_or(papelera).parent()?.join(ruta))
}

/// Borra de verdad, también lo que no tenga permiso de escritura. Sigue si algo falla y devuelve el primer fallo.
pub fn borrar_del_todo(ruta: &Path) -> Result<()> {
    let m = std::fs::symlink_metadata(ruta)?;
    if !m.is_dir() {
        return std::fs::remove_file(ruta);
    }
    if m.permissions().mode() & 0o700 != 0o700 {
        _ = std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(0o700));
    }
    let mut fallo: Option<Error> = None;
    for e in std::fs::read_dir(ruta)?.flatten() {
        if let Err(e) = borrar_del_todo(&e.path()) {
            fallo.get_or_insert(e);
        }
    }
    fallo.map_or_else(|| std::fs::remove_dir(ruta), Err)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::leer::pruebas::con;

    #[test]
    fn va_y_vuelve_aunque_se_repita_el_nombre() {
        let d = con("papelera", &["a ñ.tar.gz", "b/a ñ.tar.gz"]);
        let p = Papelera::en(d.join("basura"));
        let (x, y) = (d.join("a ñ.tar.gz"), d.join("b/a ñ.tar.gz"));
        let (i, j) = (p.echar(&x).unwrap(), p.echar(&y).unwrap());
        assert!(!x.exists() && !y.exists());
        assert_eq!(archivo_de(&j).unwrap(), d.join("basura/files/a ñ.2.tar.gz"));
        assert_eq!((original(&i).unwrap(), original(&j).unwrap()), (x, y));
        assert_eq!(nota_de(&archivo_de(&i).unwrap()), Some(i.clone()));
        assert!(std::fs::read_to_string(i).unwrap().contains("a%20%C3%B1.tar.gz\nDeletionDate=2"));
        // Ni la papelera, ni lo que ya está en ella.
        assert!(p.echar(&d).is_err() && p.echar(&archivo_de(&j).unwrap()).is_err());
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn la_de_otro_disco_guarda_el_camino_desde_su_raiz() {
        let d = con("papelera-disco", &[".Trash-7/files/x", ".Trash/7/files/y", ".Trash/7/info/", ".Trash-7/info/"]);
        std::fs::write(d.join(".Trash-7/info/x.trashinfo"), "[Trash Info]\nPath=dir/x%20y\n").unwrap();
        std::fs::write(d.join(".Trash/7/info/y.trashinfo"), "[Trash Info]\nPath=y\n").unwrap();
        assert_eq!(original(&d.join(".Trash-7/info/x.trashinfo")).unwrap(), d.join("dir/x y"));
        assert_eq!(original(&d.join(".Trash/7/info/y.trashinfo")).unwrap(), d.join("y"));
        borrar_del_todo(&d).unwrap();
    }

    #[test]
    fn renombrar_no_pisa_y_borrar_puede_con_lo_protegido() {
        let d = con("sin-pisar", &["a", "b", "cerrada/dentro/x"]);
        assert_eq!(renombrar(&d.join("a"), &d.join("b")).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert!(d.join("a").exists());
        for c in ["cerrada/dentro", "cerrada"] {
            std::fs::set_permissions(d.join(c), std::fs::Permissions::from_mode(0o500)).unwrap();
        }
        borrar_del_todo(&d).unwrap();
        assert!(!d.exists());
    }
}
