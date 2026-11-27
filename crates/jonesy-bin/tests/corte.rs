//! §12.6: un corte de la conexión (SIGHUP) no pierde trabajo. Se lanza el binario real
//! en una terminal virtual, se escribe en el editor y se le manda SIGHUP.
#![cfg(unix)]

use std::path::Path;
use std::time::{Duration, Instant};

use jonesy_core::sesion::Sesion;
use jonesy_core::PosicionDoc;
use jonesy_terminal::Deck;

const FILAS: u16 = 40;
const COLUMNAS: u16 = 120;
const FUENTE: &str = "int main(void) { return 0; }\n";

fn esperar(deck: &mut Deck, que: &str, mut cond: impl FnMut(&mut Deck) -> bool) {
    let fin = Instant::now() + Duration::from_secs(20);
    while !cond(deck) {
        let codigo = deck.codigo_salida();
        assert!(
            codigo.is_none() && Instant::now() < fin,
            "esperando {que}, pid {:?}, código de salida {codigo:?}\nPantalla PTY:\n{}",
            deck.pid(),
            deck.texto(),
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn abrir(dir: &Path, args: &[&str]) -> Deck {
    let estado = dir.join(".estado-usuario");
    let config = dir.join(".config-usuario");
    std::fs::create_dir_all(&estado).unwrap();
    std::fs::write(estado.join("bienvenida-vista"), "").unwrap();
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    Deck::iniciar_con_entorno(
        Some(env!("CARGO_BIN_EXE_jonesy")),
        &args,
        dir,
        FILAS,
        COLUMNAS,
        &[
            ("JONESY_ESTADO", estado.as_os_str()),
            ("JONESY_CONFIG", config.as_os_str()),
        ],
        || {},
    )
    .unwrap()
}

fn doc_abajo(deck: &Deck) -> bool {
    deck.con_pantalla(|pantalla| {
        pantalla
            .rows(0, COLUMNAS)
            .skip(usize::from(FILAS / 2))
            .any(|fila| fila.contains("quick-doc"))
    })
}

/// Escribe al final del archivo y corta la sesión con los cambios todavía sin guardar.
fn cortar(dir: &Path, modo: &str, texto: &str) {
    let mut deck = abrir(dir, &[modo, "main.c"]);
    esperar(&mut deck, "la interfaz", |d| d.texto().contains("int main"));
    deck.escribir(b"\x1b[1;2S").unwrap(); // Shift+F4
    esperar(&mut deck, "quick-doc abajo", |d| doc_abajo(d));
    deck.escribir(b"\x1b[B").unwrap(); // Baja a la línea vacía al final del archivo.
    esperar(&mut deck, "el cursor en la segunda línea", |d| {
        d.texto().contains("Ln 2, Col 1 ")
    });
    deck.escribir(texto.as_bytes()).unwrap();
    esperar(&mut deck, "el texto en el editor", |d| {
        d.texto().contains(texto)
    });
    let pid = deck.pid().expect("pid") as libc::pid_t;
    assert_eq!(
        unsafe { libc::kill(pid, libc::SIGHUP) },
        0,
        "enviar SIGHUP a {pid}: {}",
        std::io::Error::last_os_error()
    );
    terminar(&mut deck, "que jonesy termine después de recibir SIGHUP");
}

fn terminar(deck: &mut Deck, motivo: &str) {
    esperar(deck, motivo, |d| d.codigo_salida().is_some());
    assert_eq!(deck.codigo_salida(), Some(0), "{motivo}\n{}", deck.texto());
}

fn proyecto() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    // Abrir main.c busca la raíz en sus ancestros. El proyecto de prueba tiene su propia raíz.
    std::fs::write(d.path().join(".jonesy.toml"), "").unwrap();
    std::fs::write(d.path().join("main.c"), FUENTE).unwrap();
    d
}

fn verificar_corte(dir: &Path, texto: &str) {
    let estado = dir.join(".jonesy");
    let log = estado.join("telemetry.log");
    let v = jonesy_telemetry::verificar(&log).unwrap();
    assert!(v.integra(), "{:?}", v.error);
    assert!(v.cerrada, "la bitácora termina con SessionEnd");
    let ultima = std::fs::read_to_string(&log).unwrap();
    let ultima = ultima.lines().last().unwrap();
    assert!(ultima.contains("SIGHUP"), "{ultima}");

    let sesion = Sesion::cargar(&estado).expect("sesión guardada");
    let activo = &sesion.archivos[sesion.activo];
    assert_eq!(activo.ruta, "main.c");
    assert_eq!(activo.cursor, FUENTE.len() + texto.len());
    assert!(sesion.quickdoc_visible);
    assert_eq!(sesion.quickdoc_posicion, Some(PosicionDoc::Inferior));
}

fn comprobar_editor(deck: &mut Deck, texto: &str) {
    let cursor = format!("Ln 2, Col {} ", texto.len() + 1);
    esperar(deck, "contenido, cursor y quick-doc restaurados", |d| {
        let pantalla = d.texto();
        pantalla.contains(texto) && pantalla.contains(&cursor) && doc_abajo(d)
    });
}

#[test]
fn fuera_del_examen_deja_copia_de_recuperacion_y_sesion() {
    let d = proyecto();
    let texto = "// QWERTY";
    cortar(d.path(), "--telemetria", texto);
    let original = std::fs::read_to_string(d.path().join("main.c")).unwrap();
    assert!(!original.contains(texto));
    let copia = std::fs::read_to_string(d.path().join(".jonesy/recuperacion/main.c")).unwrap();
    assert!(copia.contains(texto), "{copia}");
    verificar_corte(d.path(), texto);

    let mut deck = abrir(d.path(), &[]);
    esperar(&mut deck, "la opción de recuperar los cambios", |d| {
        d.texto().contains("Recuperar cambios")
    });
    deck.escribir(b"s").unwrap();
    comprobar_editor(&mut deck, texto);
    deck.escribir(b"\x13\x11").unwrap(); // Ctrl+S, Ctrl+Q
    terminar(&mut deck, "salida normal después de recuperar");
    assert!(std::fs::read_to_string(d.path().join("main.c"))
        .unwrap()
        .contains(texto));
}

#[test]
fn en_examen_guarda_los_archivos() {
    let d = proyecto();
    let texto = "// ZXCVB";
    cortar(d.path(), "--exam", texto);
    let guardado = std::fs::read_to_string(d.path().join("main.c")).unwrap();
    assert!(guardado.contains(texto), "{guardado}");
    verificar_corte(d.path(), texto);

    let mut deck = abrir(d.path(), &["--exam"]);
    comprobar_editor(&mut deck, texto);
    deck.escribir(b"\x11").unwrap(); // Ctrl+Q
    terminar(&mut deck, "salida normal del examen reanudado");
}
