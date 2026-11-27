//! Entrega asistida del examen (RF-6.5): selección de archivos, paquete `.tar` con la
//! bitácora sellada y un manifiesto, y su SHA-256.
//!
//! El paquete contiene:
//! - los archivos de la entrega (por defecto `*.c`, `*.h`, `*.md` y el Makefile),
//! - `telemetry.log` (la bitácora, ya cerrada con `SessionEnd`),
//! - `entrega.json`: usuario, momento, resultado de la verificación, último hash de la
//!   cadena de telemetría y el SHA-256 de cada archivo.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context};

use serde::{Deserialize, Serialize};

use crate::proyecto::Proyecto;
use crate::sesion::EstadoExamen;
use crate::sha256_hex;
use crate::verificar_entrega::verificar_con_sha;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchivoEntregado {
    pub ruta: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifiesto {
    pub usuario: String,
    pub momento_unix: u64,
    pub version_jonesy: String,
    pub verificacion: Option<Verificacion>,
    /// Hash del último registro de la telemetría (sella la cadena).
    pub telemetria_ultimo_hash: Option<String>,
    pub telemetria_registros: usize,
    pub archivos: Vec<ArchivoEntregado>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Verificacion {
    pub comando: String,
    pub codigo: Option<i32>,
    /// Últimas líneas de la salida (resumen visible en la entrega).
    pub salida: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paquete {
    pub ruta: PathBuf,
    pub sha256: String,
    pub manifiesto: Manifiesto,
}

/// Coincidencia de un glob simple (`*` y `?`) contra un nombre de archivo o ruta relativa.
pub fn glob(patron: &str, texto: &str) -> bool {
    fn rec(p: &[char], t: &[char]) -> bool {
        match (p.first(), t.first()) {
            (None, None) => true,
            (Some('*'), _) => rec(&p[1..], t) || (!t.is_empty() && t[0] != '/' && rec(p, &t[1..])),
            (Some('?'), Some(c)) if *c != '/' => rec(&p[1..], &t[1..]),
            (Some(a), Some(b)) if a == b => rec(&p[1..], &t[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = patron.chars().collect();
    let t: Vec<char> = texto.chars().collect();
    rec(&p, &t)
}

/// Archivos que forman la entrega, relativos a la raíz y ordenados.
pub fn archivos_de_entrega(p: &Proyecto) -> Vec<String> {
    let patrones: Vec<String> = if p.config.examen.archivos.is_empty() {
        [
            "*.c",
            "*.h",
            "*.md",
            "Makefile",
            "makefile",
            "src/*.c",
            "src/*.h",
            "test/*.c",
            "tests/*.c",
            "include/*.h",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    } else {
        p.config.examen.archivos.clone()
    };
    let mut rels: Vec<String> = p
        .archivos(5000)
        .iter()
        .map(|a| p.relativa(a))
        .chain(p.makefile().map(|m| p.relativa(&m)))
        .filter(|rel| patrones.iter().any(|pat| glob(pat, rel)))
        .collect();
    rels.sort();
    rels.dedup();
    rels
}

/// Registra una entrega sólo después de publicar y verificar el TAR y su hash.
/// El estado de examen es el último archivo que se actualiza y confirma el intento.
pub fn registrar(
    p: &Proyecto,
    estado: &EstadoExamen,
    bitacora: &[u8],
    verificacion: Option<Verificacion>,
    ahora_unix: u64,
) -> anyhow::Result<(Paquete, EstadoExamen)> {
    let dir_estado = p.dir_estado();
    fs::create_dir_all(&dir_estado).context("crear la carpeta de estado del examen")?;
    let _bloqueo = bloquear(&dir_estado).context("reservar la entrega del examen")?;
    ensure!(
        !estado.entregado && !EstadoExamen::cargar(&dir_estado).is_some_and(|e| e.entregado),
        "el examen ya está entregado"
    );
    let sello = jonesy_telemetry::verificar_lector(bitacora).context("leer la bitácora")?;
    if let Some((linea, error)) = sello.error {
        anyhow::bail!("la bitácora está dañada en la línea {linea}: {error}");
    }
    ensure!(
        sello.cerrada && sello.sesiones > 0,
        "la bitácora no tiene una sesión sellada"
    );

    let dir = dir_estado.join("entrega");
    fs::create_dir_all(&dir).context("crear la carpeta de entrega")?;
    limpiar_intento(&dir).context("recuperar el intento anterior")?;
    let usuario = crate::usuario();
    let mut manifiesto = Manifiesto {
        usuario: usuario.clone(),
        momento_unix: ahora_unix,
        version_jonesy: env!("CARGO_PKG_VERSION").into(),
        verificacion,
        telemetria_ultimo_hash: Some(sello.ultimo_hash),
        telemetria_registros: sello.registros as usize,
        archivos: Vec::new(),
    };
    let temporales = tempfile::Builder::new()
        .prefix(".intento-")
        .tempdir_in(&dir)?;
    let mut archivo = tempfile::NamedTempFile::new_in(temporales.path())?;
    {
        let mut tar = tar::Builder::new(archivo.as_file_mut());
        tar.mode(tar::HeaderMode::Deterministic);
        let mut agregar = |nombre: &str, datos: &[u8]| {
            let mut h = tar::Header::new_gnu();
            h.set_size(datos.len() as u64);
            h.set_mode(0o644);
            h.set_mtime(ahora_unix);
            h.set_cksum();
            tar.append_data(&mut h, nombre, datos)
        };
        for rel in archivos_de_entrega(p) {
            let datos = fs::read(p.raiz.join(&rel)).with_context(|| format!("leer {rel}"))?;
            agregar(&format!("entrega/{rel}"), &datos)?;
            manifiesto.archivos.push(ArchivoEntregado {
                ruta: rel,
                bytes: datos.len() as u64,
                sha256: sha256_hex(&datos),
            });
        }
        agregar("telemetry.log", bitacora)?;
        agregar("entrega.json", &serde_json::to_vec_pretty(&manifiesto)?)?;
        tar.finish().context("cerrar el TAR")?;
    }
    archivo.as_file().sync_all().context("sincronizar el TAR")?;
    archivo.rewind()?;
    let mut bytes = Vec::new();
    archivo.read_to_end(&mut bytes)?;
    let sha256 = sha256_hex(&bytes);
    drop(bytes);

    let usuario: String = usuario
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let nombre = format!("entrega-{usuario}-{ahora_unix}.tar");
    let mut ruta = dir.join(&nombre);
    if ruta.exists() || ruta.with_extension("tar.sha256").exists() {
        // Puede haber restos de un intento que se interrumpió antes de confirmar el estado.
        let id = temporales.path().file_name().unwrap().to_string_lossy();
        ruta = dir.join(format!("entrega-{usuario}-{ahora_unix}-{id}.tar"));
    }
    let ruta_sha = ruta.with_extension("tar.sha256");
    let mut sello_archivo = tempfile::NamedTempFile::new_in(temporales.path())?;
    writeln!(
        sello_archivo,
        "{sha256}  {}",
        ruta.file_name().unwrap().to_string_lossy()
    )?;
    sello_archivo
        .as_file()
        .sync_all()
        .context("sincronizar el SHA-256")?;

    let intento = Intento {
        nombre: ruta.file_name().unwrap().to_string_lossy().into_owned(),
        sha256: sha256.clone(),
    };
    crate::buffer::guardar_atomico(&dir.join(INTENTO), &serde_json::to_vec(&intento)?)
        .context("registrar el intento de entrega")?;
    let resultado = (|| -> anyhow::Result<EstadoExamen> {
        #[cfg(unix)]
        File::open(&dir)?
            .sync_all()
            .context("sincronizar el intento de entrega")?;
        sello_archivo
            .persist_noclobber(&ruta_sha)
            .map_err(|e| e.error)
            .context("publicar el SHA-256")?;
        archivo
            .persist_noclobber(&ruta)
            .map_err(|e| e.error)
            .context("publicar el TAR")?;
        let informe = verificar_con_sha(&ruta, true).context("verificar el paquete")?;
        ensure!(
            informe.ok,
            "el paquete no pasó la verificación: {}",
            informe
                .chequeos
                .iter()
                .filter(|c| !c.ok)
                .map(|c| format!("{} ({})", c.nombre, c.detalle))
                .collect::<Vec<_>>()
                .join(", ")
        );
        ensure!(informe.sha256 == sha256, "el hash del TAR publicado cambió");
        #[cfg(unix)]
        File::open(&dir)?
            .sync_all()
            .context("sincronizar la carpeta de entrega")?;

        let mut confirmado = estado.clone();
        confirmado.entregado = true;
        confirmado.paquete = Some(p.relativa(&ruta));
        confirmado.sha256 = Some(sha256.clone());
        confirmado
            .guardar(&dir_estado)
            .context("guardar el estado del examen")?;
        Ok(confirmado)
    })();
    let confirmado = match resultado {
        Ok(confirmado) => {
            // A partir de este punto el estado persistido tiene prioridad sobre el intento.
            let _ = fs::remove_file(dir.join(INTENTO));
            confirmado
        }
        Err(e) => match limpiar_intento(&dir) {
            Ok(()) => return Err(e),
            Err(limpieza) => {
                anyhow::bail!("{e:#}; quedó pendiente limpiar el intento: {limpieza:#}")
            }
        },
    };
    Ok((
        Paquete {
            ruta,
            sha256,
            manifiesto,
        },
        confirmado,
    ))
}

fn bloquear(dir: &Path) -> std::io::Result<File> {
    let mut opciones = OpenOptions::new();
    opciones.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opciones.share_mode(0);
    }
    let archivo = opciones.open(dir.join("entrega.lock"))?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: el descriptor pertenece a un File abierto durante toda la entrega.
        if unsafe { libc::flock(archivo.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(archivo)
}

const INTENTO: &str = ".intento.json";

#[derive(Serialize, Deserialize)]
struct Intento {
    nombre: String,
    sha256: String,
}

/// Deshace sólo publicaciones que coinciden con el intento sin confirmar.
fn limpiar_intento(dir: &Path) -> anyhow::Result<()> {
    let registro = dir.join(INTENTO);
    let datos = match fs::read(&registro) {
        Ok(datos) => datos,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let intento: Intento = serde_json::from_slice(&datos)?;
    let nombre = Path::new(&intento.nombre);
    ensure!(
        nombre.file_name() == Some(nombre.as_os_str())
            && intento.nombre.starts_with("entrega-")
            && intento.nombre.ends_with(".tar"),
        "el intento anterior tiene un nombre inválido"
    );
    let ruta = dir.join(nombre);
    if coincide_archivo(&ruta, |datos| sha256_hex(datos) == intento.sha256)? {
        fs::remove_file(&ruta)?;
    }
    let ruta_sha = ruta.with_extension("tar.sha256");
    let sello = format!("{}  {}\n", intento.sha256, intento.nombre);
    if coincide_archivo(&ruta_sha, |datos| datos == sello.as_bytes())? {
        fs::remove_file(ruta_sha)?;
    }
    fs::remove_file(registro)?;
    Ok(())
}

fn coincide_archivo(ruta: &Path, coincide: impl FnOnce(&[u8]) -> bool) -> std::io::Result<bool> {
    match fs::read(ruta) {
        Ok(datos) => Ok(coincide(&datos)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || ruta.is_dir() => Ok(false),
        Err(e) => Err(e),
    }
}

/// Recorta una salida larga a sus últimas `n` líneas.
pub fn cola(texto: &str, n: usize) -> String {
    let lineas: Vec<&str> = texto.lines().collect();
    lineas[lineas.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("*.c", "main.c"));
        assert!(!glob("*.c", "src/main.c"));
        assert!(glob("src/*.c", "src/main.c"));
        assert!(glob("Makefile", "Makefile"));
        assert!(glob("t?st.c", "test.c"));
        assert!(!glob("*.c", "main.h"));
    }

    #[test]
    fn empaqueta_con_manifiesto_y_hash() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.c"), "int main(void) { return 0; }\n").unwrap();
        std::fs::write(dir.path().join("Makefile"), "all:\n\tgcc main.c\n").unwrap();
        std::fs::write(dir.path().join("notas.txt"), "no va").unwrap();
        std::fs::create_dir(dir.path().join(".jonesy")).unwrap();
        let log = dir.path().join(".jonesy/telemetry.log");
        let t = jonesy_telemetry::Telemetria::abrir(&log).unwrap();
        t.registrar(jonesy_telemetry::TelemetryEvent::SessionStart {
            user: "ana".into(),
            exam_mode: true,
        });
        t.registrar(jonesy_telemetry::TelemetryEvent::SessionEnd {
            reason: "entrega".into(),
        });
        t.cerrar().unwrap();
        let p = Proyecto::abrir(dir.path());
        assert_eq!(
            archivos_de_entrega(&p),
            vec!["Makefile".to_string(), "main.c".to_string()]
        );
        let v = Verificacion {
            comando: "make test".into(),
            codigo: Some(0),
            salida: "ok".into(),
        };
        // Simula un corte después de publicar el SHA-256 y antes de publicar el TAR.
        let entregas = p.dir_estado().join("entrega");
        fs::create_dir(&entregas).unwrap();
        let intento = Intento {
            nombre: "entrega-incompleta-1700000000.tar".into(),
            sha256: sha256_hex(b"paquete incompleto"),
        };
        fs::write(
            entregas.join(INTENTO),
            serde_json::to_vec(&intento).unwrap(),
        )
        .unwrap();
        let anterior = entregas.join(&intento.nombre).with_extension("tar.sha256");
        fs::write(
            &anterior,
            format!("{}  {}\n", intento.sha256, intento.nombre),
        )
        .unwrap();

        let (paq, estado) = registrar(
            &p,
            &EstadoExamen::default(),
            &fs::read(log).unwrap(),
            Some(v),
            1_700_000_000,
        )
        .unwrap();
        assert!(paq.ruta.is_file());
        assert!(!anterior.exists());
        assert!(!entregas.join(INTENTO).exists());
        assert_eq!(EstadoExamen::cargar(&p.dir_estado()), Some(estado));
        assert_eq!(paq.sha256, sha256_hex(&std::fs::read(&paq.ruta).unwrap()));
        let mut nombres: Vec<String> = tar::Archive::new(std::fs::File::open(&paq.ruta).unwrap())
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        nombres.sort();
        assert_eq!(
            nombres,
            [
                "entrega.json",
                "entrega/Makefile",
                "entrega/main.c",
                "telemetry.log"
            ]
        );
        assert!(
            std::fs::read_to_string(paq.ruta.with_extension("tar.sha256"))
                .unwrap()
                .starts_with(&paq.sha256)
        );
    }
}
