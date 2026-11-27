//! Pruebas de la aplicación sin terminal: TestBackend + eventos sintéticos.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use jonesy_tui::app::{Foco, Modal, PanelCerrable, Pestana};
use jonesy_tui::sistema::Aviso;
use jonesy_tui::{App, Opciones};
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;

fn proyecto(archivos: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (n, c) in archivos {
        let p = dir.path().join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, c).unwrap();
    }
    dir
}

/// Estado del usuario (proyectos recientes, bienvenida vista) en un directorio propio de
/// las pruebas, para no tocar el real.
///
/// Las variables se fijan una sola vez: son del proceso y las pruebas corren en paralelo, así
/// que volver a fijarlas en cada una pisaba el directorio propio de la de la bienvenida.
fn estado_de_prueba() {
    static ESTADO: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    ESTADO.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        std::env::set_var("JONESY_ESTADO", d.path());
        // Sin las preferencias ni los manifiestos de integraciones de quien corre las pruebas.
        std::env::set_var("JONESY_CONFIG", d.path().join("config"));
        d
    });
}

/// `JONESY_ESTADO` es del proceso y las pruebas corren en paralelo: las que la cambian se turnan.
/// Si no, la de la bienvenida guardaba su marca en un directorio y la buscaba en el de otra prueba.
fn entorno_exclusivo() -> std::sync::MutexGuard<'static, ()> {
    static ENTORNO: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ENTORNO.lock().unwrap_or_else(|e| e.into_inner())
}

fn app(dir: &Path, examen: bool) -> (App, Receiver<Aviso>) {
    estado_de_prueba();
    let (tx, rx) = channel();
    let op = Opciones {
        raiz: dir.to_path_buf(),
        archivos: vec![],
        examen,
        ascii: false,
        telemetria: false,
        bienvenida: false,
        simulacro: None,
    };
    (App::nueva(op, tx), rx)
}

fn pantalla(app: &mut App, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| jonesy_tui::dibujo::dibujar(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn tecla(app: &mut App, code: KeyCode, m: KeyModifiers) {
    app.evento(Event::Key(KeyEvent::new(code, m)));
}

fn escribir(app: &mut App, s: &str) {
    for c in s.chars() {
        tecla(app, KeyCode::Char(c), KeyModifiers::NONE);
    }
}

/// Procesa avisos hasta que `cond` se cumpla (o 90 s).
#[allow(dead_code)]
fn esperar(app: &mut App, rx: &Receiver<Aviso>, mut cond: impl FnMut(&App) -> bool) {
    let fin = Instant::now() + Duration::from_secs(90);
    while !cond(app) {
        assert!(
            Instant::now() < fin,
            "tiempo agotado esperando la condición: mensaje={:?}, pestana={:?}, diags={:?}, deck_salida={:?}",
            app.mensaje,
            app.pestana,
            app.diag_compilador,
            app.ejecucion.as_ref().map(|d| d.salida_completa())
        );
        if let Ok(a) = rx.recv_timeout(Duration::from_millis(50)) {
            app.procesar(a);
        }
        // Como el bucle real: temporizadores, sondeos y herramientas programadas.
        app.tic();
    }
}

fn es_gnu_gcc() -> bool {
    std::process::Command::new("gcc")
        .arg("--version")
        .output()
        .map(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.contains("Free Software Foundation") || s.contains("GCC")
        })
        .unwrap_or(false)
}

const MAIN: &str =
    "#include <stdio.h>\n\nint main(void)\n{\n    printf(\"hola\\n\");\n    return 0;\n}\n";

#[test]
fn layout_en_los_tres_modos() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("consigna.md", "# Ejercicio 1\n\nEscribí un programa.\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Consigna"), "{p}");
    assert!(p.contains("Ejercicio 1"));
    assert!(p.contains("main.c"));
    assert!(p.contains("printf"));
    assert!(p.contains("[F6 Compilar]"));
    assert!(a.areas.quickdoc.is_some() && !a.areas.quickdoc_flotante);

    let p = pantalla(&mut a, 100, 30);
    assert!(p.contains("Consigna") && p.contains("printf"));

    let p = pantalla(&mut a, 80, 24);
    assert!(
        !p.contains("Ejercicio 1"),
        "en compacto sólo se ve el código"
    );
    assert!(p.contains("F8 código"));
    tecla(&mut a, KeyCode::F(7), KeyModifiers::NONE);
    let p = pantalla(&mut a, 80, 24);
    assert!(p.contains("Ejercicio 1"));
}

#[test]
fn editar_guardar_deshacer() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    pantalla(&mut a, 120, 30);
    tecla(&mut a, KeyCode::End, KeyModifiers::CONTROL);
    escribir(&mut a, "// fin");
    assert!(a.buf().buf.modificado());
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert!(!a.buf().buf.modificado());
    assert!(std::fs::read_to_string(dir.path().join("main.c"))
        .unwrap()
        .ends_with("// fin"));
    // El deshacer agrupa el tipeo por palabra: «// » y «fin» son dos pasos.
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert!(a.buf().buf.contenido().ends_with("// "));
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(a.buf().buf.contenido(), MAIN);
    tecla(&mut a, KeyCode::Char('y'), KeyModifiers::CONTROL);
    tecla(&mut a, KeyCode::Char('y'), KeyModifiers::CONTROL);
    assert!(a.buf().buf.contenido().ends_with("// fin"));
    // La sesión recuerda archivo y cursor.
    a.guardar_sesion();
    let (b, _rx) = app(dir.path(), false);
    assert_eq!(b.buf().buf.nombre(), "main.c");
    assert_eq!(b.buf().buf.cursor, a.buf().buf.cursor);
}

#[test]
fn quickdoc_muestra_firma_con_parametro_activo() {
    let dir = proyecto(&[(
        "main.c",
        "#include <string.h>\nint main(void)\n{\n    strncpy(a, \n}\n",
    )]);
    let (mut a, _rx) = app(dir.path(), false);
    let pos = a.buf().buf.linea_columna_a_pos(3, 15);
    a.buf_mut().buf.mover_a(pos, false);
    let (titulo, lineas) = jonesy_tui::dibujo::lineas_quickdoc(&mut a, 60);
    assert!(titulo.contains("strncpy"));
    let firma = &lineas[0];
    let activo = firma
        .spans
        .iter()
        .find(|s| {
            s.style
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD)
        })
        .unwrap();
    assert!(activo.content.contains("src"), "{:?}", firma);
}

#[test]
#[cfg(unix)] // usa sh, make, gcc o el deck
fn compila_y_salta_al_error() {
    if !es_gnu_gcc() {
        return;
    }
    let roto = "int main(void)\n{\n    return x;\n}\n";
    let dir = proyecto(&[
        ("prueba.c", roto),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    pantalla(&mut a, 120, 30);
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| !a.diag_compilador.is_empty());
    assert_eq!(a.pestana, Pestana::Problemas);
    let d = &a.diag_compilador[0];
    assert_eq!(d.linea, 3);
    a.buf_mut().buf.mover_a(0, false);
    a.foco = Foco::Inferior;
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.buf().buf.linea_columna().0, 2);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Problemas ("), "{p}");
    // El error de gcc (en inglés o en español, según el locale) se muestra explicado,
    // en Problemas y al final de la línea.
    assert!(p.contains("«x» no está declarada"), "{p}");
    assert!(p.contains("F1 explica"), "{p}");
    // F1 sobre el problema abre la explicación con el ejemplo.
    a.foco = Foco::Inferior;
    tecla(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    assert!(matches!(a.modal, Some(Modal::Visor { .. })));
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("Error de compilación"), "{p}");
    assert!(p.contains("undeclared"), "el mensaje original, citado: {p}");
    assert!(p.contains("Así sí"), "{p}");
}

#[test]
#[cfg(unix)] // usa sh, make, gcc o el deck
fn examen_registra_pegado_y_entrega() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("consigna.md", "# Examen\n"),
        ("Makefile", "all:\n\ttrue\ntest:\n\t@echo 'tests ok'\n"),
        (
            ".jonesy.toml",
            "[examen]\nduracion_min = 90\n[ripley]\nactivo = false\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), true);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("EXAMEN"));
    assert!(p.contains("Entregar Examen"));
    assert!(p.contains("1:29:") || p.contains("1:30:00"), "{p}");
    // La consigna abierta en el editor es de solo lectura.
    a.abrir_archivo(&dir.path().join("consigna.md"), true);
    assert!(a.buf().buf.solo_lectura);
    tecla(&mut a, KeyCode::Char('w'), KeyModifiers::CONTROL);

    a.evento(Event::Paste("int pegado = 1;\n".into()));
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert!(matches!(a.modal, Some(Modal::Confirmar { .. })));
    // Vista previa: qué va en el paquete y que todavía no se compiló.
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Van en el paquete (3)")
            && p.contains("· main.c")
            && p.contains("Todavía no compilaste"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| a.examen_entregado());
    let e = &a.examen.as_ref().unwrap().estado;
    let paquete = dir.path().join(e.paquete.as_ref().unwrap());
    assert!(paquete.is_file());
    assert_eq!(
        e.sha256.as_deref().unwrap(),
        jonesy_core::sha256_hex(&std::fs::read(&paquete).unwrap())
    );
    assert!(a.buffers.iter().all(|b| b.buf.solo_lectura));
    let log = dir.path().join(".jonesy/telemetry.log");
    let v = jonesy_telemetry::verificar(&log).unwrap();
    assert!(v.integra(), "{v:?}");
    assert!(v.cerrada);
    assert_eq!(v.pegados, 1);
    assert!(std::fs::read_to_string(dir.path().join("main.c"))
        .unwrap()
        .contains("int pegado = 1;"));
    let texto = std::fs::read_to_string(&log).unwrap();
    assert!(
        texto.contains("\"BufferSave\""),
        "el autoguardado de la entrega queda registrado"
    );
    assert!(texto.contains("make test"));
}

#[test]
fn paleta_filtra_y_ejecuta() {
    let dir = proyecto(&[("notas.md", "# Notas\n\n| a | b |\n|---|---|\n| 1 | 2 |\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('k'), KeyModifiers::CONTROL);
    escribir(&mut a, "vista previa");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.preview_markdown);
    std::thread::sleep(Duration::from_millis(150));
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("┌───┬───┐"), "{p}");
}

#[test]
fn breakpoint_por_clic_en_el_margen() {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    pantalla(&mut a, 120, 30);
    let z = a.zonas.editor.unwrap();
    let clic = |x, y| {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    };
    a.evento(clic(z.gutter.x, z.gutter.y + 4));
    assert_eq!(a.breakpoints.len(), 1);
    assert_eq!(a.breakpoints.iter().next().unwrap().1, 5);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("●"));
    // Clic en el texto ubica el cursor.
    a.evento(clic(z.texto.x + 4, z.texto.y + 4));
    assert_eq!(a.buf().buf.linea_columna(), (4, 4));
}

#[test]
#[cfg(unix)] // usa sh y las herramientas del ecosistema instaladas
fn herramientas_del_ecosistema_al_guardar() {
    let dir = proyecto(&[(
        "main.c",
        "#include <stdio.h>\n#include <stdlib.h>\nint main(void)\n{\n    char b[4];\n    int *p = malloc(4);\n    gets(b);\n    free(p);\n    return 0;\n}\n",
    )]);
    let (mut a, rx) = app(dir.path(), false);
    let activas: Vec<String> = a
        .integraciones_activas()
        .filter(|x| {
            x.cuando == jonesy_core::integraciones::Cuando::Guardar
                && x.archivos.iter().any(|g| g == "*.c")
        })
        .map(|x| x.nombre.clone())
        .collect();
    if activas.is_empty() {
        return;
    }
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    // Un segundo guardado mientras analizan no lanza otras instancias.
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(
        a.tareas_en_curso(),
        activas
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    );
    let p = pantalla(&mut a, 160, 30);
    assert!(
        p.contains(&format!("{}…", activas.join(", "))) || p.contains('…'),
        "{p}"
    );
    let fin = Instant::now() + Duration::from_secs(90);
    while !a.tareas_en_curso().is_empty() && Instant::now() < fin {
        if let Ok(av) = rx.recv_timeout(Duration::from_millis(100)) {
            a.procesar(av);
        }
        // Las lentas (ripley) se lanzan después de DEMORA_LENTAS.
        a.tic();
    }
    assert!(
        a.tareas_en_curso().is_empty(),
        "las herramientas no terminaron"
    );
    let d: Vec<_> = a.diag_herramientas.values().flatten().collect();
    // gaff y kaneda informan con su nombre (spunkmeyer omite lo que ya marca gaff).
    for h in ["gaff", "kaneda"] {
        if activas.iter().any(|x| x == h) {
            assert!(
                d.iter().any(|x| x.herramienta.as_deref() == Some(h)),
                "{h} no informó nada"
            );
        }
    }
    // Lo que informan varias herramientas (ripley repite gaff y kaneda) se muestra una vez.
    let vistos = a.diagnosticos();
    let mut claves: Vec<(usize, String)> = vistos
        .iter()
        .map(|x| {
            (
                x.linea,
                x.codigo.clone().unwrap_or_else(|| x.mensaje.clone()),
            )
        })
        .collect();
    let antes = claves.len();
    claves.sort();
    claves.dedup();
    assert_eq!(antes, claves.len(), "hay hallazgos repetidos");
    if activas.iter().any(|h| h == "kaneda") {
        let kan = vistos
            .iter()
            .find(|x| x.codigo.as_deref() == Some("KAN001"))
            .expect("KAN001");
        assert!(
            kan.enlace.is_some(),
            "se prefiere la versión con enlace al apunte"
        );
    }
    if activas.iter().any(|h| h == "kaneda") {
        let g = d
            .iter()
            .find(|x| x.herramienta.as_deref() == Some("kaneda") && x.linea == 7)
            .expect("kaneda marca gets");
        assert_eq!(g.categoria.as_deref(), Some("seguridad"));
        assert!(g.enlace.is_some());
    }
    if activas.iter().any(|h| h == "ripley") {
        assert!(
            d.iter().any(|x| x.codigo.as_deref() == Some("0x3001h")),
            "{d:?}"
        );
    }
    // El panel de hallazgos agrupa por tema del ecosistema.
    a.accion(jonesy_tui::accion::Accion::PanelReglas);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Seguridad") || p.contains("Memoria") || p.contains("Estilo"),
        "{p}"
    );
    // Archivo → Configuración del entorno: la primera solapa muestra el estado de cada
    // integración.
    a.accion(jonesy_tui::accion::Accion::Configuracion);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Integraciones y linters")
            && p.contains("gaff")
            && p.contains("callahan")
            && p.contains("activa"),
        "{p}"
    );
    // Apagar la primera saca sus hallazgos y queda en la sesión.
    let primera = a.integraciones[0].nombre.clone();
    tecla(&mut a, KeyCode::Char(' '), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!a.diag_herramientas.keys().any(|(h, _)| *h == primera));
    let (b, _rx) = app(dir.path(), false);
    assert!(
        !b.integraciones
            .iter()
            .find(|x| x.nombre == primera)
            .unwrap()
            .activa
    );
}

#[test]
fn pestanas_abrir_varios_cerrar_y_atajos() {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let dir = proyecto(&[
        ("a.c", "int a;\n"),
        ("b.c", "int b;\n"),
        ("c.c", "int c;\n"),
        ("src/a.c", "int sa;\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    // Ctrl+O, marcar tres con Tab y abrirlos juntos.
    tecla(&mut a, KeyCode::Char('o'), KeyModifiers::CONTROL);
    for _ in 0..3 {
        tecla(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    }
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let nombres: Vec<String> = a.buffers.iter().map(|b| b.buf.nombre()).collect();
    assert_eq!(a.buffers.len(), 3, "{nombres:?}");
    a.abrir_archivo(&dir.path().join("src/a.c"), true);
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("a.c (src)") && p.contains("a.c (.)"),
        "nombres repetidos con directorio: {p}"
    );
    // Alt+1 va a la primera pestaña.
    tecla(&mut a, KeyCode::Char('1'), KeyModifiers::ALT);
    assert_eq!(a.activo, 0);
    tecla(&mut a, KeyCode::Tab, KeyModifiers::CONTROL);
    assert_eq!(a.activo, 1);
    // Clic en la × de la primera pestaña la cierra.
    pantalla(&mut a, 120, 30);
    let (r, _) = a.zonas.cierres_buffers[0];
    a.evento(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: r.x,
        row: r.y,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(a.buffers.len(), 3);
    // Con muchas pestañas en poco ancho aparece el desborde y la activa queda visible.
    for i in 0..12 {
        let n = format!("archivo_largo_{i}.c");
        std::fs::write(dir.path().join(&n), "").unwrap();
        a.abrir_archivo(&dir.path().join(&n), true);
    }
    let p = pantalla(&mut a, 80, 24);
    assert!(p.contains("‹"), "{p}");
    assert!(
        p.contains("archivo_largo_11.c"),
        "la activa a la vista: {p}"
    );
}

#[test]
fn paneles_se_redimensionan_con_mouse_y_opciones() {
    use jonesy_tui::layout::Sep;
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let dir = proyecto(&[("main.c", MAIN), ("consigna.md", "# Consigna\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('p'), KeyModifiers::ALT); // panel inferior
    pantalla(&mut a, 160, 40);
    let raton = |kind, x, y| {
        Event::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    };
    // Arrastrar el separador consigna|editor 16 columnas a la derecha.
    let s = *a
        .areas
        .separadores
        .iter()
        .find(|s| s.sep == Sep::Consigna)
        .unwrap();
    let ancho_antes = a.areas.consigna.unwrap().width;
    a.evento(raton(MouseEventKind::Down(MouseButton::Left), s.pos, 10));
    a.evento(raton(
        MouseEventKind::Drag(MouseButton::Left),
        s.pos + 16,
        10,
    ));
    a.evento(raton(MouseEventKind::Up(MouseButton::Left), s.pos + 16, 10));
    pantalla(&mut a, 160, 40);
    assert_eq!(a.areas.consigna.unwrap().width, ancho_antes + 16);
    // Subir el borde del panel inferior 4 filas.
    let s = *a
        .areas
        .separadores
        .iter()
        .find(|s| s.sep == Sep::Inferior)
        .unwrap();
    let alto_antes = a.areas.inferior.unwrap().height;
    a.evento(raton(MouseEventKind::Down(MouseButton::Left), 60, s.pos));
    a.evento(raton(
        MouseEventKind::Drag(MouseButton::Left),
        60,
        s.pos - 4,
    ));
    a.evento(raton(MouseEventKind::Up(MouseButton::Left), 60, s.pos - 4));
    pantalla(&mut a, 160, 40);
    assert_eq!(a.areas.inferior.unwrap().height, alto_antes + 4);
    // Configuración del entorno → Apariencia → Tamaños de paneles: el quick-doc (fila 3) crece de a 5 %.
    a.accion(jonesy_tui::accion::Accion::TamanosPaneles);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Tamaños de paneles"), "{p}");
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Right, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.paneles.quickdoc, 30);
    // Se recuerdan en la sesión.
    let (b, _rx) = app(dir.path(), false);
    assert_eq!(b.paneles, a.paneles);
}

#[test]
#[cfg(unix)] // usa sh, make, gcc o el deck
fn navegador_de_archivos_y_proyecto_con_objetivos() {
    let dir = proyecto(&[
        ("Makefile", "# Compila todo\nall:\n\t@$(MAKE) -C ejercicios/ej1\n"),
        (
            "ejercicios/ej1/Makefile",
            "PROG_TARGET = programa\n# Compilar el programa\nall:\n\t@echo compilando ej1\n# Corre las pruebas del ejercicio\ntest:\n\t@echo pruebas ok\n",
        ),
        ("ejercicios/ej1/main.c", MAIN),
        ("tp.sh", "echo -e \"  ${VERDE}add-ex <nombre> [libs]${NC}    Agrega un ejercicio.\"\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    // Alt+E: el árbol revela el archivo activo.
    a.abrir_archivo(&dir.path().join("ejercicios/ej1/main.c"), true);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    assert_eq!(a.foco, Foco::Navegador);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Archivos") && p.contains("ej1/") && p.contains("main.c"),
        "{p}"
    );
    assert_eq!(a.explorador.seleccionada().unwrap().nombre, "main.c");
    // n crea un archivo en la carpeta seleccionada y lo abre.
    tecla(&mut a, KeyCode::Char('n'), KeyModifiers::NONE);
    escribir(&mut a, "lista.h");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.path().join("ejercicios/ej1/lista.h").is_file());
    assert_eq!(a.buf().buf.nombre(), "lista.h");
    // Tab pasa a Proyecto: el módulo del archivo activo está desplegado con sus objetivos.
    tecla(&mut a, KeyCode::Char('y'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("EJERCICIOS") && p.contains("▶ test"), "{p}");
    assert!(p.contains("tp.sh"), "{p}");
    // Bajar hasta «test» y correrlo con Enter: la salida va al panel.
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.salida.iter().any(|(l, _)| l.contains("terminó bien"))
    });
    assert!(a
        .salida
        .iter()
        .any(|(l, _)| l.contains("make -C ejercicios/ej1 test")));
    assert!(a.salida.iter().any(|(l, _)| l == "pruebas ok"));
    // La paleta lista los objetivos de make.
    tecla(&mut a, KeyCode::Char('k'), KeyModifiers::CONTROL);
    escribir(&mut a, "make ej1 test");
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("make: ej1 (actual) › test"), "{p}");
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // La barra queda en la sesión.
    a.guardar_sesion();
    let (b, _rx) = app(dir.path(), false);
    assert_eq!(
        b.navegador,
        Some(jonesy_tui::navegador::PestanaNav::Proyecto)
    );
}

#[test]
fn abrir_otro_proyecto_desde_el_dialogo() {
    let _entorno = entorno_exclusivo();
    let base = tempfile::tempdir().unwrap();
    std::env::set_var("JONESY_ESTADO", base.path().join("estado"));
    let a_dir = base.path().join("tp1");
    let b_dir = base.path().join("tp2");
    for d in [&a_dir, &b_dir] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("Makefile"), "all:\n\t@true\n").unwrap();
        std::fs::write(d.join("main.c"), MAIN).unwrap();
    }
    let (mut a, _rx) = app(&a_dir, false);
    a.accion(jonesy_tui::accion::Accion::AbrirProyecto);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("tp2/") && p.contains("proyecto"), "{p}");
    // Filtrar «tp2», entrar y abrirlo.
    escribir(&mut a, "tp2");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.proyecto.raiz, jonesy_core::canonica(&b_dir));
    assert_eq!(a.buf().buf.nombre(), "main.c");
    // En examen no se puede.
    let (mut e, _rx) = app(&a_dir, true);
    e.accion(jonesy_tui::accion::Accion::AbrirProyecto);
    assert!(e.modal.is_none());
}

#[test]
#[cfg(unix)] // usa sh, make, gcc o el deck
fn clonar_un_repositorio_y_abrirlo() {
    let _entorno = entorno_exclusivo();
    let git = |dir: &Path, args: &[&str]| {
        assert!(std::process::Command::new("git")
            .args([
                "-c",
                "user.name=prueba",
                "-c",
                "user.email=p@x",
                "-c",
                "init.defaultBranch=main"
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success());
    };
    let base = tempfile::tempdir().unwrap();
    std::env::set_var("JONESY_ESTADO", base.path().join("estado"));
    let origen = base.path().join("origen");
    std::fs::create_dir_all(&origen).unwrap();
    std::fs::write(origen.join("main.c"), MAIN).unwrap();
    git(&origen, &["init", "-q"]);
    git(&origen, &["add", "-A"]);
    git(&origen, &["commit", "-qm", "inicial"]);
    let actual = base.path().join("actual");
    std::fs::create_dir_all(&actual).unwrap();
    std::fs::write(actual.join("notas.md"), "# x\n").unwrap();
    let destino = base.path().join("clones");
    std::fs::create_dir_all(&destino).unwrap();

    let (mut a, rx) = app(&actual, false);
    pantalla(&mut a, 140, 40);
    a.accion(jonesy_tui::accion::Accion::GitClonar);
    escribir(&mut a, &origen.to_string_lossy());
    tecla(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    escribir(&mut a, &destino.to_string_lossy());
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("clones/origen"), "{p}");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let fin = Instant::now() + Duration::from_secs(20);
    while !matches!(a.modal, Some(Modal::Confirmar { .. })) {
        assert!(Instant::now() < fin, "el clon no terminó");
        if let Ok(av) = rx.recv_timeout(Duration::from_millis(50)) {
            a.procesar(av);
        }
        a.tic();
    }
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    assert_eq!(
        a.proyecto.raiz,
        jonesy_core::canonica(&destino.join("origen"))
    );
    assert_eq!(a.buf().buf.nombre(), "main.c");
}

#[test]
#[cfg(unix)] // usa sh, make, gcc o el deck
fn autoformato_aplica_y_se_deshace() {
    let dir = proyecto(&[
        ("main.c", "int x=1;\nint y=2;\n"),
        (".jonesy.toml", "[formato]\ncomando = \"printf 'int x = 1;\\\\nint y = 2;\\\\n' > {archivo}\"\n[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    let pos = a.buf().buf.linea_columna_a_pos(1, 3);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(
        &mut a,
        KeyCode::Char('F'),
        KeyModifiers::ALT | KeyModifiers::SHIFT,
    );
    esperar(&mut a, &rx, |a| a.tareas_en_curso().is_empty());
    assert_eq!(a.buf().buf.contenido(), "int x = 1;\nint y = 2;\n");
    assert_eq!(
        a.buf().buf.linea_columna(),
        (1, 3),
        "el cursor queda en la misma línea y columna"
    );
    assert!(
        a.buf().buf.modificado(),
        "formatear no guarda: queda como una edición más"
    );
    assert!(
        !dir.path().join(".jonesy-fmt-main.c").exists(),
        "se borra la copia temporal"
    );
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(a.buf().buf.contenido(), "int x=1;\nint y=2;\n");
}

#[test]
#[cfg(unix)] // usa sh, make, gcc o el deck
fn autoformato_con_clang_format() {
    if std::process::Command::new("clang-format")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let dir = proyecto(&[
        ("main.c", "int main(void){return 0;}\n"),
        (
            ".jonesy.toml",
            "[formato]\ncomando = \"clang-format -i {archivo}\"\n[ripley]\nactivo = false\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.accion(jonesy_tui::accion::Accion::Formatear);
    esperar(&mut a, &rx, |a| a.tareas_en_curso().is_empty());
    assert_eq!(a.buf().buf.contenido(), "int main(void) { return 0; }\n");
}

#[test]
#[cfg(unix)] // usa make
fn documentacion_del_proyecto_a_demanda() {
    let h = "int suma(const int *v, size_t n);\n";
    let c = "#include \"arreglos.h\"\nint main(void)\n{\n    return suma(0, 0);\n}\n";
    let dir = proyecto(&[
        (
            "Makefile",
            "# Genera la documentación\ndoc:\n\t@mkdir -p doc && cp api.fuente doc/api.json\n",
        ),
        ("libs/arreglos/Makefile", "all:\n\t@true\n"),
        ("libs/arreglos/arreglos.h", h),
        ("ejercicios/ej1/Makefile", "all:\n\t@true\n"),
        ("ejercicios/ej1/main.c", c),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    // Lo que generaría corbel proyecto, con las fuentes y sus SHA-256.
    let sha = |rel: &str| jonesy_core::sha256_hex(&std::fs::read(dir.path().join(rel)).unwrap());
    let api = format!(
        r#"{{"schema_version": "1.0.0",
            "fuentes": [{{"archivo": "libs/arreglos/arreglos.h", "sha256": "{}"}}, {{"archivo": "ejercicios/ej1/main.c", "sha256": "{}"}}],
            "modulos": [{{"nombre": "arreglos", "cabeceras": [{{"archivo": "libs/arreglos/arreglos.h", "funciones": [
              {{"nombre": "suma", "firma": "int suma(const int *v, size_t n)", "brief": "Suma los n valores de v.",
                "parametros": [{{"nombre": "v", "descripcion": "los valores"}}, {{"nombre": "n", "descripcion": "cuántos hay"}}],
                "retorno": "La suma.", "pre": ["v != NULL o n == 0"]}}]}}]}}]}}"#,
        sha("libs/arreglos/arreglos.h"),
        sha("ejercicios/ej1/main.c")
    );
    std::fs::write(dir.path().join("api.fuente"), api).unwrap();

    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ejercicios/ej1/main.c"), true);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("[sin doc: make doc]"), "{p}");

    a.accion(jonesy_tui::accion::Accion::GenerarDoc);
    esperar(&mut a, &rx, |a| a.tareas_en_curso().is_empty());
    assert_eq!(a.estado_doc, jonesy_core::documentacion::EstadoDoc::AlDia);
    let p = pantalla(&mut a, 160, 40);
    assert!(!p.contains("make doc]"), "{p}");

    // El quick-doc muestra la documentación de la biblioteca al llamarla desde el ejercicio.
    let pos = a.buf().buf.linea_columna_a_pos(3, 15);
    a.buf_mut().buf.mover_a(pos, false);
    let (titulo, lineas) = jonesy_tui::dibujo::lineas_quickdoc(&mut a, 60);
    let texto: Vec<String> = lineas
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(titulo.contains("suma"), "{titulo}");
    assert!(
        texto.iter().any(|l| l.contains("Suma los n valores de v.")),
        "{texto:?}"
    );
    assert!(
        texto
            .iter()
            .any(|l| l.contains("const int * v — los valores")),
        "{texto:?}"
    );
    assert!(
        texto.iter().any(|l| l.contains("Pre: v != NULL")),
        "{texto:?}"
    );
    assert!(
        texto
            .iter()
            .any(|l| l.contains("arreglos.h") && l.contains("doc/")),
        "{texto:?}"
    );

    // Cambiar la cabecera la deja vieja: se avisa en la barra y en el quick-doc.
    a.abrir_archivo(&dir.path().join("libs/arreglos/arreglos.h"), true);
    tecla(&mut a, KeyCode::End, KeyModifiers::CONTROL);
    escribir(&mut a, "int resta(int a, int b);");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert!(matches!(
        a.estado_doc,
        jonesy_core::documentacion::EstadoDoc::Desactualizada(_)
    ));
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("[doc vieja: make doc]"), "{p}");
}

#[test]
fn diff_lado_a_lado_desde_git_y_del_buffer() {
    let dir = proyecto(&[(
        "main.c",
        "int main(void)\n{\n    int x = 1;\n    return x;\n}\n",
    )]);
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args([
                "-c",
                "user.name=p",
                "-c",
                "user.email=p@x",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    if git(&["init", "-q"]).status.code() != Some(0) {
        return;
    }
    git(&["add", "-A"]);
    git(&["commit", "-qm", "inicial"]);
    std::fs::write(
        dir.path().join("main.c"),
        "int main(void)\n{\n    int x = 2;\n    return x;\n}\n",
    )
    .unwrap();

    let (mut a, _rx) = app(dir.path(), false);
    a.refrescar_git();
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(
        a.modal,
        Some(Modal::Diff {
            lado_a_lado: true,
            ..
        })
    ));
    let p = pantalla(&mut a, 140, 30);
    // La versión vieja y la nueva en la misma fila.
    let fila = p
        .lines()
        .find(|l| l.contains("int x = 1;"))
        .expect("falta la línea vieja");
    assert!(fila.contains("int x = 2;"), "{fila}");
    assert!(p.contains("+1") && p.contains("−1"), "{p}");
    // s pasa a unificado: la vieja y la nueva en filas distintas, con - y +.
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 30);
    let vieja = p.lines().find(|l| l.contains("int x = 1;")).unwrap();
    assert!(
        vieja.contains('-') && !vieja.contains("int x = 2;"),
        "{vieja}"
    );
    assert!(
        p.lines()
            .any(|l| l.contains('+') && l.contains("int x = 2;")),
        "{p}"
    );
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);

    // Comparar el buffer sin guardar contra HEAD (la vista elegida se recuerda).
    a.abrir_archivo(&dir.path().join("main.c"), true);
    tecla(&mut a, KeyCode::End, KeyModifiers::CONTROL);
    escribir(&mut a, "// sin guardar");
    a.accion(jonesy_tui::accion::Accion::DiffArchivo);
    assert!(matches!(
        a.modal,
        Some(Modal::Diff {
            lado_a_lado: false,
            ..
        })
    ));
    let p = pantalla(&mut a, 140, 30);
    assert!(
        p.contains("HEAD → editor") && p.contains("// sin guardar"),
        "{p}"
    );
}

#[test]
#[cfg(unix)] // los comandos de la integración de prueba usan sh
fn integracion_propia_del_proyecto_con_acciones_y_f1() {
    let manifiesto = r#"
[[integracion]]
nombre = "eco"
descripcion = "Integración de prueba"
cuando = "guardar"
archivos = ["*.c"]
comando = "printf '%s' '{\"hallazgos\": [{\"codigo\": \"ECO1\", \"categoria\": \"memoria\", \"severidad\": \"error\", \"mensaje\": \"falta free\", \"archivo\": \"main.c\", \"linea\": 2, \"columna\": 1, \"enlace\": \"https://ejemplo/memoria\"}]}'"
explicar = "printf '%s\\n' '{codigo}: Liberá lo que pedís' '' 'Cada malloc necesita su free.' '' '✓ Así:' 'free(p);'"

  [[integracion.accion]]
  titulo = "Reescribir"
  comando = "printf 'int y;\\n' > {archivo}"
  modo = "recargar"

  [[integracion.accion]]
  titulo = "Contar"
  comando = "wc -l < {archivo}"
  modo = "visor"
"#;
    let dir = proyecto(&[
        ("main.c", "int x;\nint z;\n"),
        (".jonesy/integraciones/eco.toml", manifiesto),
        (
            ".jonesy.toml",
            "[integraciones]\ndesactivar = [\"ripley\", \"gaff\", \"kaneda\", \"spunkmeyer\"]\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    assert!(a
        .integraciones
        .iter()
        .any(|x| x.nombre == "eco" && x.origen.contains("eco.toml")));
    // Al guardar corre y su hallazgo queda con categoría y enlace.
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| a.tareas_en_curso().is_empty());
    let d = a.diagnosticos();
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].herramienta.as_deref(), Some("eco"));
    assert_eq!(d[0].categoria.as_deref(), Some("memoria"));
    // F1 en la línea del hallazgo usa el «explicar» de la integración y lo muestra como los
    // errores de gcc: título, lo marcado en la línea, la explicación, «Así sí» y el apunte.
    let pos = a.buf().buf.linea_columna_a_pos(1, 0);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("ECO1 · Liberá lo que pedís")
            && p.contains("falta free")
            && p.contains("Cada malloc necesita su free.")
            && p.contains("Así sí")
            && p.contains("https://ejemplo/memoria"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // Alt+H lista las acciones; «Contar» abre un visor con la salida.
    tecla(&mut a, KeyCode::Char('h'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Reescribir") && p.contains("Contar"), "{p}");
    escribir(&mut a, "contar");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains('2'), "{p}");
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // «Reescribir» modifica el archivo en disco y el buffer lo toma como una edición.
    a.correr_accion_herramienta("eco", 0);
    esperar(&mut a, &rx, |a| {
        a.tareas_en_curso().is_empty() && a.buf().buf.contenido() == "int y;\n"
    });
    assert!(!a.buf().buf.modificado());
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(a.buf().buf.contenido(), "int x;\nint z;\n");
}

#[test]
fn reposo_sin_redibujos() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    pantalla(&mut a, 120, 30);
    a.tic();
    let antes = a.firma_visible();
    for _ in 0..3 {
        a.tic();
    }
    assert_eq!(
        antes,
        a.firma_visible(),
        "sin eventos nada visible cambia: no hay que redibujar"
    );
    a.avisar("hola", jonesy_tui::app::Nivel::Info);
    assert_ne!(antes, a.firma_visible());
}

#[test]
fn enlaces_de_markdown_con_teclado() {
    let mut consigna = String::from(
        "# Ejercicio\n\nUsá [la lista](lista.c) y mirá [las entregas](#entregas).\n\n",
    );
    for i in 0..40 {
        consigna.push_str(&format!("Párrafo {i}.\n\n"));
    }
    consigna.push_str("## Entregas\n\nEl viernes.\n");
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("lista.c", "int lista;\n"),
        ("consigna.md", &consigna),
        ("notas.md", "Ver [otra](otra.md).\n"),
        ("otra.md", "# Otra\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    pantalla(&mut a, 160, 40);
    tecla(&mut a, KeyCode::F(7), KeyModifiers::NONE);
    assert_eq!(a.foco, Foco::Consigna);
    // Tab elige el primer enlace y Enter lo abre en el editor.
    tecla(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    pantalla(&mut a, 160, 40);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.buf().buf.nombre(), "lista.c");
    // El segundo es un ancla: desplaza la consigna hasta «Entregas».
    tecla(&mut a, KeyCode::F(7), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Entregas") && p.contains("El viernes."), "{p}");
    assert!(a.consigna.as_ref().unwrap().desplazamiento > 40);
    // Vista previa: clic para darle foco, Tab al enlace, Enter abre otra.md.
    a.abrir_archivo(&dir.path().join("notas.md"), true);
    tecla(&mut a, KeyCode::Char('p'), KeyModifiers::CONTROL);
    std::thread::sleep(Duration::from_millis(150));
    pantalla(&mut a, 160, 40);
    let r = a.zonas.preview.expect("vista previa visible");
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    a.evento(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: r.x + r.width - 2,
        row: r.y + r.height - 1,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(a.foco, Foco::Preview);
    tecla(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Tab enlaces"), "{p}");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.buf().buf.nombre(), "otra.md");
}

#[test]
fn recuperacion_tras_un_corte() {
    let dir = proyecto(&[("main.c", MAIN), ("otro.c", "int otro;\n")]);
    let estado = dir.path().join(".jonesy");
    let copia = jonesy_core::sesion::ruta_recuperacion(&estado, "main.c");
    std::fs::create_dir_all(copia.parent().unwrap()).unwrap();
    std::fs::write(&copia, "int main(void) { return 42; }\n").unwrap();
    // Al abrir se ofrece recuperar; con «s» el buffer queda con esos cambios, sin guardar.
    let (mut a, _rx) = app(dir.path(), false);
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("Recuperar cambios") && p.contains("main.c"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    assert_eq!(a.buf().buf.contenido(), "int main(void) { return 42; }\n");
    assert!(a.buf().buf.modificado());
    assert!(!copia.exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("main.c")).unwrap(),
        MAIN,
        "no se guarda solo"
    );
    // Con «n» se descarta; con Esc queda para la próxima.
    std::fs::write(&copia, "otra cosa\n").unwrap();
    let (mut b, _rx) = app(dir.path(), false);
    tecla(&mut b, KeyCode::Esc, KeyModifiers::NONE);
    assert!(copia.exists());
    let (mut c, _rx) = app(dir.path(), false);
    tecla(&mut c, KeyCode::Char('n'), KeyModifiers::NONE);
    assert!(!copia.exists());
}

#[test]
fn explorador_renombra_y_borra() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("src/lista.c", "int l;\n"),
        ("src/lista.h", "int l;\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("src/lista.c"), true);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    assert_eq!(a.explorador.seleccionada().unwrap().nombre, "lista.c");
    // F2: renombrar; la pestaña abierta sigue al archivo.
    tecla(&mut a, KeyCode::F(2), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    escribir(&mut a, "src/listas.c");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(dir.path().join("src/listas.c").is_file() && !dir.path().join("src/lista.c").exists());
    assert_eq!(a.buf().buf.nombre(), "listas.c");
    // Supr: borrar con confirmación; la pestaña se cierra.
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    assert_eq!(a.explorador.seleccionada().unwrap().nombre, "listas.c");
    tecla(&mut a, KeyCode::Delete, KeyModifiers::NONE);
    assert!(matches!(a.modal, Some(Modal::Confirmar { .. })));
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(!dir.path().join("src/listas.c").exists());
    assert!(a.buffers.iter().all(|b| b.buf.nombre() != "listas.c"));
    // En examen no se puede.
    let (mut e, _rx) = app(dir.path(), true);
    e.abrir_archivo(&dir.path().join("src/lista.h"), true);
    tecla(&mut e, KeyCode::Char('e'), KeyModifiers::ALT);
    tecla(&mut e, KeyCode::Delete, KeyModifiers::NONE);
    assert!(e.modal.is_none());
    assert!(dir.path().join("src/lista.h").exists());
}

#[test]
fn diff_entre_commits_renombres_binarios_y_lineas_largas() {
    let largo = format!("int main(void) {{ return {}; }}\n", "1 + ".repeat(60) + "0");
    let dir = proyecto(&[("main.c", MAIN), ("lista.c", "int lista;\n")]);
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args([
                "-c",
                "user.name=p",
                "-c",
                "user.email=p@x",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    if git(&["init", "-q"]).status.code() != Some(0) {
        return;
    }
    git(&["add", "-A"]);
    git(&["commit", "-qm", "uno"]);
    std::fs::write(dir.path().join("main.c"), &largo).unwrap();
    git(&["commit", "-qam", "dos"]);
    std::fs::write(dir.path().join("main.c"), "int main(void) { return 3; }\n").unwrap();
    git(&["commit", "-qam", "tres"]);
    let (mut a, _rx) = app(dir.path(), false);
    // Log: m marca «uno», Enter sobre «tres» compara los dos.
    a.refrescar_git();
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('l'), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('m'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("● "), "{p}");
    tecla(&mut a, KeyCode::Up, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Up, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("return 0;") && p.contains("return 3;"),
        "diff de uno a tres: {p}"
    );
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // Línea larga: → desplaza en horizontal (el log sigue abierto).
    a.git.sel_log = 1; // «dos»
    a.git.marcado = None;
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let antes = pantalla(&mut a, 100, 30);
    for _ in 0..20 {
        tecla(&mut a, KeyCode::Right, KeyModifiers::NONE);
    }
    let despues = pantalla(&mut a, 100, 30);
    assert_ne!(antes, despues);
    assert!(despues.contains('‹'), "{despues}");
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // Renombre en el stage y binario.
    git(&["mv", "lista.c", "listas.c"]);
    std::fs::write(dir.path().join("foto.bin"), b"\x00\x01\x02").unwrap();
    a.refrescar_git();
    a.git.log = None;
    let estado = a.git_estado.clone().unwrap();
    a.git.sel = estado
        .entradas
        .iter()
        .position(|e| e.ruta == "listas.c")
        .unwrap();
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.contains("sólo cambió el nombre")),
        "{:?}",
        a.mensaje
    );
    a.git.sel = estado
        .entradas
        .iter()
        .position(|e| e.ruta == "foto.bin")
        .unwrap();
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.contains("binario")),
        "{:?}",
        a.mensaje
    );
}

#[test]
fn deshacer_el_ultimo_commit() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args([
                "-c",
                "user.name=p",
                "-c",
                "user.email=p@x",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    if git(&["init", "-q"]).status.code() != Some(0) {
        return;
    }
    git(&["add", "-A"]);
    git(&["commit", "-qm", "uno"]);
    std::fs::write(dir.path().join("main.c"), "int main(void) { return 1; }\n").unwrap();
    git(&["commit", "-qam", "dos"]);
    let (mut a, _rx) = app(dir.path(), false);
    a.refrescar_git();
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 30);
    assert!(p.contains("«dos»"), "{p}");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    let log = String::from_utf8(git(&["log", "--oneline"]).stdout).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(a
        .git_estado
        .as_ref()
        .unwrap()
        .entradas
        .iter()
        .any(|e| e.en_stage()));
    // El primer commit no tiene anterior: se avisa.
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.contains("primer commit")),
        "{:?}",
        a.mensaje
    );
}

#[test]
fn aviso_de_documentacion_solo_si_el_proyecto_la_usa() {
    // Sin objetivo doc, corbel.toml ni doc/: no se avisa aunque corbel esté instalado.
    let dir = proyecto(&[("main.c", MAIN)]);
    let (a, _rx) = app(dir.path(), false);
    assert!(a.aviso_doc().is_none());
    // Forzado desde .jonesy.toml (si hay cómo generarla).
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("Makefile", "doc:\n\t@true\n"),
        (".jonesy.toml", "[documentacion]\naviso = false\n"),
    ]);
    let (a, _rx) = app(dir.path(), false);
    assert!(a.aviso_doc().is_none(), "aviso = false lo silencia");
    let dir = proyecto(&[("main.c", MAIN), ("Makefile", "doc:\n\t@true\n")]);
    let (a, _rx) = app(dir.path(), false);
    assert_eq!(a.aviso_doc(), Some("sin doc"));
}

#[test]
fn exportar_la_traza_de_memoria() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    a.accion(jonesy_tui::accion::Accion::ExportarMemoria);
    // Con bishop no hay traza de mem-trace: el aviso lleva a `bishop trace --html`.
    assert!(a.mensaje.as_ref().is_some_and(|(m, _, _)| {
        m.contains("Todavía no hay una traza") || m.contains("bishop trace")
    }));
    let mt = dir.path().join(".jonesy/memtrace");
    std::fs::create_dir_all(&mt).unwrap();
    std::fs::write(mt.join("reporte.html"), "<html>traza</html>").unwrap();
    std::fs::write(
        mt.join("trace.json"),
        r#"{"meta": {"source": "/tp/main.c"}, "steps": []}"#,
    )
    .unwrap();
    // Sin entorno gráfico en la prueba: sólo se copia.
    std::env::remove_var("DISPLAY");
    std::env::remove_var("WAYLAND_DISPLAY");
    a.accion(jonesy_tui::accion::Accion::ExportarMemoria);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("memoria-main.html")).unwrap(),
        "<html>traza</html>"
    );
}

#[test]
#[cfg(unix)] // usa python3
fn nuevo_plugin_python_desde_el_ide() {
    if std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, rx) = app(dir.path(), false);
    a.accion(jonesy_tui::accion::Accion::NuevoPlugin);
    tecla(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    escribir(&mut a, ".jonesy/plugins/contador.py");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let ruta = dir.path().join(".jonesy/plugins/contador.py");
    assert!(
        std::fs::read_to_string(&ruta)
            .unwrap()
            .contains("def comando_contar_lineas"),
        "plantilla"
    );
    assert_eq!(a.buf().buf.nombre(), "contador.py");
    // Guardarlo lo recarga: su comando aparece en la paleta.
    tecla(&mut a, KeyCode::End, KeyModifiers::CONTROL);
    escribir(&mut a, "# mío");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| !a.comandos_plugins.is_empty());
    assert!(a
        .comandos_plugins
        .iter()
        .any(|c| c.plugin == "contador" && c.comando == "contar_lineas"));
    // Un error de sintaxis aparece en Problemas, sobre el plugin y en su línea.
    escribir(&mut a, "\ndef roto(:\n");
    let linea_rota = a.buf().buf.contenido().lines().count();
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| {
        a.diagnosticos()
            .iter()
            .any(|d| d.mensaje.contains("no se pudo cargar"))
    });
    let d = a.diagnosticos();
    let d = d
        .iter()
        .find(|d| d.mensaje.contains("[contador]"))
        .expect("diagnóstico del plugin");
    assert_eq!(
        d.archivo.as_deref().map(jonesy_core::canonica),
        Some(jonesy_core::canonica(&ruta))
    );
    assert_eq!(d.linea, linea_rota);
    // Corregido, el error desaparece.
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    for _ in 0.."def roto(:".len() {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| a.diagnosticos().is_empty());
    // En examen no se crean plugins.
    let (mut e, _rx) = app(dir.path(), true);
    e.accion(jonesy_tui::accion::Accion::NuevoPlugin);
    assert!(e.modal.is_none());
}

#[test]
fn tema_se_elige_desde_la_config_y_se_cambia_y_recuerda() {
    use jonesy_tui::tema::{self, Tema};
    let d = proyecto(&[
        ("main.c", "int main(void) { return 0; }\n"),
        (".jonesy.toml", "[interfaz]\ntema = \"claro\"\n"),
    ]);
    let (mut a, _rx) = app(d.path(), false);
    assert_eq!(tema::actual(), Tema::Claro);
    assert_eq!(tema::fuerte(), ratatui::style::Color::Black);
    pantalla(&mut a, 120, 40);
    a.accion(jonesy_tui::accion::Accion::CambiarTema);
    assert_eq!(tema::actual(), Tema::Contraste);
    // Contraste sólo usa los 16 colores ANSI.
    assert!(!matches!(tema::acento(), ratatui::style::Color::Rgb(..)));
    drop(a);
    // La sesión recuerda el elegido por encima de la config.
    let (_b, _rx) = app(d.path(), false);
    assert_eq!(tema::actual(), Tema::Contraste);
    tema::usar(Tema::Oscuro);
}

/// Clic izquierdo en (x, y).
fn clic(app: &mut App, x: u16, y: u16) {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    app.evento(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    }));
}

/// Posición (columna, fila) de `texto` en la pantalla.
fn buscar(p: &str, texto: &str) -> Option<(u16, u16)> {
    p.lines().enumerate().find_map(|(y, l)| {
        let i = l.find(texto)?;
        Some((l[..i].chars().count() as u16, y as u16))
    })
}

#[test]
fn menu_con_el_mouse() {
    use jonesy_tui::navegador::PestanaNav;
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    let p = pantalla(&mut a, 160, 40);
    // Clic en un título abre su menú.
    let (x, y) = buscar(p.lines().next().unwrap(), "Archivo").unwrap();
    clic(&mut a, x + 1, y);
    assert!(matches!(a.modal, Some(Modal::Menu { .. })));
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Nuevo archivo"), "{p}");
    // Con un menú abierto, clic en otro título cambia de menú.
    let (x, y) = buscar(p.lines().next().unwrap(), "Ver").unwrap();
    clic(&mut a, x + 1, y);
    let p = pantalla(&mut a, 160, 40);
    assert!(!p.contains("Nuevo archivo"));
    // Clic en una entrada ejecuta su acción y cierra el menú.
    let (x, y) = buscar(&p, "Explorador de archivos").expect(&p);
    clic(&mut a, x + 2, y);
    assert!(a.modal.is_none());
    assert_eq!(a.navegador, Some(PestanaNav::Archivos));
    // Clic fuera del menú lo cierra sin hacer nada.
    let p = pantalla(&mut a, 160, 40);
    let (x, y) = buscar(p.lines().next().unwrap(), "Ver").unwrap();
    clic(&mut a, x + 1, y);
    assert!(matches!(a.modal, Some(Modal::Menu { .. })));
    pantalla(&mut a, 160, 40);
    clic(&mut a, 150, 30);
    assert!(a.modal.is_none());
    assert_eq!(a.navegador, Some(PestanaNav::Archivos));
}

#[test]
fn compacto_con_la_barra_izquierda() {
    use jonesy_tui::layout::Vista;
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("otro.c", "int otra_funcion(void) { return 7; }\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    let p = pantalla(&mut a, 80, 24);
    assert!(p.contains("printf"));
    // La barra izquierda ocupa toda la pantalla.
    a.accion(jonesy_tui::accion::Accion::Explorador);
    let p = pantalla(&mut a, 80, 24);
    assert_eq!(a.vista, Vista::Navegador);
    assert!(p.contains("otro.c") && !p.contains("printf"), "{p}");
    let izq = a.areas.izquierdo.expect("barra izquierda");
    assert_eq!(izq.width, 80);
    // Esc vuelve al código.
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    let p = pantalla(&mut a, 80, 24);
    assert_eq!(a.vista, Vista::Codigo);
    assert!(p.contains("printf"));
    // Abrir un archivo desde la barra muestra el editor con ese archivo.
    a.accion(jonesy_tui::accion::Accion::Explorador);
    let p = pantalla(&mut a, 80, 24);
    let (x, y) = buscar(&p, "otro.c").unwrap();
    clic(&mut a, x, y);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 80, 24);
    assert_eq!(a.buf().buf.nombre(), "otro.c");
    assert!(p.contains("otra_funcion"), "{p}");
    // Al agrandar la terminal la barra queda al costado del editor.
    a.accion(jonesy_tui::accion::Accion::Explorador);
    let p = pantalla(&mut a, 160, 40);
    let izq = a.areas.izquierdo.expect("barra izquierda");
    assert!(izq.width < 80 && a.areas.editor.is_some());
    assert!(p.contains("otra_funcion"));
}

#[test]
#[cfg(unix)] // sh, gcc y gdb
fn programa_que_revienta_se_explica_y_f5_va_a_la_linea() {
    for herramienta in ["gcc", "gdb"] {
        if std::process::Command::new(herramienta)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    // El NULL llega en tiempo de ejecución y el fallo ocurre dentro de strlen (libc).
    let codigo = "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\nsize_t largo(const char *s)\n{\n    return strlen(s);\n}\n\nint main(void)\n{\n    char *s = getenv(\"JONESY_NO_EXISTE\");\n    printf(\"%zu\\n\", largo(s));\n    return 0;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    pantalla(&mut a, 120, 40);
    a.accion(jonesy_tui::accion::Accion::Ejecutar);
    esperar(&mut a, &rx, |a| a.ultimo_fallo.is_some());
    assert_eq!(a.ultimo_fallo.unwrap().senal, "SIGSEGV");
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("Violación de segmento"), "{p}");
    assert!(p.contains("[F5 Ver dónde falló]"), "{p}");
    // F5 no se detiene en main: corre hasta el fallo y muestra la línea del proyecto
    // (la 7, dentro de largo), no la de strlen.
    tecla(&mut a, KeyCode::F(5), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.depuracion
            .as_ref()
            .and_then(|d| d.ubicacion.as_ref())
            .is_some_and(|(_, l)| *l == 7)
    });
    let d = a.depuracion.as_ref().unwrap();
    assert!(
        d.estado.contains("SIGSEGV") && d.estado.contains("largo"),
        "{}",
        d.estado
    );
    assert!(d.consola.iter().any(|l| l.contains("puntero NULL")));
    assert_eq!(
        a.buf().buf.linea_columna().0,
        6,
        "el editor salta a la línea"
    );
    a.accion(jonesy_tui::accion::Accion::Detener);
}

#[test]
#[cfg(unix)] // make y sh
fn probar_muestra_los_fallos_en_su_linea() {
    if std::process::Command::new("make")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    // Un ejercicio cuyo «make test» imprime lo que imprime p1_test.
    let receta = "test:\n\t@printf '  [CORRIENDO] suma ... PASÓ (0.01 ms)\\n  [CORRIENDO] resta ... \\n  [FALLO] prueba.c:4: ASSERT_INT_EQ(1, resta(3, 1))\\n    en test: resta\\n    esperado: igual a 1\\n    obtenido: 2\\n  [RESULTADO] FALLÓ (0.01 ms)\\n'; exit 1\n";
    let dir = proyecto(&[
        ("ejercicios/ej1/Makefile", receta),
        (
            "ejercicios/ej1/prueba.c",
            "#include \"p1_test.h\"\n\nTEST(resta)\n{\n    ASSERT_INT_EQ(1, resta(3, 1));\n}\n",
        ),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ejercicios/ej1/prueba.c"), true);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("[^F6 Probar]"), "{p}");
    tecla(&mut a, KeyCode::F(6), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Pruebas:"))
    });
    assert_eq!(a.mensaje.as_ref().unwrap().0, "Pruebas: 1 pasan, 1 fallan.");
    assert_eq!(a.pestana, Pestana::Problemas);
    let d = &a.diag_compilador[0];
    assert_eq!(d.linea, 4);
    assert!(d
        .archivo
        .as_deref()
        .unwrap()
        .ends_with("ejercicios/ej1/prueba.c"));
    assert_eq!(
        d.resumen.as_deref(),
        Some("La prueba falló «resta» — esperado: igual a 1, obtenido: 2")
    );
    // En pantalla (otras herramientas instaladas pueden sumar hallazgos antes en la lista).
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("La prueba falló «resta»"), "{p}");
    // Sin objetivo test, se avisa en vez de correr nada.
    let vacio = proyecto(&[("main.c", MAIN)]);
    let (mut b, _rx) = app(vacio.path(), false);
    b.accion(jonesy_tui::accion::Accion::Probar);
    assert!(b.mensaje.as_ref().unwrap().0.starts_with("No hay pruebas"));
}

#[test]
#[cfg(unix)] // gcc y valgrind
fn revisar_memoria_explica_errores_y_fugas_en_su_linea() {
    for herramienta in ["gcc", "valgrind"] {
        if std::process::Command::new(herramienta)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    let codigo = "#include <stdlib.h>\n\nint main(void)\n{\n    int *v = malloc(3 * sizeof *v);\n    v[3] = 1;\n    return 0;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::RevisarMemoria);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Memoria:"))
    });
    assert_eq!(
        a.mensaje.as_ref().unwrap().0,
        "Memoria: 2 error(es), 12 bytes perdidos (mirá Problemas)."
    );
    let d: Vec<(usize, String)> = a
        .diag_compilador
        .iter()
        .map(|d| (d.linea, d.resumen.clone().unwrap_or_default()))
        .collect();
    assert!(
        d.iter()
            .any(|(l, r)| *l == 6 && r.starts_with("Escritura fuera de la memoria pedida")),
        "{d:#?}"
    );
    assert!(
        d.iter()
            .any(|(l, r)| *l == 5 && r.starts_with("Fuga de memoria: 12 bytes")),
        "{d:#?}"
    );
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("(valgrind)"), "{p}");
}

#[test]
#[cfg(unix)]
fn revisar_la_memoria_de_un_programa_que_lee_del_teclado() {
    for herramienta in ["gcc", "valgrind"] {
        if std::process::Command::new(herramienta)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    // Sin teclado, scanf recibiría EOF y el programa no llegaría al malloc.
    let codigo = "#include <stdio.h>\n#include <stdlib.h>\n\nint main(void)\n{\n    int n = 0;\n    if (scanf(\"%d\", &n) != 1) {\n        return 2;\n    }\n    int *v = malloc(n * sizeof *v);\n    printf(\"pedí %d\\n\", n);\n    return v == NULL;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    pantalla(&mut a, 120, 40);
    a.accion(jonesy_tui::accion::Accion::RevisarMemoria);
    assert_eq!(a.pestana, Pestana::Ejecucion);
    assert_eq!(a.foco, Foco::Inferior);
    // Se escribe la entrada en la terminal (valgrind no muestra nada: su informe va a
    // un archivo).
    std::thread::sleep(Duration::from_millis(1500));
    escribir(&mut a, "4");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Memoria:"))
    });
    assert_eq!(
        a.mensaje.as_ref().unwrap().0,
        "Memoria: 1 error(es), 16 bytes perdidos (mirá Problemas)."
    );
    assert!(a.ejecucion.as_ref().unwrap().texto().contains("pedí 4"));
    assert!(
        a.diag_compilador.iter().any(|d| d.linea == 10
            && d.resumen
                .as_deref()
                .unwrap_or("")
                .starts_with("Fuga de memoria: 16 bytes")),
        "{:#?}",
        a.diag_compilador
    );
}

#[test]
#[cfg(unix)]
fn revisar_memoria_con_un_informe_de_addresssanitizer() {
    // Sin valgrind, Revisar la memoria compila con -fsanitize=address; acá un objetivo
    // memcheck que da el informe de ASan (el de valgrind no se reconoce) basta.
    if std::process::Command::new("valgrind")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let informe = include_str!("../../jonesy-core/tests/datos/asan_salida.txt");
    let dir = proyecto(&[
        ("m.c", "/* … */\n"),
        ("asan.txt", informe),
        ("Makefile", "memcheck:\n\t@cat asan.txt; exit 1\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("m.c"), true);
    a.accion(jonesy_tui::accion::Accion::RevisarMemoria);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Memoria:"))
    });
    assert_eq!(
        a.mensaje.as_ref().unwrap().0,
        "Memoria: 8 error(es), 16 bytes perdidos (mirá Problemas)."
    );
    assert!(a
        .diag_compilador
        .iter()
        .any(|d| d.linea == 16 && d.resumen.as_deref().unwrap_or("").starts_with("free doble")));
    assert_eq!(a.pestana, Pestana::Problemas);
}

#[test]
fn menus_por_letra_y_separadores() {
    use jonesy_tui::accion::Accion;
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    let p = pantalla(&mut a, 140, 40);
    let barra = p.lines().next().unwrap();
    assert!(barra.contains("Construir  Depurar  Git"), "{barra}");
    assert!(
        !barra.contains("Herramientas"),
        "Herramientas pasó a la configuración"
    );
    let indice = |a: &App| match a.modal {
        Some(Modal::Menu { indice, sel }) => Some((indice, sel)),
        _ => None,
    };
    // Alt+D abre Depurar (el quick-doc queda en F4).
    tecla(&mut a, KeyCode::Char('d'), KeyModifiers::ALT);
    assert_eq!(indice(&a), Some((4, 0)));
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("Iniciar depuración / continuar"), "{p}");
    // Con un menú abierto, la letra de otro lo abre: g → Git.
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::NONE);
    assert_eq!(indice(&a), Some((5, 0)));
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // F10 y la letra: Editar, cuyo Alt+E es del explorador.
    tecla(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::NONE);
    assert_eq!(indice(&a), Some((1, 0)));
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    assert!(
        a.modal.is_none() && a.navegador.is_some(),
        "Alt+E sigue siendo el explorador"
    );
    // ↓ saltea los separadores: en Archivo, después de «Abrir proyecto» viene «Guardar».
    tecla(&mut a, KeyCode::Char('a'), KeyModifiers::ALT);
    for _ in 0..3 {
        tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    }
    let (i, sel) = indice(&a).unwrap();
    let menus = jonesy_tui::accion::menus(false);
    assert_eq!(
        menus[i].items[sel],
        jonesy_tui::accion::Entrada::Accion(Accion::Guardar)
    );
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("Configuración del entorno…"), "{p}");
    assert!(p.contains("├") || p.contains("─────"), "separadores: {p}");
}

#[test]
fn configuracion_del_entorno_por_solapas() {
    use jonesy_tui::tema::{self, Tema};
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::Configuracion);
    // Plugins.
    tecla(&mut a, KeyCode::Right, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("Nuevo plugin…") && p.contains("Recargar los plugins"),
        "{p}"
    );
    // Apariencia: Enter sobre Tema lo cambia y la pantalla sigue abierta.
    tecla(&mut a, KeyCode::Char('4'), KeyModifiers::NONE);
    let antes = tema::actual();
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_ne!(tema::actual(), antes);
    assert!(matches!(
        a.modal,
        Some(Modal::Configuracion { pestana: 3, .. })
    ));
    tema::usar(Tema::Oscuro);
    // Compilador y formato: muestra el comando de F6 y abre .jonesy.toml (lo crea).
    tecla(&mut a, KeyCode::Char('3'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("Compilar (F6)") && p.contains("gcc"), "{p}");
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    assert!(dir.path().join(".jonesy.toml").is_file());
    assert_eq!(a.buf().buf.nombre(), ".jonesy.toml");
    // En examen no se edita la configuración del proyecto.
    let (mut e, _rx) = app(dir.path(), true);
    e.accion(jonesy_tui::accion::Accion::Configuracion);
    tecla(&mut e, KeyCode::Char('3'), KeyModifiers::NONE);
    tecla(&mut e, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut e, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut e, KeyCode::Enter, KeyModifiers::NONE);
    assert!(e.mensaje.as_ref().unwrap().0.contains("modo examen"));
}

#[test]
fn guia_estado_de_entrega_y_limpiar() {
    use jonesy_tui::accion::Accion;
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    a.accion(Accion::GuiaRapida);
    let p = pantalla(&mut a, 120, 50);
    assert!(
        p.contains("Guía rápida") && p.contains("Compilar — F6"),
        "{p}"
    );
    a.modal = None;
    // Un archivo suelto sin Makefile: limpiar borra su ejecutable.
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(Accion::LimpiarCompilacion);
    assert!(
        a.salida
            .first()
            .is_some_and(|(l, _)| l.contains("rm -f main")),
        "{:?}",
        a.salida.first()
    );
    // Estado de la entrega en examen.
    let (mut e, _rx) = app(dir.path(), true);
    e.accion(Accion::EstadoEntrega);
    let p = pantalla(&mut e, 120, 40);
    assert!(
        p.contains("Estado de la entrega") && p.contains("todavía no"),
        "{p}"
    );
}

#[test]
fn tema_turbo_pinta_como_turbo_c() {
    use jonesy_tui::tema::{self, Tema};
    use ratatui::style::Color;
    let dir = proyecto(&[
        ("main.c", MAIN),
        // La prueba mira el color verdadero: sin fijarlo depende de la terminal que corre los tests.
        (
            ".jonesy.toml",
            "[interfaz]\ntema = \"turbo\"\ncolores = \"24bit\"\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    assert_eq!(tema::actual(), Tema::Turbo);
    let mut t = Terminal::new(TestBackend::new(120, 30)).unwrap();
    t.draw(|f| jonesy_tui::dibujo::dibujar(f, &mut a)).unwrap();
    let buf = t.backend().buffer().clone();
    // Barra de menú gris con texto negro y la letra mnemónica roja.
    assert_eq!(buf[(5, 0)].bg, Color::Rgb(170, 170, 170));
    assert_eq!(buf[(2, 0)].symbol(), "A");
    assert_eq!(buf[(2, 0)].fg, Color::Rgb(170, 0, 0));
    assert_eq!(buf[(4, 0)].fg, Color::Rgb(0, 0, 0));
    // Editor azul.
    let z = a.zonas.editor.unwrap();
    assert_eq!(
        buf[(z.texto.x + 40, z.texto.y + 10)].bg,
        Color::Rgb(0, 0, 170)
    );
    // Menú abierto: la entrada elegida en verde.
    tecla(&mut a, KeyCode::Char('a'), KeyModifiers::ALT);
    t.draw(|f| jonesy_tui::dibujo::dibujar(f, &mut a)).unwrap();
    let buf = t.backend().buffer().clone();
    assert_eq!(buf[(5, 2)].bg, Color::Rgb(0, 170, 0));
    // Los nombres con o sin tilde.
    assert_eq!(Tema::de_nombre("fósforo"), Some(Tema::Fosforo));
    assert_eq!(Tema::de_nombre("daltónico"), Some(Tema::Daltonico));
    tema::usar(Tema::Oscuro);
}

#[test]
fn menu_plugins_lista_y_ejecuta_los_comandos() {
    if std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            ".jonesy/plugins/hola.py",
            "def comando_saludar(ctx):\n    return \"# Hola\\n\\ndesde el plugin\"\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Alt+L abre Plugins: pide los comandos al worker y se completa cuando llegan. La
    // selección va al primer comando (los títulos de sección no se eligen).
    tecla(&mut a, KeyCode::Char('l'), KeyModifiers::ALT);
    esperar(&mut a, &rx, |a| !a.comandos_plugins.is_empty());
    let p = pantalla(&mut a, 140, 40);
    let barra = p.lines().next().unwrap();
    assert!(barra.contains("Git  Plugins  Ayuda"), "{barra}");
    assert!(
        p.contains("Plugins Python") && p.contains("hola: saludar"),
        "{p}"
    );
    assert!(p.contains("Herramientas para este archivo"), "{p}");
    assert!(
        p.contains("Configurar plugins…") && p.contains("Recargar los plugins"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("desde el plugin"), "{p}");
    // Configurar plugins abre la solapa Plugins de la configuración.
    a.modal = None;
    a.accion(jonesy_tui::accion::Accion::ConfigurarPlugins);
    assert!(matches!(
        a.modal,
        Some(Modal::Configuracion { pestana: 1, .. })
    ));
    // Sin plugins, el menú lo dice.
    let vacio = proyecto(&[("main.c", MAIN)]);
    let (mut b, _rx) = app(vacio.path(), false);
    tecla(&mut b, KeyCode::Char('l'), KeyModifiers::ALT);
    let p = pantalla(&mut b, 140, 40);
    assert!(p.contains("(ninguno en .jonesy/plugins)"), "{p}");
}

#[test]
fn atajos_de_la_barra_izquierda_se_ven_completos() {
    use jonesy_tui::navegador::PestanaNav;
    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            "Makefile",
            "## Compila todo el trabajo práctico con sus bibliotecas y ejercicios\nall:\n\t@true\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.accion(jonesy_tui::accion::Accion::Explorador);
    let p = pantalla(&mut a, 120, 30);
    let ancho = a.areas.izquierdo.unwrap().width;
    assert!(ancho <= 34, "barra angosta: {ancho}");
    for atajo in [
        "n nuevo",
        "m carpeta",
        "F2 renombrar",
        "Supr borrar",
        "r relee",
    ] {
        assert!(p.contains(atajo), "falta «{atajo}»:\n{p}");
    }
    a.navegador = Some(PestanaNav::Proyecto);
    let p = pantalla(&mut a, 120, 30);
    for atajo in ["Enter corre", "→← despliega", "r relee"] {
        assert!(p.contains(atajo), "falta «{atajo}»:\n{p}");
    }
    // Y el pie entra en una barra todavía más angosta, con más líneas.
    let lineas = jonesy_tui::dibujo::pie_atajos(
        &[
            "n nuevo",
            "m carpeta",
            "F2 renombrar",
            "Supr borrar",
            "r relee",
        ],
        20,
    );
    assert!(lineas.iter().all(|l| l.chars().count() <= 20), "{lineas:?}");
    assert_eq!(lineas.join(" · ").matches(" · ").count(), 4);
}

#[test]
#[cfg(unix)] // make y sh
fn pruebas_de_otros_frameworks_en_sarif() {
    if std::process::Command::new("make")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let sarif = r#"{"version": "2.1.0", "runs": [{"tool": {"driver": {"name": "cmocka"}}, "results": [{"kind": "pass", "message": {"text": "ok"}}, {"kind": "fail", "level": "error", "message": {"text": "esperado 4, obtenido 5"}, "properties": {"test": "suma"}, "locations": [{"physicalLocation": {"artifactLocation": {"uri": "prueba.c"}, "region": {"startLine": 3}}}]}]}]}"#;
    // 1. El SARIF en la salida de make test.
    let receta = format!("test:\n\t@echo '{sarif}'; exit 1\n");
    let dir = proyecto(&[
        ("Makefile", receta.as_str()),
        ("prueba.c", "#include <assert.h>\n\nvoid suma(void) {}\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("prueba.c"), true);
    a.accion(jonesy_tui::accion::Accion::Probar);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Pruebas:"))
    });
    assert_eq!(a.mensaje.as_ref().unwrap().0, "Pruebas: 1 pasan, 1 fallan.");
    let d = &a.diag_compilador[0];
    assert_eq!(d.linea, 3);
    assert_eq!(d.resumen.as_deref(), Some("La prueba falló «suma»"));
    assert_eq!(d.herramienta.as_deref(), Some("cmocka"));

    // 2. Otro comando ([pruebas] comando) que deja el SARIF en un archivo.
    let guion = format!("printf '%s' '{sarif}' > resultados.sarif\necho listo\n");
    let dir = proyecto(&[
        ("prueba.c", "#include <assert.h>\n\nvoid suma(void) {}\n"),
        ("pruebas.sh", guion.as_str()),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n[pruebas]\ncomando = \"sh pruebas.sh\"\nsarif = \"resultados.sarif\"\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("prueba.c"), true);
    a.accion(jonesy_tui::accion::Accion::Probar);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Pruebas:"))
    });
    assert_eq!(a.mensaje.as_ref().unwrap().0, "Pruebas: 1 pasan, 1 fallan.");
}

#[test]
fn diagnostico_del_entorno_desde_ayuda() {
    // Sin las pruebas de humo (gcc, gdb, valgrind): cargan la máquina mientras corren
    // las demás pruebas que usan gdb.
    std::env::set_var("JONESY_DOCTOR_RAPIDO", "1");
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, rx) = app(dir.path(), false);
    a.accion(jonesy_tui::accion::Accion::Doctor);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 130, 60);
    assert!(p.contains("Diagnóstico del entorno"), "{p}");
    assert!(p.contains("Compilación") && p.contains("Proyecto"), "{p}");
}

#[test]
fn bienvenida_la_primera_vez_y_desde_ayuda() {
    let _entorno = entorno_exclusivo();
    // El estado del usuario (marca de «ya vista») en un directorio propio de la prueba:
    // un subdirectorio para no depender de lo que hagan las demás.
    estado_de_prueba();
    let base = std::path::PathBuf::from(std::env::var_os("JONESY_ESTADO").unwrap());
    let propio = base.join("bienvenida");
    std::fs::create_dir_all(&propio).unwrap();
    std::env::set_var("JONESY_ESTADO", &propio);
    let dir = proyecto(&[("main.c", MAIN)]);
    let abrir = |examen: bool| {
        let (tx, rx) = channel();
        let op = Opciones {
            raiz: dir.path().to_path_buf(),
            archivos: vec![],
            examen,
            ascii: false,
            telemetria: false,
            bienvenida: true,
            simulacro: None,
        };
        (App::nueva(op, tx), rx)
    };
    let (mut a, _rx) = abrir(false);
    assert!(
        matches!(a.modal, Some(Modal::Bienvenida { .. })),
        "primera vez"
    );
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("Te damos la bienvenida a jonesy"), "{p}");
    assert!(p.contains("Ctrl+F6") && p.contains("Tu entorno"), "{p}");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    // Ya vista: no vuelve a aparecer…
    let (b, _rx) = abrir(false);
    assert!(b.modal.is_none());
    // …salvo que se pida verla siempre (Espacio), y queda en Ayuda.
    let (mut c, _rx) = abrir(false);
    c.accion(jonesy_tui::accion::Accion::Bienvenida);
    tecla(&mut c, KeyCode::Char(' '), KeyModifiers::NONE);
    assert!(matches!(
        c.modal,
        Some(Modal::Bienvenida { siempre: true, .. })
    ));
    tecla(&mut c, KeyCode::Enter, KeyModifiers::NONE);
    let (d, _rx) = abrir(false);
    assert!(matches!(d.modal, Some(Modal::Bienvenida { .. })));
    // En examen nunca.
    let (e, _rx) = abrir(true);
    assert!(!matches!(e.modal, Some(Modal::Bienvenida { .. })));
    std::env::set_var("JONESY_ESTADO", &base);
}

#[test]
fn edicion_pares_comentarios_lineas_y_espacios() {
    let dir = proyecto(&[
        ("main.c", "int a;   \nint b;\n"),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n[formato]\nlimpiar_espacios = true\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Los espacios del final se ven (el cursor está en otra línea).
    let pos = a.buf().buf.linea_columna_a_pos(1, 0);
    a.buf_mut().buf.mover_a(pos, false);
    let p = pantalla(&mut a, 100, 20);
    assert!(p.contains("int a;···"), "{p}");
    // Paréntesis que se cierran solos y se saltean.
    tecla(&mut a, KeyCode::End, KeyModifiers::CONTROL);
    escribir(&mut a, "f(x)");
    assert!(a.buf().buf.contenido().ends_with("f(x)"));
    // La pareja del cursor se resalta.
    tecla(&mut a, KeyCode::Left, KeyModifiers::NONE);
    let mut t = Terminal::new(TestBackend::new(100, 20)).unwrap();
    t.draw(|f| jonesy_tui::dibujo::dibujar(f, &mut a)).unwrap();
    let z = a.zonas.editor.unwrap();
    let buf = t.backend().buffer().clone();
    let fila = z.texto.y + 2;
    let subrayadas = (z.texto.x..z.texto.x + 10)
        .filter(|&x| {
            buf[(x, fila)]
                .modifier
                .contains(ratatui::style::Modifier::UNDERLINED)
        })
        .count();
    assert_eq!(subrayadas, 2, "( y ) resaltados");
    // Ctrl+/ comenta y descomenta; Ctrl+D duplica; Alt+↑ sube la línea.
    tecla(&mut a, KeyCode::Char('/'), KeyModifiers::CONTROL);
    assert!(a.buf().buf.contenido().ends_with("// f(x)"));
    tecla(&mut a, KeyCode::Char('7'), KeyModifiers::CONTROL);
    assert!(a.buf().buf.contenido().ends_with("\nf(x)"));
    tecla(&mut a, KeyCode::Char('d'), KeyModifiers::CONTROL);
    tecla(&mut a, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(a.buf().buf.contenido(), "int a;   \nint b;\nf(x)\nf(x)");
    tecla(&mut a, KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(a.buf().buf.contenido(), "int a;   \nf(x)\nint b;\nf(x)");
    // Al guardar se limpian los espacios del final ([formato] limpiar_espacios).
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    let guardado = std::fs::read_to_string(dir.path().join("main.c")).unwrap();
    assert_eq!(guardado, "int a;\nf(x)\nint b;\nf(x)");
}

#[test]
fn buscar_y_reemplazar_una_por_una_y_todas() {
    let dir = proyecto(&[
        ("main.c", "int max = 1;\nint y = max + MAX;\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.buf_mut().buf.mover_a(0, false);
    tecla(&mut a, KeyCode::Char('h'), KeyModifiers::CONTROL);
    escribir(&mut a, "max");
    tecla(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    escribir(&mut a, "tope");
    tecla(&mut a, KeyCode::Char('m'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("2 coincidencia(s)") && p.contains("[x] mayúsculas"),
        "{p}"
    );
    // Enter elige la primera; Enter de nuevo la reemplaza y elige la siguiente.
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        a.buf().buf.contenido(),
        "int tope = 1;\nint y = max + MAX;\n"
    );
    assert_eq!(a.buf().buf.texto_seleccionado().as_deref(), Some("max"));
    // F3 la saltea; Alt+T reemplaza todas (sin distinguir mayúsculas).
    tecla(&mut a, KeyCode::F(3), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('m'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('t'), KeyModifiers::ALT);
    assert_eq!(
        a.buf().buf.contenido(),
        "int tope = 1;\nint y = tope + tope;\n"
    );
    assert!(a.mensaje.as_ref().unwrap().0.starts_with("2 reemplazo(s)"));
    // Un solo Ctrl+Z deshace el «todas».
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert_eq!(
        a.buf().buf.contenido(),
        "int tope = 1;\nint y = max + MAX;\n"
    );
}

#[test]
fn definicion_volver_y_esquema() {
    use jonesy_tui::navegador::PestanaNav;
    let principal = "#include \"lib.h\"\n\nint main(void)\n{\n    return suma(1, 2);\n}\n";
    let dir = proyecto(&[
        ("main.c", principal),
        ("lib.h", "int suma(int a, int b);\n"),
        (
            "lib.c",
            "#include \"lib.h\"\n\nint suma(int a, int b)\n{\n    return a + b;\n}\n",
        ),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(4, 13);
    a.buf_mut().buf.mover_a(pos, false);
    // F12 va a la definición (en lib.c, no al prototipo de lib.h).
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert_eq!(a.buf().buf.nombre(), "lib.c");
    assert_eq!(a.buf().buf.linea_columna().0, 2);
    // Alt+← vuelve.
    tecla(&mut a, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(a.buf().buf.nombre(), "main.c");
    assert_eq!(a.buf().buf.cursor, pos);
    // Una función de la biblioteca estándar: lo dice.
    a.buf_mut()
        .buf
        .reemplazar_todo("int main(void) { printf(\"x\"); }\n");
    a.buf_mut().buf.mover_a(19, false);
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert!(a
        .mensaje
        .as_ref()
        .unwrap()
        .0
        .contains("biblioteca estándar"));
    // Ctrl+clic sobre «main» la encuentra en el mismo buffer (sin guardar).
    pantalla(&mut a, 120, 30);
    let z = a.zonas.editor.unwrap();
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    a.evento(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: z.texto.x + 5,
        row: z.texto.y,
        modifiers: KeyModifiers::CONTROL,
    }));
    assert!(
        a.mensaje.as_ref().unwrap().0.contains("main.c:1"),
        "{:?}",
        a.mensaje
    );
    // Esquema (Alt+S): las funciones del archivo; Enter salta.
    a.abrir_archivo(&dir.path().join("lib.c"), true);
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::ALT);
    assert_eq!(a.navegador, Some(PestanaNav::Esquema));
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Esquema") && p.contains("suma"), "{p}");
    a.buf_mut().buf.mover_a(0, false);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.buf().buf.linea_columna().0, 2);
    assert_eq!(a.foco, Foco::Editor);
}

#[test]
fn buscar_en_el_proyecto_con_panel_de_resultados() {
    let dir = proyecto(&[
        (
            "main.c",
            "int total = 0;\nint main(void) { return total; }\n",
        ),
        ("libs/a/a.c", "int subtotal(void);\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    tecla(&mut a, KeyCode::F(3), KeyModifiers::CONTROL);
    tecla(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    escribir(&mut a, "total");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.pestana, Pestana::Busqueda);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Búsqueda (3)"), "{p}");
    assert!(
        p.contains("libs/a/a.c:1") || p.contains(r"libs\a\a.c:1"),
        "{p}"
    );
    // Palabra completa: subtotal no cuenta. Alt+F llega en cualquier terminal.
    tecla(&mut a, KeyCode::Char('f'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('p'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Búsqueda (2)"), "{p}");
    // Enter abre el resultado y elige lo encontrado.
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.buf().buf.linea_columna().0, 1);
    assert_eq!(a.buf().buf.texto_seleccionado().as_deref(), Some("total"));
}

#[test]
fn marcadores_problemas_y_lineas_que_se_corren() {
    let dir = proyecto(&[
        ("main.c", "int a;\nint b;\nint c;\nint d;\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    let main = jonesy_core::canonica(&dir.path().join("main.c"));
    a.abrir_archivo(&main, true);
    // Marcadores en las líneas 2 y 4; Shift+F2 va de uno a otro.
    let pos = a.buf().buf.linea_columna_a_pos(1, 0);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(2), KeyModifiers::CONTROL);
    let pos = a.buf().buf.linea_columna_a_pos(3, 0);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(2), KeyModifiers::CONTROL);
    let p = pantalla(&mut a, 100, 20);
    assert_eq!(p.matches('◆').count(), 2, "{p}");
    tecla(&mut a, KeyCode::F(2), KeyModifiers::SHIFT);
    assert_eq!(a.buf().buf.linea_columna().0, 1, "da la vuelta al primero");
    // Una línea nueva arriba corre los marcadores y los breakpoints.
    a.alternar_breakpoint(2);
    a.buf_mut().buf.mover_a(0, false);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.marcadores.contains(&(main.clone(), 3)) && a.marcadores.contains(&(main.clone(), 5)));
    assert!(a.breakpoints.iter().any(|(_, l)| *l == 4));
    // La lista de marcadores.
    a.accion(jonesy_tui::accion::Accion::Marcadores);
    let p = pantalla(&mut a, 100, 20);
    assert!(p.contains("main.c:3") && p.contains("int b;"), "{p}");
    a.modal = None;
    // Problemas siguiente/anterior sin abrir el panel.
    a.diag_compilador = jonesy_core::diagnostico::parsear_gcc(
        "main.c:2:5: error: uno\nmain.c:5:5: warning: dos\n",
        &jonesy_core::canonica(dir.path()),
    );
    a.buf_mut().buf.mover_a(0, false);
    tecla(&mut a, KeyCode::Char('n'), KeyModifiers::ALT);
    assert_eq!(a.buf().buf.linea_columna(), (1, 4));
    assert!(a.mensaje.as_ref().unwrap().0.starts_with("1/2: uno"));
    tecla(&mut a, KeyCode::Char('n'), KeyModifiers::ALT);
    assert_eq!(a.buf().buf.linea_columna().0, 4);
    tecla(
        &mut a,
        KeyCode::Char('N'),
        KeyModifiers::ALT | KeyModifiers::SHIFT,
    );
    assert_eq!(a.buf().buf.linea_columna().0, 1);
    assert!(!a.panel_inferior || a.pestana != Pestana::Problemas || a.foco == Foco::Editor);
}

#[test]
fn cascada_de_errores_y_columna_subrayada() {
    if !es_gnu_gcc() {
        return;
    }
    // Falta un «;»: gcc se queja de esa línea y además de la variable que no llegó a
    // declararse.
    let codigo = "int main(void)\n{\n    int v[3]\n    v[0] = 1;\n    return 0;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| !a.diag_compilador.is_empty());
    assert!(
        a.mensaje
            .as_ref()
            .unwrap()
            .0
            .contains("Empezá por el primero: main.c:"),
        "{:?}",
        a.mensaje
    );
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("▶ empezá por acá"), "{p}");
    assert!(p.contains("(¿consecuencia del primero?)"), "{p}");
    // La columna del error se subraya en el editor.
    let mut t = Terminal::new(TestBackend::new(160, 40)).unwrap();
    t.draw(|f| jonesy_tui::dibujo::dibujar(f, &mut a)).unwrap();
    let z = a.zonas.editor.unwrap();
    let buf = t.backend().buffer().clone();
    let subrayadas = (0..4u16)
        .flat_map(|fila| (z.texto.x..z.texto.x + 20).map(move |x| (x, z.texto.y + fila)))
        .filter(|&(x, y)| {
            buf[(x, y)]
                .modifier
                .contains(ratatui::style::Modifier::UNDERLINED)
        })
        .count();
    assert!(subrayadas > 0, "algún token subrayado");
}

#[test]
#[cfg(unix)] // gcc y sh
fn casos_entrada_argumentos_medida_y_cuelgue() {
    if std::process::Command::new("gcc")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let suma = "#include <stdio.h>\n\nint main(int argc, char *argv[])\n{\n    int a, b;\n    if (argc > 1) {\n        printf(\"%s\\n\", argv[1]);\n    }\n    if (scanf(\"%d %d\", &a, &b) == 2) {\n        printf(\"%d\\n\", a + b);\n    }\n    return 0;\n}\n";
    let dir = proyecto(&[
        ("suma.c", suma),
        ("entrada1.txt", "1 2\n"),
        ("salida1.txt", "3\n"),
        ("entrada2.txt", "2 2\n"),
        ("salida2.txt", "5\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("suma.c"), true);
    // Comparar con las salidas esperadas: uno coincide y otro no.
    a.accion(jonesy_tui::accion::Accion::CompararSalidas);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Casos { .. }))
    });
    assert!(a
        .mensaje
        .as_ref()
        .unwrap()
        .0
        .starts_with("Casos: 1 de 2 coinciden"));
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("✓ entrada1") && p.contains("1 línea(s) distintas"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(matches!(a.modal, Some(Modal::Diff { .. })));
    a.modal = None;
    // Elegir la entrada para Ctrl+F5 y los argumentos.
    a.accion(jonesy_tui::accion::Accion::EjecutarConEntrada);
    escribir(&mut a, "entrada1");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    a.accion(jonesy_tui::accion::Accion::ArgumentosPrograma);
    escribir(&mut a, "\"dos palabras\"");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 30);
    assert!(p.contains("[^F5 Ejecutar < entrada1.txt]"), "{p}");
    a.accion(jonesy_tui::accion::Accion::Ejecutar);
    esperar(&mut a, &rx, |a| {
        a.ejecucion
            .as_ref()
            .is_some_and(|d| d.texto().contains("[proceso terminado"))
    });
    let texto = a.ejecucion.as_ref().unwrap().texto();
    assert!(
        texto.contains("dos palabras") && texto.contains("\n3"),
        "{texto}"
    );
    if jonesy_core::casos::time_gnu().is_some() {
        esperar(&mut a, &rx, |a| {
            a.mensaje
                .as_ref()
                .is_some_and(|(m, _, _)| m.starts_with("Terminó en"))
        });
    }
    // Lo recordado sobrevive a reabrir el proyecto.
    a.guardar_sesion();
    let (b, _rx) = app(dir.path(), false);
    assert_eq!(
        b.argumentos.values().next().map(String::as_str),
        Some("\"dos palabras\"")
    );
    assert!(b
        .entradas
        .values()
        .next()
        .unwrap()
        .ends_with("entrada1.txt"));
    // Un ciclo infinito: se avisa y Shift+F5 lo corta.
    #[cfg(target_os = "linux")]
    {
        let dir = proyecto(&[
            ("colgado.c", "int main(void)\n{\n    volatile long x = 0;\n    for (;;) {\n        x++;\n    }\n}\n"),
            (".jonesy.toml", "[ripley]\nactivo = false\n"),
        ]);
        let (mut a, rx) = app(dir.path(), false);
        a.abrir_archivo(&dir.path().join("colgado.c"), true);
        a.accion(jonesy_tui::accion::Accion::Ejecutar);
        esperar(&mut a, &rx, |a| {
            a.mensaje
                .as_ref()
                .is_some_and(|(m, _, _)| m.contains("ciclo infinito"))
        });
        tecla(&mut a, KeyCode::F(5), KeyModifiers::SHIFT);
        esperar(&mut a, &rx, |a| {
            a.mensaje
                .as_ref()
                .is_some_and(|(m, _, _)| m.contains("cortado"))
        });
        esperar(&mut a, &rx, |a| {
            !a.vigilar_programa
                || a.ejecucion
                    .as_ref()
                    .is_some_and(|d| d.texto().contains("[proceso terminado"))
        });
    }
}

#[test]
#[cfg(unix)] // make, sh, gcc y gdb
fn prueba_del_cursor_y_correr_hasta_el_cursor() {
    if std::process::Command::new("make")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    // Un «test_bin» que imprime como p1_test la prueba que se le pide con -k.
    let receta = "TEST_TARGET = test_bin\n\ntest_bin:\n\t@printf '#!/bin/sh\\necho \"  [CORRIENDO] $$2 ... PASÓ (0.01 ms)\"\\n' > test_bin && chmod +x test_bin\n";
    let dir = proyecto(&[
        ("ej1/Makefile", receta),
        ("ej1/prueba.c", "#include \"p1_test.h\"\n\nTEST(suma)\n{\n}\n\nTEST(resta)\n{\n    ASSERT_TRUE(1);\n}\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ej1/prueba.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(8, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(6), KeyModifiers::SHIFT);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Pruebas:"))
    });
    assert_eq!(a.mensaje.as_ref().unwrap().0, "Pruebas: pasan las 1.");
    assert!(
        a.salida
            .iter()
            .any(|(l, _)| l.contains("[CORRIENDO] resta")),
        "{:?}",
        a.salida
    );

    // Correr hasta el cursor (Ctrl+F10), arrancando y ya depurando.
    for h in ["gcc", "gdb"] {
        if std::process::Command::new(h)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    let codigo =
        "int main(void)\n{\n    int a = 1;\n    a = a + 1;\n    a = a * 3;\n    return a - 6;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(3, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(10), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| {
        a.depuracion
            .as_ref()
            .and_then(|d| d.ubicacion.as_ref())
            .is_some_and(|(_, l)| *l == 4)
    });
    let pos = a.buf().buf.linea_columna_a_pos(5, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(10), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| {
        a.depuracion
            .as_ref()
            .and_then(|d| d.ubicacion.as_ref())
            .is_some_and(|(_, l)| *l == 6)
    });
    a.accion(jonesy_tui::accion::Accion::Detener);
}

fn git(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Prueba",
            "-c",
            "user.email=prueba@localhost",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {:?}: stdout: {}, stderr: {}",
        args,
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
#[cfg(unix)] // git y sh
fn git_subir_traer_conflicto_mensaje_y_recordatorio() {
    if std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    for (k, v) in [
        ("GIT_AUTHOR_NAME", "Prueba"),
        ("GIT_AUTHOR_EMAIL", "prueba@localhost"),
        ("GIT_COMMITTER_NAME", "Prueba"),
        ("GIT_COMMITTER_EMAIL", "prueba@localhost"),
    ] {
        std::env::set_var(k, v);
    }
    let base = tempfile::tempdir().unwrap();
    let remoto = base.path().join("remoto.git");
    git(
        base.path(),
        &["init", "-q", "--bare", "-b", "main", "remoto.git"],
    );
    let dir = proyecto(&[
        ("a.c", "int x = 1;\n"),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n[interfaz]\nrecordar_commit_min = 0.001\n",
        ),
    ]);
    let d = dir.path();
    // Todo versionado o ignorado: así el recordatorio de commit (umbral mínimo en esta
    // prueba) no pisa los mensajes que se esperan hasta que haya cambios a propósito.
    std::fs::write(d.join(".gitignore"), ".jonesy/\n").unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "Primera versión"]);
    git(d, &["remote", "add", "origin", &remoto.to_string_lossy()]);
    let (mut a, rx) = app(d, false);
    a.refrescar_git();
    // Subir: sin rama remota todavía, la crea.
    a.accion(jonesy_tui::accion::Accion::GitSubir);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m == "Cambios subidos.")
    });
    // Otro clon sube un cambio en la misma línea.
    git(
        base.path(),
        &[
            "clone",
            "-q",
            "-b",
            "main",
            &remoto.to_string_lossy(),
            "otro",
        ],
    );
    std::fs::write(base.path().join("otro/a.c"), "int x = 2;\n").unwrap();
    git(
        &base.path().join("otro"),
        &["commit", "-qam", "Cambio del otro"],
    );
    git(&base.path().join("otro"), &["push", "-q"]);
    std::fs::write(d.join("a.c"), "int x = 3;\n").unwrap();
    git(d, &["commit", "-qam", "Cambio mío"]);
    a.refrescar_git();
    // Subir se rechaza: hay que traer primero.
    a.accion(jonesy_tui::accion::Accion::GitSubir);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.contains("primero traé"))
    });
    // Traer deja un conflicto, con la explicación de cómo resolverlo.
    a.accion(jonesy_tui::accion::Accion::GitTraer);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("Conflicto al traer") && p.contains("a.c"), "{p}");
    a.modal = None;
    // Resuelto el conflicto, el mensaje de commit se revisa.
    std::fs::write(d.join("a.c"), "int x = 5;\n").unwrap();
    git(d, &["add", "a.c"]);
    a.refrescar_git();
    a.accion(jonesy_tui::accion::Accion::GitCommit);
    escribir(&mut a, "cambios.");
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("genérico") && p.contains("punto final"), "{p}");
    a.modal = None;
    // Un commit «viejo», para que el recordatorio vea cambios sin commit hace rato.
    let ok = std::process::Command::new("git")
        .args(["commit", "-qm", "Resuelve el conflicto de x"])
        .env("GIT_COMMITTER_DATE", "2020-01-01T10:00:00")
        .current_dir(d)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    std::fs::write(d.join("a.c"), "int x = 6;\n").unwrap();
    a.refrescar_git();
    // Recordatorio: hay cambios sin commit (el umbral de la prueba es mínimo).
    std::thread::sleep(Duration::from_millis(100));
    a.tic();
    assert!(
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.contains("sin commit")),
        "{:?}",
        a.mensaje
    );
}

#[test]
fn maximizar_autoguardado_y_simulacro() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("consigna.md", "# Ejercicio\n\nSumar.\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    pantalla(&mut a, 160, 40);
    assert!(a.areas.consigna.is_some());
    // Alt+Z: el editor ocupa todo; Alt+Z otra vez vuelve.
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::ALT);
    pantalla(&mut a, 160, 40);
    assert!(a.areas.consigna.is_none() && a.areas.quickdoc.is_none());
    assert_eq!(a.areas.editor.unwrap().width, 160);
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::ALT);
    pantalla(&mut a, 160, 40);
    assert!(a.areas.consigna.is_some());

    // Simulacro: cronómetro en la barra y resumen al terminar con F12.
    a.accion(jonesy_tui::accion::Accion::Simulacro);
    for _ in 0..4 {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, "45");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.simulacro.is_some());
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("SIMULACRO") && p.contains("Terminar simulacro"),
        "{p}"
    );
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert!(a.simulacro.is_none());
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Fin del simulacro") && p.contains("de 45 min"),
        "{p}"
    );
    a.modal = None;
    // Cuando se acaba el tiempo, termina solo.
    a.empezar_simulacro(1);
    a.simulacro.as_mut().unwrap().duracion = Duration::from_millis(1);
    std::thread::sleep(Duration::from_millis(20));
    a.tic();
    assert!(a.simulacro.is_none() && matches!(a.modal, Some(Modal::Visor { .. })));

    // En el examen, la barra dice cuándo se guardó por última vez.
    let (mut e, _rx) = app(dir.path(), true);
    let p = pantalla(&mut e, 160, 40);
    assert!(p.contains("guardado hace"), "{p}");
}

#[test]
fn glosario_desde_las_explicaciones_y_tablas() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Una explicación que menciona términos del glosario los ofrece al pie.
    a.diag_compilador = jonesy_core::diagnostico::parsear_gcc(
        "main.c:3:5: warning: function returns address of local variable [-Wreturn-local-addr]\n",
        dir.path(),
    );
    a.foco = Foco::Inferior;
    a.pestana = Pestana::Problemas;
    a.panel_inferior = true;
    tecla(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    let p = pantalla(&mut a, 120, 50);
    assert!(p.contains("Glosario (g)") && p.contains("malloc"), "{p}");
    // g abre el glosario con esos términos primero; Enter muestra la ficha.
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::NONE);
    assert!(matches!(a.modal, Some(Modal::Paleta { .. })));
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 120, 50);
    assert!(p.contains("Glosario:"), "{p}");
    a.modal = None;
    // Las tablas de consulta.
    a.accion(jonesy_tui::accion::Accion::Tablas);
    let p = pantalla(&mut a, 120, 60);
    assert!(p.contains("Tablas de consulta") && p.contains("%zu"), "{p}");
}

#[test]
#[cfg(unix)] // sh
fn catalogo_de_reglas_y_f1_unificado() {
    let json = r#"{"reglas": [{"codigo": "X001", "titulo": "Nombres descriptivos", "descripcion": "Las variables se llaman por lo que guardan.", "sugerencia": "Renombrá la variable.", "ejemplo_incorrecto": "int a;", "ejemplo_correcto": "int cantidad;", "categoria": "Nomenclatura"}]}"#;
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("catalogo.json", json),
        (
            ".jonesy/integraciones/falsa.toml",
            "[[integracion]]\nnombre = \"falsa\"\ndescripcion = \"Herramienta de prueba\"\nbinario = \"\"\ncuando = \"manual\"\ncatalogo = \"cat catalogo.json\"\n",
        ),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Ayuda → Reglas de la cátedra: se carga en segundo plano y se lista.
    a.accion(jonesy_tui::accion::Accion::CatalogoReglas);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Paleta { .. }))
    });
    // (Si gaff y compañía están instalados, sus catálogos también aparecen: se filtra.)
    escribir(&mut a, "X001");
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("X001 · Nombres descriptivos"), "{p}");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 120, 50);
    assert!(p.contains("Así no") && p.contains("int cantidad;"), "{p}");
    a.modal = None;
    // F1 sobre un hallazgo de esa herramienta usa la misma ficha.
    a.diag_herramientas.insert(
        ("falsa".into(), dir.path().join("main.c")),
        vec![jonesy_core::Diagnostico {
            archivo: Some(dir.path().join("main.c")),
            linea: 1,
            columna: 1,
            mensaje: "nombre poco descriptivo".into(),
            codigo: Some("X001".into()),
            herramienta: Some("falsa".into()),
            origen: jonesy_core::Origen::Herramienta,
            enlace: Some("https://apunte/x001".into()),
            ..Default::default()
        }],
    );
    a.buf_mut().buf.mover_a(0, false);
    a.foco = Foco::Editor;
    tecla(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    let p = pantalla(&mut a, 120, 50);
    assert!(
        p.contains("Regla X001") && p.contains("Qué hacer") && p.contains("Apunte"),
        "{p}"
    );
}

#[test]
fn precedencia_de_la_linea() {
    let dir = proyecto(&[
        ("main.c", "int main(void)\n{\n    int x = 3;\n    if (x & 1 == 0) {\n        return 1;\n    }\n    return 0;\n}\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(3, 6);
    a.buf_mut().buf.mover_a(pos, false);
    a.accion(jonesy_tui::accion::Accion::Precedencia);
    let p = pantalla(&mut a, 120, 50);
    assert!(
        p.contains("x & (1 == 0)") && p.contains("comparaciones van antes"),
        "{p}"
    );
}

#[test]
fn recorrido_guiado_por_las_zonas() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("consigna.md", "# Ejercicio\n\nSumar.\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::Recorrido);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("Los menús · 1/8"), "{p}");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("El editor · 2/8"), "{p}");
    // El panel de abajo está cerrado: lo dice y cómo abrirlo.
    for _ in 0..4 {
        tecla(&mut a, KeyCode::Right, KeyModifiers::NONE);
    }
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("El panel de abajo") && p.contains("Está cerrado"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Left, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("La barra de estado · 5/8"), "{p}");
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());
}

#[test]
fn renombrar_en_su_ambito() {
    let dir = proyecto(&[
        (
            "main.c",
            "int contar(int n)\n{\n    int i = n;\n    return i;\n}\n\nint main(void)\n{\n    int i = 2;\n    return contar(i);\n}\n",
        ),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(2, 8);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::Char('r'), KeyModifiers::CONTROL);
    let p = pantalla(&mut a, 120, 40);
    assert!(
        p.contains("Renombrar «i»") && p.contains("2 apariciones en la función contar"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    escribir(&mut a, "while");
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("palabra reservada"), "{p}");
    for _ in 0..5 {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, "copia");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let texto = a.buf().buf.contenido();
    assert!(
        texto.contains("int copia = n;\n    return copia;")
            && texto.contains("int i = 2;\n    return contar(i);"),
        "{texto}"
    );
    // Un solo Ctrl+Z vuelve todo atrás.
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert!(!a.buf().buf.contenido().contains("copia"));
}

#[test]
#[cfg(unix)] // usa sh y make
fn entrega_avisa_si_no_compila() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("Makefile", "all:\n\tfalse\n"),
        (
            ".jonesy.toml",
            "[examen]\nduracion_min = 90\n[ripley]\nactivo = false\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), true);
    a.accion(jonesy_tui::accion::Accion::Compilar);
    esperar(&mut a, &rx, |a| {
        a.salida.iter().any(|l| l.0.contains("falló"))
    });
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("compilación FALLÓ") && p.contains("No corriste las pruebas"),
        "{p}"
    );
    // Cancelar no entrega.
    tecla(&mut a, KeyCode::Char('n'), KeyModifiers::NONE);
    assert!(!a.examen_entregado());
}

#[test]
#[cfg(unix)]
fn compilacion_espera_a_que_se_puedan_guardar_los_cambios() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        ("otro.c", "int otro;\n"),
        (
            ".jonesy.toml",
            "[compilar]\ncomando = 'cat main.c'\n[formato]\nlimpiar_espacios = true\n[ripley]\nactivo = false\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    let ruta = dir.path().join("main.c");
    let copia = dir.path().join("main.original");
    a.abrir_archivo(&ruta, true).unwrap();
    a.evento(Event::Paste("// versión nueva  \n".into()));
    let texto = a.buf().buf.contenido();
    a.abrir_archivo(&dir.path().join("otro.c"), true).unwrap();
    a.evento(Event::Paste("// otro cambio\n".into()));
    a.abrir_archivo(&ruta, true).unwrap();
    a.compilar_al_guardar = true;
    std::fs::rename(&ruta, &copia).unwrap();
    std::fs::create_dir(&ruta).unwrap();

    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    a.tic();
    assert!(!a.tareas_en_curso().iter().any(|t| t == "compilando"));
    assert!(a
        .mensaje
        .as_ref()
        .unwrap()
        .0
        .contains("No se pudo guardar main.c"));
    assert_eq!(a.buf().buf.contenido(), texto);
    assert!(a.buf().buf.modificado());
    assert!(!a.buf().buf.solo_lectura);
    assert_eq!(std::fs::read_to_string(&copia).unwrap(), MAIN);
    assert!(std::fs::read_to_string(dir.path().join("otro.c"))
        .unwrap()
        .contains("// otro cambio"));
    tecla(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
    assert!(!a.tareas_en_curso().iter().any(|t| t == "compilando"));

    std::fs::remove_dir(&ruta).unwrap();
    std::fs::rename(&copia, &ruta).unwrap();
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.salida.iter().any(|(l, _)| l == "// versión nueva")
    });
    assert!(!a.buf().buf.modificado());
    assert!(std::fs::read_to_string(&ruta)
        .unwrap()
        .starts_with("// versión nueva\n"));
}

#[test]
#[cfg(unix)]
fn entrega_espera_a_que_se_puedan_guardar_los_cambios() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            ".jonesy.toml",
            "[examen]\nverificar = 'cat main.c > verificado'\n[ripley]\nactivo = false\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), true);
    let ruta = dir.path().join("main.c");
    let copia = dir.path().join("main.original");
    let verificado = dir.path().join("verificado");
    a.evento(Event::Paste("// versión nueva\n".into()));
    let texto = a.buf().buf.contenido();

    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert!(matches!(a.modal, Some(Modal::Confirmar { .. })));
    std::fs::rename(&ruta, &copia).unwrap();
    std::fs::create_dir(&ruta).unwrap();
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(!a.examen.as_ref().unwrap().entregando);
    assert!(!a.examen_entregado());
    assert!(!verificado.exists());
    assert!(!dir.path().join(".jonesy/entrega").exists());
    assert!(a
        .mensaje
        .as_ref()
        .unwrap()
        .0
        .contains("No se pudo guardar main.c"));
    assert_eq!(a.buf().buf.contenido(), texto);
    assert!(a.buf().buf.modificado());
    assert!(!a.buf().buf.solo_lectura);

    std::fs::remove_dir(&ruta).unwrap();
    std::fs::rename(&copia, &ruta).unwrap();
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| a.examen_entregado());
    assert_eq!(std::fs::read_to_string(verificado).unwrap(), texto);
    let estado = &a.examen.as_ref().unwrap().estado;
    let paquete = dir.path().join(estado.paquete.as_ref().unwrap());
    let mut tar = tar::Archive::new(std::fs::File::open(paquete).unwrap());
    let mut entrada = tar
        .entries()
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.path().unwrap() == Path::new("entrega/main.c"))
        .unwrap();
    let mut entregado = String::new();
    std::io::Read::read_to_string(&mut entrada, &mut entregado).unwrap();
    assert_eq!(entregado, texto);
}

#[test]
#[cfg(unix)]
fn entrega_reintenta_fallas_de_bitacora_paquete_y_estado() {
    use jonesy_core::{sesion::EstadoExamen, verificar_entrega::verificar_paquete};

    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            ".jonesy.toml",
            "[examen]\nverificar = 'true'\n[ripley]\nactivo = false\n",
        ),
    ]);
    let estado = dir.path().join(".jonesy");
    let log = estado.join("telemetry.log");
    let salida = estado.join("entrega");
    let examen = EstadoExamen::ruta(&estado);
    std::fs::create_dir_all(&log).unwrap();
    let (mut a, rx) = app(dir.path(), true);

    fn intentar(a: &mut App, rx: &Receiver<Aviso>, error: &str) {
        tecla(a, KeyCode::F(12), KeyModifiers::NONE);
        assert!(matches!(a.modal, Some(Modal::Confirmar { .. })));
        tecla(a, KeyCode::Char('s'), KeyModifiers::NONE);
        esperar(a, rx, |a| !a.examen.as_ref().unwrap().entregando);
        assert!(!a.examen_entregado());
        assert!(!a.buf().buf.solo_lectura);
        assert!(a.modal.is_none());
        assert!(
            a.mensaje.as_ref().unwrap().0.contains(error),
            "{:?}",
            a.mensaje
        );
    }

    a.evento(Event::Paste("// antes de abrir la bitácora\n".into()));
    intentar(&mut a, &rx, "sincronizar la bitácora");
    assert!(!salida.exists());
    std::fs::remove_dir(&log).unwrap();

    std::fs::write(&salida, "impide crear la carpeta").unwrap();
    a.evento(Event::Paste("// antes de armar el paquete\n".into()));
    intentar(&mut a, &rx, "crear la carpeta de entrega");
    std::fs::remove_file(&salida).unwrap();

    let anterior = EstadoExamen::cargar(&estado).unwrap();
    std::fs::remove_file(&examen).unwrap();
    std::fs::create_dir(&examen).unwrap();
    a.evento(Event::Paste("// antes de persistir el examen\n".into()));
    intentar(&mut a, &rx, "guardar el estado del examen");
    assert_eq!(std::fs::read_dir(&salida).unwrap().count(), 0);
    std::fs::remove_dir(&examen).unwrap();
    anterior.guardar(&estado).unwrap();

    a.evento(Event::Paste("// reintento correcto\n".into()));
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| a.examen_entregado());
    let entrega = EstadoExamen::cargar(&estado).unwrap();
    let paquete = dir.path().join(entrega.paquete.as_ref().unwrap());
    let verificado = verificar_paquete(&paquete).unwrap();
    assert!(verificado.ok, "{:?}", verificado.chequeos);
    assert_eq!(verificado.pegados, 4);
    assert_eq!(entrega.sha256.as_deref(), Some(verificado.sha256.as_str()));
    assert_eq!(std::fs::read_dir(&salida).unwrap().count(), 2);
    let (reabierto, _rx) = app(dir.path(), true);
    assert!(reabierto.examen_entregado());
    assert!(reabierto.buf().buf.solo_lectura);
    assert!(reabierto
        .buf()
        .buf
        .contenido()
        .contains("// reintento correcto"));
}

#[test]
fn entrega_pide_ruta_para_el_buffer_sin_nombre_antes_de_confirmar() {
    let dir = proyecto(&[(".jonesy.toml", "[ripley]\nactivo = false\n")]);
    let (mut a, _rx) = app(dir.path(), true);
    assert!(a.buf().buf.ruta.is_none());
    escribir(&mut a, "int x;");
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert!(matches!(&a.modal, Some(Modal::GuardarComo { texto }) if texto == "main.c"));
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.buf().buf.modificado());
    assert!(!a.examen_entregado());
    assert!(!dir.path().join("main.c").exists());

    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("main.c")).unwrap(),
        "int x;"
    );
    assert!(!a.examen_entregado());
    tecla(&mut a, KeyCode::F(12), KeyModifiers::NONE);
    assert!(
        matches!(&a.modal, Some(Modal::Confirmar { mensaje, .. }) if mensaje.contains("· main.c"))
    );
}

#[test]
fn pausa_del_examen_con_codigo_del_docente() {
    let hash = jonesy_core::sha256_hex(b"profe123");
    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            ".jonesy.toml",
            &format!("[examen]\nduracion_min = 90\npausa_sha256 = \"{hash}\"\n[ripley]\nactivo = false\n"),
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), true);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::PausarExamen);
    escribir(&mut a, "otro");
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("****") && !p.contains("otro"), "{p}");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(!a.examen_en_pausa());
    a.accion(jonesy_tui::accion::Accion::PausarExamen);
    escribir(&mut a, "profe123");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.examen_en_pausa());
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("EN PAUSA"), "{p}");
    // En pausa no se edita.
    let antes = a.buf().buf.contenido();
    escribir(&mut a, "x");
    assert_eq!(a.buf().buf.contenido(), antes);
    // Reanudar no pide código.
    a.accion(jonesy_tui::accion::Accion::PausarExamen);
    assert!(!a.examen_en_pausa());
    escribir(&mut a, "x");
    assert_ne!(a.buf().buf.contenido(), antes);
    let e = jonesy_core::sesion::EstadoExamen::cargar(&dir.path().join(".jonesy")).unwrap();
    assert!(e.pausado_desde.is_none());
}

#[test]
fn signo_de_pregunta_muestra_los_atajos_del_panel() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::Explorador);
    tecla(&mut a, KeyCode::Char('?'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("Atajos: archivos") && p.contains("carpeta nueva"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // En el editor `?` se escribe.
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    let antes = a.buf().buf.contenido();
    tecla(&mut a, KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(a.modal.is_none());
    assert_ne!(a.buf().buf.contenido(), antes);
    // Desde el menú, en el editor: los atajos generales.
    a.accion(jonesy_tui::accion::Accion::AtajosPanel);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("Atajos de jonesy"), "{p}");
}

#[test]
fn exportar_preferencias_desde_la_configuracion() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    a.accion(jonesy_tui::accion::Accion::ExportarPreferencias);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Exportar preferencias a"), "{p}");
    // Reemplaza la ruta propuesta por una del proyecto.
    for _ in 0..200 {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, "prefs.toml");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let texto = std::fs::read_to_string(dir.path().join("prefs.toml")).unwrap();
    assert!(
        texto.contains("tema = ") && texto.contains("quickdoc_visible"),
        "{texto}"
    );
    let leidas = jonesy_core::preferencias::leer(&dir.path().join("prefs.toml")).unwrap();
    assert!(leidas.integraciones.contains_key("gaff"), "{leidas:?}");
}

#[test]
fn reportar_un_problema() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n[interfaz]\nosc52 = false\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.avisar(
        "No se pudo armar el paquete: disco lleno",
        jonesy_tui::app::Nivel::Error,
    );
    a.accion(jonesy_tui::accion::Accion::ReportarProblema);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 140, 60);
    assert!(
        p.contains("Reporte de jonesy") && p.contains("copiado"),
        "{p}"
    );
    let guardado = std::fs::read_dir(dir.path().join(".jonesy"))
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("reporte-"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .expect("el reporte queda en .jonesy/");
    assert!(
        guardado.contains("disco lleno") && guardado.contains("[ripley]"),
        "{guardado}"
    );
}

#[test]
#[cfg(unix)] // usa make
fn objetivo_de_make_con_el_teclado() {
    let dir = proyecto(&[
        (
            "Makefile",
            "# Compila todo\nall:\n\t@echo general\n# Borra todo\nclean:\n\t@echo limpio\n",
        ),
        (
            "libs/lista/Makefile",
            "# Compila la biblioteca\nall:\n\t@echo lista\n",
        ),
        (
            "ejercicios/ej1/Makefile",
            "# Corre las pruebas\ntest:\n\t@echo pruebas ej1\n",
        ),
        (
            "ejercicios/ej2/Makefile",
            "# Corre las pruebas\ntest:\n\t@echo pruebas ej2\n",
        ),
        ("ejercicios/ej2/main.c", MAIN),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ejercicios/ej2/main.c"), true);
    // Shift+F9 (también Construir → Correr un objetivo de make): sólo los objetivos,
    // primero los del ejercicio del archivo activo.
    tecla(&mut a, KeyCode::F(9), KeyModifiers::SHIFT);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Objetivos de make"), "{p}");
    let ej2 = p.find("ej2 (actual) › test").expect(&p);
    let general = p.find("general › all").expect(&p);
    let lista = p.find("biblioteca lista › all").expect(&p);
    let ej1 = p.find("ej1 › test").expect(&p);
    assert!(ej2 < general && general < lista && lista < ej1, "{p}");
    // Filtrar y correr con Enter.
    escribir(&mut a, "general clean");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| a.salida.iter().any(|(l, _)| l == "limpio"));
    assert!(a.salida.iter().any(|(l, _)| l.contains("make clean")));
    // También desde el menú Construir, sin mouse: Alt+C y la entrada.
    tecla(&mut a, KeyCode::Char('c'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Correr un objetivo de make…") && p.contains("Shift+F9"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // F1 sin un diagnóstico en la línea abre los comandos, que incluyen los objetivos.
    tecla(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    escribir(&mut a, "make lista all");
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("make: biblioteca lista › all"), "{p}");
}

#[test]
#[cfg(target_os = "linux")] // usa gcc y espera formato ELF
fn visor_hexadecimal_de_binarios() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let ok = std::process::Command::new("gcc")
        .current_dir(dir.path())
        .args(["-c", "main.c", "-o", "main.o"])
        .status()
        .is_ok_and(|s| s.success())
        && std::process::Command::new("gcc")
            .current_dir(dir.path())
            .args(["main.o", "-o", "prog"])
            .status()
            .is_ok_and(|s| s.success());
    if !ok {
        return; // sin gcc
    }
    let original = std::fs::read(dir.path().join("prog")).unwrap();
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Con el explorador abierto, abrir el ejecutable lo muestra en una pestaña más,
    // con el resto de la pantalla como estaba.
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    let i = a.abrir_archivo(&dir.path().join("prog"), true).unwrap();
    a.foco = Foco::Editor;
    assert_eq!(a.activo, i);
    assert!(a.modal.is_none() && a.buf().hex.is_some());
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("ELF de 64 bits") || p.contains("ELF de 32 bits"),
        "{p}"
    );
    assert!(
        p.contains("00000000  7f 45 4c 46") && p.contains("|.ELF"),
        "{p}"
    );
    assert!(p.contains("byte 0x7f = 127"), "{p}");
    assert!(
        p.contains("Archivos") && p.contains("main.c"),
        "explorador: {p}"
    );
    assert!(
        p.contains("[F6 Compilar]") && p.contains("offset 0x0"),
        "barra: {p}"
    );
    // g: ir a un offset.
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::NONE);
    escribir(&mut a, "0x10");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("offset 0x10 (16)"), "{p}");
    // Ctrl+F: buscar texto.
    tecla(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    escribir(&mut a, "main");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("Encontrado en 0x"), "{p}");
    // i: secciones del ELF explicadas; Esc vuelve a los bytes.
    tecla(&mut a, KeyCode::Char('i'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains(".text") && p.contains("código de máquina"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.buf().hex.as_ref().unwrap().detalle.is_none());
    // Tipear no edita ni guarda nada.
    escribir(&mut a, "xyz");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    a.accion(jonesy_tui::accion::Accion::GuardarTodo);
    assert_eq!(std::fs::read(dir.path().join("prog")).unwrap(), original);
    // Ctrl+Tab vuelve al código y la pestaña del binario sigue ahí.
    tecla(&mut a, KeyCode::Tab, KeyModifiers::CONTROL);
    assert!(a.buf().hex.is_none());
    tecla(&mut a, KeyCode::Tab, KeyModifiers::CONTROL);
    assert!(a.buf().hex.is_some());
    // Ctrl+W la cierra.
    tecla(&mut a, KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert!(a.buffers.iter().all(|b| b.hex.is_none()));
    // Ver → Visor hexadecimal: elegir entre los binarios del proyecto.
    a.accion(jonesy_tui::accion::Accion::VisorHex);
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("main.o — ELF") && p.contains("objeto reubicable"),
        "{p}"
    );
    assert!(p.contains("prog — ELF") && !p.contains("main.c —"), "{p}");
    escribir(&mut a, "main.o");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("objeto reubicable") && a.buf().hex.is_some(),
        "{p}"
    );
    // Angosto: 8 bytes por fila.
    let p = pantalla(&mut a, 70, 30);
    assert!(p.contains("00000008  "), "{p}");
    // Queda en la sesión como cualquier pestaña.
    a.guardar_sesion();
    let (b, _rx) = app(dir.path(), false);
    assert!(b.buffers.iter().any(|x| x.hex.is_some()));
}

#[test]
fn del_c_a_su_h_con_alt_i() {
    let dir = proyecto(&[
        ("lista.c", "#include \"lista.h\"\n"),
        ("lista.h", "#ifndef LISTA_H\n#define LISTA_H\n#endif\n"),
        ("solo.c", "int x;\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("lista.c"), true);
    tecla(&mut a, KeyCode::Char('i'), KeyModifiers::ALT);
    assert_eq!(a.buf().buf.nombre(), "lista.h");
    tecla(&mut a, KeyCode::Char('i'), KeyModifiers::ALT);
    assert_eq!(a.buf().buf.nombre(), "lista.c");
    a.abrir_archivo(&dir.path().join("solo.c"), true);
    tecla(&mut a, KeyCode::Char('i'), KeyModifiers::ALT);
    assert_eq!(a.buf().buf.nombre(), "solo.c");
    let p = pantalla(&mut a, 140, 30);
    assert!(p.contains("No encontré solo.h"), "{p}");
}

#[test]
fn referencias_con_shift_f12() {
    let dir = proyecto(&[
        ("suma.h", "int suma(int a, int b);\n"),
        (
            "suma.c",
            "#include \"suma.h\"\n\nint suma(int a, int b)\n{\n    return a + b;\n}\n",
        ),
        (
            "main.c",
            "#include \"suma.h\"\n\n/* suma */\nint main(void)\n{\n    return suma(1, 2);\n}\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(5, 13);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::F(12), KeyModifiers::SHIFT);
    assert_eq!(a.pestana, Pestana::Busqueda);
    let (_, r) = a.busqueda_proyecto.as_ref().unwrap();
    assert_eq!(r.hallazgos.len(), 3, "{:#?}", r.hallazgos);
    let p = pantalla(&mut a, 140, 40);
    assert!(p.contains("«suma»: 3 referencia(s) en 3 archivo(s)"), "{p}");
    // Enter abre la primera.
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.activo_ruta().is_some());
}

#[test]
fn documentar_la_funcion_del_cursor() {
    let dir = proyecto(&[(
        "suma.c",
        "int suma(int a, int b)\n{\n    return a + b;\n}\n",
    )]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("suma.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(2, 4);
    a.buf_mut().buf.mover_a(pos, false);
    a.accion(jonesy_tui::accion::Accion::DocumentarFuncion);
    // Lo seleccionado se reemplaza al escribir.
    escribir(&mut a, "Suma dos enteros.");
    let t = a.buf().buf.contenido();
    assert!(
        t.starts_with("/**\n * @brief Suma dos enteros.\n *\n * @param a [Descripción del parámetro a]\n * @param b"),
        "{t}"
    );
    assert!(
        t.contains(" * @return [") && t.contains(" */\nint suma(int a, int b)"),
        "{t}"
    );
    // Otra vez: ya está documentada.
    let pos = a.buf().buf.linea_columna_a_pos(12, 0);
    a.buf_mut().buf.mover_a(pos, false);
    a.accion(jonesy_tui::accion::Accion::DocumentarFuncion);
    let p = pantalla(&mut a, 140, 30);
    assert!(p.contains("ya tiene su comentario"), "{p}");
}

#[test]
fn crear_una_prueba_para_la_funcion() {
    let dir = proyecto(&[
        ("ejercicios/ej1/Makefile", "test:\n\t@true\n"),
        (
            "ejercicios/ej1/suma.c",
            "#include \"suma.h\"\n\nint suma(int a, int b)\n{\n    return a + b;\n}\n",
        ),
        (
            "ejercicios/ej1/prueba.c",
            "#include \"p1_test.h\"\n#include \"suma.h\"\n\nint main(int argc, char **argv)\n{\n    return TEST_REPORT();\n}\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ejercicios/ej1/suma.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(4, 4);
    a.buf_mut().buf.mover_a(pos, false);
    a.accion(jonesy_tui::accion::Accion::CrearPrueba);
    assert_eq!(a.buf().buf.nombre(), "prueba.c");
    let t = a.buf().buf.contenido();
    assert!(
        t.contains("TEST(prueba_suma)\n{\n    SUBCASE(\"Caso básico de suma\");\n    int a = 0;\n    int b = 0;\n    ASSERT_INT_EQ(0 /* esperado */, suma(a, b));\n}"),
        "{t}"
    );
    assert!(
        t.contains("    RUN_TEST(prueba_suma);\n    return TEST_REPORT();"),
        "{t}"
    );
    assert!(a.buf().buf.modificado(), "queda sin guardar para revisarla");
}

#[test]
#[cfg(unix)] // usa make
fn marcas_de_las_pruebas_en_el_margen() {
    let dir = proyecto(&[
        (
            "ejercicios/ej1/Makefile",
            "test:\n\t@printf '[CORRIENDO] suma_basica ... PASÓ\\n[CORRIENDO] suma_mala ... \\n  [FALLO] prueba.c:9: ASSERT_INT_EQ(5, 6)\\n    en test: suma_mala\\n[RESULTADO] FALLÓ\\nTests aprobados: 1\\nTests desaprobados: 1\\n'; exit 1\n",
        ),
        (
            "ejercicios/ej1/prueba.c",
            "#include \"p1_test.h\"\n\nTEST(suma_basica)\n{\n}\n\nTEST(suma_mala)\n{\n    ASSERT_INT_EQ(5, 6);\n}\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ejercicios/ej1/prueba.c"), true);
    tecla(&mut a, KeyCode::F(6), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| a.resultados_pruebas.len() == 2);
    let p = pantalla(&mut a, 140, 30);
    let linea = |n: &str| p.lines().find(|l| l.contains(n)).unwrap_or("").to_string();
    assert!(linea("TEST(suma_basica)").contains("✓"), "{p}");
    assert!(linea("TEST(suma_mala)").contains("✗"), "{p}");
}

#[test]
fn autocompletar_con_ctrl_espacio() {
    let dir = proyecto(&[(
        "main.c",
        "#include <stdio.h>\n\nint promedio = 0;\n\nint main(void)\n{\n    \n}\n",
    )]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(6, 4);
    a.buf_mut().buf.mover_a(pos, false);
    escribir(&mut a, "pr");
    tecla(&mut a, KeyCode::Char(' '), KeyModifiers::CONTROL);
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("promedio") && p.contains("en este archivo") && p.contains("printf"),
        "{p}"
    );
    // Seguir escribiendo filtra: «pri» deja sólo printf, de la biblioteca.
    escribir(&mut a, "i");
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("int printf(") && !p.contains("en este archivo"),
        "{p}"
    );
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        a.buf().buf.contenido().contains("    promedio\n"),
        "{}",
        a.buf().buf.contenido()
    );
    // Con una sola opción completa directo.
    escribir(&mut a, " + strl");
    tecla(&mut a, KeyCode::Char(' '), KeyModifiers::CONTROL);
    assert!(
        a.buf().buf.contenido().contains("promedio + strlen"),
        "{}",
        a.buf().buf.contenido()
    );
}

#[test]
#[cfg(unix)] // usa gcc
fn arreglo_rapido_con_alt_enter() {
    if !es_gnu_gcc() {
        return;
    }
    let dir = proyecto(&[(
        "main.c",
        "int main(void)\n{\n    int x = 0\n    if (x = 5)\n    {\n        printf(\"hola\\n\");\n    }\n    return 0;\n}\n",
    )]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // 1) Falta «;»: gcc lo marca en la línea del if.
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| !a.diag_compilador.is_empty());
    let pos = a.buf().buf.linea_columna_a_pos(3, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::ALT);
    assert!(
        a.buf().buf.contenido().contains("int x = 0;\n"),
        "{}",
        a.buf().buf.contenido()
    );
    // 2) Después: la asignación en la condición y el printf sin include.
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    a.diag_compilador.clear();
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| a.diag_compilador.len() >= 2);
    let pos = a.buf().buf.linea_columna_a_pos(3, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::ALT);
    assert!(
        a.buf().buf.contenido().contains("if (x == 5)"),
        "{}",
        a.buf().buf.contenido()
    );
    // Desde Problemas: Alt+Enter sobre el del printf.
    let i = a
        .diagnosticos()
        .iter()
        .position(|d| d.mensaje.contains("printf"))
        .expect("el aviso del printf");
    a.sel_problema = i;
    a.foco = Foco::Inferior;
    a.pestana = Pestana::Problemas;
    tecla(&mut a, KeyCode::Enter, KeyModifiers::ALT);
    assert!(
        a.buf().buf.contenido().starts_with("#include <stdio.h>\n"),
        "{}",
        a.buf().buf.contenido()
    );
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    a.diag_compilador.clear();
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.salida
            .iter()
            .any(|l| l.0.contains("compilación correcta"))
    });
}

#[test]
#[cfg(unix)] // gcc y gdb
fn depurador_vigiladas_arreglos_cadenas_y_valor_del_cursor() {
    for herramienta in ["gcc", "gdb"] {
        if std::process::Command::new(herramienta)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    let codigo = "#include <stdio.h>\n\nint main(void)\n{\n    int v[4] = {7, 8, 0, 0};\n    char nombre[10] = \"ana\";\n    int total = v[0] + v[1];\n    printf(\"%s %d\\n\", nombre, total);\n    return 0;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Breakpoint en el printf (línea 8) y F5.
    let pos = a.buf().buf.linea_columna_a_pos(7, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::Char('b'), KeyModifiers::CONTROL);
    tecla(&mut a, KeyCode::F(5), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.depuracion.as_ref().is_some_and(|d| {
            d.ubicacion.as_ref().is_some_and(|(_, l)| *l == 8) && d.variables.len() >= 3
        })
    });
    // #29: una expresión vigilada.
    a.accion(jonesy_tui::accion::Accion::Vigilar);
    for _ in 0..40 {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, "v[0] * 2");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    esperar(
        &mut a,
        &rx,
        |a| matches!(a.vigiladas.first(), Some((_, Some(Ok(v)))) if v == "14"),
    );
    // #31: el valor del nombre bajo el cursor, en la barra.
    let pos = a.buf().buf.linea_columna_a_pos(6, 9);
    a.buf_mut().buf.mover_a(pos, false);
    esperar(
        &mut a,
        &rx,
        |a| matches!(&a.valor_cursor, Some((n, Some(Ok(v)))) if n == "total" && v == "15"),
    );
    // #30: el arreglo como tabla y la cadena como texto.
    let p = pantalla(&mut a, 160, 45);
    assert!(p.contains("v[0] * 2 = 14"), "{p}");
    assert!(p.contains("total = 15"), "barra: {p}");
    assert!(p.contains("«ana»") && p.contains("(3 car.)"), "{p}");
    assert!(
        p.contains("4 elementos") && p.contains("[0]") && p.contains("[3]"),
        "{p}"
    );
    a.accion(jonesy_tui::accion::Accion::Detener);
}

#[test]
fn atajos_propios_del_proyecto() {
    let dir = proyecto(&[
        ("main.c", MAIN),
        (
            ".jonesy.toml",
            "[atajos]\n\"ctrl+e\" = \"IrALinea\"\n\"alt+q\" = \"no existe\"\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    let p = pantalla(&mut a, 140, 30);
    assert!(
        p.contains("[atajos] de .jonesy.toml"),
        "el inválido se avisa: {p}"
    );
    a.abrir_archivo(&dir.path().join("main.c"), true);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::CONTROL);
    assert!(matches!(a.modal, Some(Modal::IrALinea { .. })));
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    a.accion(jonesy_tui::accion::Accion::Atajos);
    let p = pantalla(&mut a, 140, 200);
    assert!(p.contains("Tus atajos") && p.contains("ctrl+e"), "{p}");
}

#[test]
fn descartar_los_cambios_de_un_archivo() {
    let dir = proyecto(&[("main.c", "int main(void)\n{\n    return 0;\n}\n")]);
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "inicial"]);
    std::fs::write(
        dir.path().join("main.c"),
        "int main(void)\n{\n    return 1;\n}\n",
    )
    .unwrap();
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.refrescar_git();
    a.accion(jonesy_tui::accion::Accion::GitDescartar);
    assert!(matches!(a.modal, Some(Modal::Confirmar { .. })));
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(std::fs::read_to_string(dir.path().join("main.c"))
        .unwrap()
        .contains("return 0;"));
    assert!(
        a.buf().buf.contenido().contains("return 0;"),
        "el buffer se recarga"
    );
    // Ctrl+Z en el editor lo recupera.
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::CONTROL);
    assert!(a.buf().buf.contenido().contains("return 1;"));
}

#[test]
#[cfg(unix)] // usa gcc
fn limite_de_tiempo_por_caso() {
    let dir = proyecto(&[
        (
            "main.c",
            "#include <stdio.h>\n\nint main(void)\n{\n    int n = 0;\n    if (scanf(\"%d\", &n) != 1)\n    {\n        return 1;\n    }\n    while (n == 0)\n    {\n    }\n    printf(\"%d\\n\", n);\n    return 0;\n}\n",
        ),
        ("entrada1.txt", "5\n"),
        ("salida1.txt", "5\n"),
        ("entrada2.txt", "0\n"),
        ("salida2.txt", "0\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n[casos]\ntiempo_s = 0.5\n"),
    ]);
    if std::process::Command::new("gcc")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::CompararSalidas);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Casos { .. }))
    });
    let p = pantalla(&mut a, 140, 30);
    assert!(p.contains("superó el tiempo (0.5 s)"), "{p}");
    assert!(p.contains("coincide") && p.contains("MiB"), "{p}");
}

#[test]
#[cfg(target_os = "linux")] // gcc y addr2line
fn contar_malloc_y_free_por_funcion() {
    for h in ["gcc", "addr2line"] {
        if std::process::Command::new(h)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    let dir = proyecto(&[
        (
            "main.c",
            "#include <stdlib.h>\n\nint *crear(void)\n{\n    return malloc(4 * sizeof(int));\n}\n\nint main(void)\n{\n    int *a = crear();\n    int *b = crear();\n    free(a);\n    (void)b;\n    return 0;\n}\n",
        ),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    a.accion(jonesy_tui::accion::Accion::ConteoMemoria);
    esperar(&mut a, &rx, |a| {
        matches!(a.modal, Some(Modal::Visor { .. }))
    });
    let p = pantalla(&mut a, 140, 40);
    assert!(
        p.contains("malloc y free por función") && p.contains("crear"),
        "{p}"
    );
    assert!(
        p.contains("Sin liberar al terminar: 1 bloque(s), 16 bytes"),
        "{p}"
    );
}

#[test]
fn consigna_de_un_starter_kit_de_deckard() {
    let dir = proyecto(&[
        (
            "metadata.json",
            r#"{"ejercicio_id": "invertir", "titulo": "Invertir un arreglo", "tema": "arreglos", "bloom": "APLICAR", "minutos_estimados": 20, "clave_entrega": "DKD-0CA7-7CAB-A7DB", "generator": "Deckard Cátedra Toolchain"}"#,
        ),
        (
            "README.md",
            "# Invertir un arreglo\n\n## Enunciado\n\nLeer N enteros e imprimirlos al revés.\n\n## Pistas de Resolución\n\n<details><summary>Pista 1</summary>\n\nPensá en el último índice.\n</details>\n<details><summary>Pista 2</summary>\n\nUn solo ciclo alcanza.\n</details>\n",
        ),
        ("invertir.c", "int main(void)\n{\n    return 0;\n}\n"),
        ("Makefile", "build:\n\t@true\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    assert_eq!(a.buf().buf.nombre(), "invertir.c");
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Nivel: Aplicar") && p.contains("Tiempo estimado: 20 min"),
        "{p}"
    );
    assert!(
        p.contains("Pistas (0 de 2)") && !p.contains("último índice"),
        "{p}"
    );
    // p en la consigna muestra la primera.
    tecla(&mut a, KeyCode::F(7), KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('p'), KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Pensá en el último índice") && !p.contains("Un solo ciclo"),
        "{p}"
    );
    // Queda en la sesión.
    a.guardar_sesion();
    let (mut b, _rx) = app(dir.path(), false);
    let p = pantalla(&mut b, 160, 40);
    assert!(p.contains("Pensá en el último índice"), "{p}");
}

#[test]
fn ejercicios_del_banco_de_deckard() {
    let dir = proyecto(&[
        (
            "suma/ejercicio.yaml",
            "id: suma\ntitulo: Sumar\ntema: arreglos\nbloom: 2\nminutos_estimados: 15\npistas: []\n",
        ),
        ("suma/enunciado.md", "# Sumar\n\nSumar dos enteros.\n"),
        ("suma/solucion.c", "int main(void) { return 0; }\n"),
        ("suma/tests/caso_01.in", "1 2\n"),
        ("suma/tests/caso_01.out", "3\n"),
        (
            "resta/ejercicio.yaml",
            "id: resta\ntitulo: Restar\ntema: aritmetica\nbloom: 1\nminutos_estimados: 10\n",
        ),
        ("resta/enunciado.md", "Restar dos enteros.\n"),
        ("resta/resta.c", "int main(void) { return 0; }\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    assert!(
        a.buffers.iter().all(|b| b.buf.nombre() != "solucion.c"),
        "la solución del docente no se abre sola"
    );
    a.abrir_archivo(&dir.path().join("resta/resta.c"), true);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Restar") && p.contains("Nivel: Recordar"), "{p}");
    // Al pasar a un archivo del otro ejercicio, cambia la consigna.
    a.abrir_archivo(&dir.path().join("suma/tests/caso_01.in"), true);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("Sumar dos enteros") && p.contains("Nivel: Comprender"),
        "{p}"
    );
    // Los casos de tests/ son los de Comparar con las salidas esperadas.
    let casos = jonesy_core::casos::buscar(&dir.path().join("suma"));
    assert_eq!(casos.len(), 1);
    assert_eq!(casos[0].nombre, "tests/caso_01");
}

#[test]
fn un_hallazgo_de_dos_herramientas_se_muestra_una_vez() {
    use jonesy_core::integraciones::{interpretar, Formato, Integracion};
    let dir = proyecto(&[("ejercicios/ej1/promedio.c", "int f(int v) { return v; }\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    let archivo = jonesy_core::canonica(&dir.path().join("ejercicios/ej1/promedio.c"));
    a.abrir_archivo(&archivo, true);
    // gaff informa la ruta desde la raíz; ripley, sólo el nombre.
    for (herramienta, ruta) in [
        ("gaff", "ejercicios/ej1/promedio.c"),
        ("ripley", "promedio.c"),
    ] {
        let i = Integracion {
            nombre: herramienta.into(),
            formato: Formato::Hallazgos,
            ..Default::default()
        };
        let salida = format!(
            r#"{{"hallazgos": [{{"archivo": "{ruta}", "linea": 1, "columna": 12, "codigo": "0x0101h", "mensaje": "Identificador de una sola letra 'v'."}}]}}"#
        );
        let d = interpretar(&i, &salida, &archivo, dir.path()).unwrap();
        a.diag_herramientas
            .insert((herramienta.to_string(), archivo.clone()), d);
    }
    assert_eq!(a.diagnosticos().len(), 1, "{:#?}", a.diagnosticos());
}

#[test]
fn atajos_que_llegan_en_cualquier_terminal() {
    // Shift+F3, Ctrl+F3 y Ctrl+, no llegan sin el protocolo de teclado extendido:
    // Alt+W, Alt+F y Alt+, sí.
    let dir = proyecto(&[
        ("main.c", "int x = 1;\nint y = x + x;\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    tecla(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    escribir(&mut a, "x");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    let antes = a.buf().buf.linea_columna();
    tecla(&mut a, KeyCode::Char('w'), KeyModifiers::ALT);
    assert_ne!(a.buf().buf.linea_columna(), antes);
    assert_eq!(a.buf().buf.texto_seleccionado().as_deref(), Some("x"));
    assert_eq!(a.buf().buf.contenido(), "int x = 1;\nint y = x + x;\n");
    tecla(&mut a, KeyCode::Char(','), KeyModifiers::ALT);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Integraciones y linters"), "{p}");
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Char('f'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("Buscar en el proyecto"), "{p}");
}

#[test]
fn el_aviso_de_la_barra_de_estado_se_lee_entero() {
    let dir = proyecto(&[
        ("main.c", "int main(void) { return 0; }\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let aviso = "La compilación falló: 1 error(es); F1 explica el primero";
    a.avisar(aviso, jonesy_tui::app::Nivel::Error);
    let p = pantalla(&mut a, 100, 30);
    let estado = p.lines().last().unwrap();
    assert!(estado.contains(aviso), "{estado}");
    // Los botones quedan con su tecla.
    assert!(estado.contains("[F6]"), "{estado}");
    // Sin aviso vuelven a tener su nombre.
    a.mensaje = None;
    let p = pantalla(&mut a, 100, 30);
    assert!(p.lines().last().unwrap().contains("[F6 Compilar]"), "{p}");
}

#[test]
fn compilar_al_guardar_con_el_boton_y_alt_b() {
    if std::process::Command::new("gcc")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let dir = proyecto(&[
        ("prueba.c", "int main(void)\n{\n    return 0;\n}\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("prueba.c"), true);
    // Apagado: guardar no compila.
    let p = pantalla(&mut a, 200, 30);
    assert!(
        p.lines()
            .last()
            .unwrap()
            .contains("[✗ compilar al guardar]"),
        "{p}"
    );
    escribir(&mut a, " ");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    a.tic();
    assert!(a.tareas_en_curso().iter().all(|t| t != "compilando"));
    // Alt+B lo activa.
    tecla(&mut a, KeyCode::Char('b'), KeyModifiers::ALT);
    assert!(a.compilar_al_guardar);
    let p = pantalla(&mut a, 200, 30);
    assert!(
        p.lines()
            .last()
            .unwrap()
            .contains("[✓ compilar al guardar]"),
        "{p}"
    );
    // Un error: guardar compila sin mover el foco ni cambiar de pestaña.
    a.foco = Foco::Editor;
    let pestana = a.pestana;
    let cero = a.buf().buf.linea_columna_a_pos(2, 11);
    a.buf_mut().buf.mover_a(cero, false);
    tecla(&mut a, KeyCode::Delete, KeyModifiers::NONE);
    escribir(&mut a, "x");
    assert!(a.buf().buf.contenido().contains("return x;"));
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| !a.diag_compilador.is_empty());
    assert_eq!(a.diag_compilador[0].linea, 3);
    assert_eq!(a.foco, Foco::Editor);
    assert_eq!(a.pestana, pestana);
    assert!(a
        .mensaje
        .as_ref()
        .unwrap()
        .0
        .starts_with("Guardado, pero no compila"));
    // Arreglado: compila y los errores se van.
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    escribir(&mut a, "0");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    esperar(&mut a, &rx, |a| {
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.starts_with("Guardado y compila"))
    });
    assert!(a.diag_compilador.is_empty());
    // El botón de la barra lo apaga con un clic.
    let p = pantalla(&mut a, 200, 30);
    let ultima = p.lines().count() as u16 - 1;
    let x = p.lines().last().unwrap().chars().collect::<Vec<_>>();
    let col = x
        .windows(2)
        .position(|w| w[0] == '[' && w[1] == '✓')
        .unwrap() as u16;
    a.evento(Event::Mouse(ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Down(
            ratatui::crossterm::event::MouseButton::Left,
        ),
        column: col + 2,
        row: ultima,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(!a.compilar_al_guardar);
}

/// Un analizador de prueba con la forma común de hallazgos: marca la primera línea con
/// «TODO» del texto que recibe por la entrada estándar (o del archivo, al guardar).
#[allow(dead_code)]
const ANALIZADOR_VIVO: &str = r#"texto=$(cat "${3:-/dev/stdin}")
l=$(printf '%s\n' "$texto" | grep -n TODO | head -1 | cut -d: -f1)
if [ -z "$l" ]; then echo '{"hallazgos": []}'; exit 0; fi
printf '{"hallazgos": [{"id": "vivo:todo", "herramienta": "vivo", "codigo": "todo", "categoria": "estilo", "severidad": "estilo", "mensaje": "TODO pendiente (cursor en %s)", "archivo": "%s", "linea": %s, "columna": 1, "enlace": null, "explicacion": "Terminá lo pendiente."}]}\n' "$2" "$1" "$l"
"#;

#[test]
#[cfg(unix)] // sh
fn analiza_el_buffer_sin_guardar_mientras_se_escribe() {
    let dir = proyecto(&[
        ("main.c", "int main(void)\n{\n    return 0;\n}\n"),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n\n[integraciones]\ndesactivar = [\"gaff\", \"kaneda\", \"spunkmeyer\"]\n",
        ),
        (".jonesy/vivo.sh", ANALIZADOR_VIVO),
        (
            ".jonesy/integraciones/vivo.toml",
            "[[integracion]]\nnombre = \"vivo\"\nbinario = \"\"\ncuando = \"manual\"\narchivos = [\"*.c\"]\nformato = \"hallazgos\"\nen_vivo = \"sh .jonesy/vivo.sh {archivo} {linea}\"\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Down, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::End, KeyModifiers::NONE);
    escribir(&mut a, " // TODO");
    // Tras la pausa al escribir, sin guardar: la marca en la línea 3 del buffer.
    esperar(&mut a, &rx, |a| {
        a.diagnosticos()
            .iter()
            .any(|d| d.codigo.as_deref() == Some("todo"))
    });
    let d = a
        .diagnosticos()
        .into_iter()
        .find(|d| d.codigo.as_deref() == Some("todo"))
        .cloned()
        .unwrap();
    assert_eq!(d.linea, 3);
    assert_eq!(d.mensaje, "TODO pendiente (cursor en 3)");
    assert_eq!(d.explicacion.as_deref(), Some("Terminá lo pendiente."));
    assert!(d.archivo.as_deref().unwrap().ends_with("main.c"));
    // No tocó el disco.
    assert!(!std::fs::read_to_string(dir.path().join("main.c"))
        .unwrap()
        .contains("TODO"));
    // Se borra el TODO: el próximo análisis lo saca.
    for _ in 0.." // TODO".len() {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, " ");
    esperar(&mut a, &rx, |a| {
        !a.diagnosticos()
            .iter()
            .any(|d| d.codigo.as_deref() == Some("todo"))
    });
}

#[test]
#[cfg(unix)] // sh
fn en_vivo_se_puede_apagar() {
    let dir = proyecto(&[
        ("main.c", "int main(void)\n{\n    return 0;\n}\n"),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n\n[integraciones]\nen_vivo = false\ndesactivar = [\"gaff\"]\n",
        ),
        (".jonesy/vivo.sh", ANALIZADOR_VIVO),
        (
            ".jonesy/integraciones/vivo.toml",
            "[[integracion]]\nnombre = \"vivo\"\nbinario = \"\"\narchivos = [\"*.c\"]\nen_vivo = \"sh .jonesy/vivo.sh {archivo} {linea}\"\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    escribir(&mut a, "// TODO\n");
    std::thread::sleep(jonesy_tui::app::DEBOUNCE_VIVO + Duration::from_millis(100));
    a.tic();
    assert!(a.tareas_en_curso().is_empty(), "{:?}", a.tareas_en_curso());
}

#[test]
#[cfg(unix)] // sh y gcc
fn la_compilacion_fallida_se_traduce_con_su_explicacion() {
    if !es_gnu_gcc() {
        return;
    }
    // Un traductor de prueba con la forma de `daedalus translate --json --primer-error`:
    // el primer error de la salida de gcc, explicado.
    let traductor = r#"l=$(grep -m1 ': error:' "$1" | cut -d: -f2)
printf '{"hallazgos": [{"id": "trad:no-declarado", "herramienta": "trad", "codigo": "no-declarado", "categoria": "declaraciones", "severidad": "error", "mensaje": "Usás una variable que no declaraste", "archivo": "m.c", "linea": %s, "columna": 12, "enlace": "https://ingcom-unrn-p1.github.io/funciones", "sugerencia": "Declarala antes de usarla.", "explicacion": "C exige declarar cada variable antes de usarla."}]}\n' "$l"
"#;
    let dir = proyecto(&[
        ("m.c", "int main(void)\n{\n    return cantidad;\n}\n"),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n\n[integraciones]\ndesactivar = [\"daedalus\", \"gaff\", \"kaneda\", \"spunkmeyer\"]\n",
        ),
        (".jonesy/trad.sh", traductor),
        (
            ".jonesy/integraciones/trad.toml",
            "[[integracion]]\nnombre = \"trad\"\nbinario = \"\"\narchivos = [\"*.c\"]\ntraducir_compilacion = \"sh .jonesy/trad.sh {salida}\"\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("m.c"), true);
    tecla(&mut a, KeyCode::F(6), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.diag_compilador.iter().any(|d| d.explicacion.is_some())
    });
    let d = a
        .diag_compilador
        .iter()
        .find(|d| d.explicacion.is_some())
        .unwrap();
    assert_eq!(d.linea, 3);
    let e = d.explicacion.as_deref().unwrap();
    assert!(
        e.contains("# Usás una variable que no declaraste")
            && e.contains("C exige declarar")
            && e.contains("**Qué hacer:** Declarala")
            && e.contains("_Explicación de trad._"),
        "{e}"
    );
    // El resumen de la línea sigue siendo el del catálogo de jonesy, que reconoce el error.
    assert!(d.resumen.is_some());
    assert_eq!(
        d.enlace.as_deref(),
        Some("https://ingcom-unrn-p1.github.io/funciones")
    );
}

#[test]
fn ejecutar_con_sanitizers_esta_en_construir() {
    use jonesy_tui::accion::Accion;
    assert!(Accion::todas().contains(&Accion::EjecutarConSanitizers));
    let dir = proyecto(&[(".jonesy.toml", "[ripley]\nactivo = false\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    // Sin un .c abierto (o sin sanitizers en el compilador) avisa qué falta.
    a.accion(Accion::EjecutarConSanitizers);
    let (m, _, _) = a.mensaje.as_ref().unwrap();
    assert!(m.contains("abrí un .c") || m.contains("sanitizers"), "{m}");
}

#[test]
#[cfg(unix)]
fn ejecutar_con_sanitizers_detiene_y_marca_la_sentencia() {
    if !es_gnu_gcc() || jonesy_core::asan::compilador_sanitizers().is_none() {
        return; // sin libasan/libubsan (el CI de Linux los tiene)
    }
    let dir = proyecto(&[
        (
            "m.c",
            "#include <stdlib.h>\n\nint main(void)\n{\n    int *v = malloc(4 * sizeof *v);\n    v[4] = 1;\n    free(v);\n    return 0;\n}\n",
        ),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n\n[integraciones]\ndesactivar = [\"tetsuo\"]\n",
        ),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("m.c"), true);
    a.accion(jonesy_tui::accion::Accion::EjecutarConSanitizers);
    esperar(&mut a, &rx, |a| {
        a.pestana == Pestana::Problemas
            || a.mensaje
                .as_ref()
                .is_some_and(|(m, _, _)| m.contains("m.c:6"))
    });
    assert_eq!(a.pestana, Pestana::Problemas);
    assert_eq!(a.buf().buf.linea_columna().0, 5);
    assert!(a
        .diag_compilador
        .iter()
        .any(|d| d.linea == 6 && d.resumen.is_some()));
}

#[test]
fn estructura_del_c_sin_compilar() {
    // Falta la llave que cierra `doble`: gcc lo diría en otra parte; jonesy marca dónde abre.
    let roto =
        "int doble(int x) {\n    return 2 * x;\n\nint main(void) {\n    return doble(2);\n}\n";
    let dir = proyecto(&[
        ("prueba.c", roto),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    pantalla(&mut a, 120, 30);
    a.tic();
    let propios = |a: &App| -> Vec<(usize, String)> {
        a.diagnosticos()
            .into_iter()
            .filter(|d| d.herramienta.as_deref() == Some("jonesy"))
            .map(|d| (d.linea, d.mensaje.clone()))
            .collect()
    };
    let d = propios(&a);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].0, 1);
    assert!(d[0].1.contains("línea 4"), "{d:?}");

    // Alt+N lleva a la llave que no se cierra.
    let fin = a.buf().buf.contenido().chars().count();
    a.buf_mut().buf.mover_a(fin, false);
    tecla(&mut a, KeyCode::Char('n'), KeyModifiers::ALT);
    assert_eq!(a.buf().buf.linea_columna().0, 0);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("Esta llave no se cierra"), "{p}");

    // F1 explica con el ejemplo «así no / así sí».
    a.foco = Foco::Inferior;
    tecla(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    let p = pantalla(&mut a, 120, 40);
    assert!(p.contains("Así sí"), "{p}");
    tecla(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    a.foco = Foco::Editor;

    // Al cerrar la llave, después de la pausa, el problema desaparece.
    let pos = roto.find("\n\nint main").unwrap() + 1;
    a.buf_mut().buf.mover_a(pos, false);
    escribir(&mut a, "}");
    a.tic();
    assert_eq!(propios(&a).len(), 1, "durante la pausa no se reanaliza");
    std::thread::sleep(Duration::from_millis(700));
    a.tic();
    assert!(propios(&a).is_empty(), "{:?}", propios(&a));
}

#[test]
fn terminal_pura_de_16_colores() {
    // `[interfaz] colores = "16"` (o TERM=linux): ningún color fuera de los 16 ANSI en pantalla,
    // en ninguno de los temas.
    let dir = proyecto(&[
        ("prueba.c", "#include <stdio.h>\n\n/* hola */\nint main(void) {\n    printf(\"%d\\n\", 42);\n    return 0;\n}\n"),
        (".jonesy.toml", "[ripley]\nactivo = false\n\n[interfaz]\ncolores = \"16\"\n"),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    for t in jonesy_tui::tema::Tema::TODOS {
        jonesy_tui::tema::usar(t);
        let mut term = Terminal::new(TestBackend::new(120, 30)).unwrap();
        term.draw(|f| jonesy_tui::dibujo::dibujar(f, &mut a))
            .unwrap();
        let fuera: Vec<_> = term
            .backend()
            .buffer()
            .content()
            .iter()
            .flat_map(|c| [c.fg, c.bg])
            .filter(|c| {
                matches!(
                    c,
                    ratatui::style::Color::Rgb(..) | ratatui::style::Color::Indexed(_)
                )
            })
            .collect();
        assert!(
            fuera.is_empty(),
            "tema {}: {:?}",
            t.nombre(),
            &fuera[..fuera.len().min(5)]
        );
    }
    jonesy_tui::tema::usar_profundidad(jonesy_core::colores::Profundidad::Verdadero);
}

#[test]
fn revisar_solo_este_archivo_con_alt_k() {
    if !es_gnu_gcc() {
        return;
    }
    // Un TP que no enlaza (falta `apilar`): Alt+K revisa sólo el archivo, con los headers de
    // la biblioteca, y marca el error de sintaxis sin pasar por make.
    let dir = proyecto(&[
        ("Makefile", "all:\n\t@false\n"),
        ("libs/pila/Makefile", "LIB_NAME = pila\nall:\n"),
        ("libs/pila/include/pila.h", "int apilar(int x);\n"),
        (
            "ejercicios/ej1/Makefile",
            "LIB_NAME = pila\nPROG_TARGET = ej1\nall:\n",
        ),
        (
            "ejercicios/ej1/main.c",
            "#include \"pila.h\"\nint main(void) {\n    int x = apilar(1)\n    return x;\n}\n",
        ),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("ejercicios/ej1/main.c"), true);
    pantalla(&mut a, 120, 30);
    tecla(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
    esperar(&mut a, &rx, |a| !a.diag_compilador.is_empty());
    assert!(a.salida[0].0.contains("-fsyntax-only"), "{:?}", a.salida[0]);
    assert!(
        // En Windows la ruta va con barras invertidas y entre comillas.
        a.salida[0]
            .0
            .replace('\\', "/")
            .contains("libs/pila/include"),
        "{:?}",
        a.salida[0]
    );
    // gcc informa el `;` que falta en la línea siguiente, antes del `return`.
    assert_eq!(a.diag_compilador[0].linea, 4);
    assert_eq!(a.pestana, Pestana::Problemas);

    // Arreglado: sin errores, y el aviso dice que F6 compila el programa entero.
    let fin = a.buf().buf.contenido().find("apilar(1)").unwrap() + "apilar(1)".len();
    a.buf_mut().buf.mover_a(fin, false);
    escribir(&mut a, ";");
    tecla(&mut a, KeyCode::Char('k'), KeyModifiers::ALT);
    esperar(&mut a, &rx, |a| {
        a.diag_compilador.is_empty()
            && a.mensaje
                .as_ref()
                .is_some_and(|m| m.0.contains("Sin errores"))
    });
}

#[test]
#[cfg(unix)] // gcc, gdb y bishop
fn memoria_en_vivo_con_bishop_en_cada_paso() {
    for herramienta in ["gcc", "gdb"] {
        if std::process::Command::new(herramienta)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    // Sin bishop (o con uno anterior a `bishop gdb-script`) queda la traza de mem-trace.
    if jonesy_core::memoria_viva::script_gdb().is_none() {
        return;
    }
    let codigo = "#include <stdlib.h>\n\ntypedef struct nodo { int dato; struct nodo *sig; } nodo_t;\n\nint main(void)\n{\n    nodo_t *lista = NULL;\n    for (int i = 0; i < 2; i++) {\n        nodo_t *n = malloc(sizeof(nodo_t));\n        n->dato = i;\n        n->sig = lista;\n        lista = n;\n    }\n    int *perdido = malloc(sizeof(int));\n    perdido = NULL;\n    free(lista->sig);\n    return lista->dato;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    // Breakpoint en el free (línea 16), F5 y Alt+M.
    let pos = a.buf().buf.linea_columna_a_pos(15, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::Char('b'), KeyModifiers::CONTROL);
    tecla(&mut a, KeyCode::F(5), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.depuracion
            .as_ref()
            .is_some_and(|d| d.ubicacion.as_ref().is_some_and(|(_, l)| *l == 16))
    });
    assert!(a.depuracion.as_ref().unwrap().bishop.is_some());
    tecla(&mut a, KeyCode::Char('m'), KeyModifiers::ALT);
    esperar(&mut a, &rx, |a| {
        a.depuracion
            .as_ref()
            .is_some_and(|d| matches!(d.memoria, Some(Ok(_))))
    });
    let p = pantalla(&mut a, 200, 50);
    assert!(
        p.contains("Memoria (bishop)") && p.contains("en vivo"),
        "{p}"
    );
    // La lista con sus dos nodos numerados, la flecha entre ellos y la fuga de `perdido`.
    assert!(p.contains("#2 0x") && p.contains("#1 0x"), "{p}");
    assert!(p.contains("dato = 1") && p.contains("─► #1"), "{p}");
    assert!(p.contains("#3 0x") && p.contains("fuga"), "{p}");
    assert!(p.contains("malloc(4) → #3 en main.c:14"), "{p}");

    // F10 sobre el free: el evento y el puntero que quedó colgando en el nodo #2.
    tecla(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.depuracion.as_ref().is_some_and(|d| {
            d.ubicacion.as_ref().is_some_and(|(_, l)| *l == 17)
                && matches!(&d.memoria, Some(Ok(m)) if m.line == 17)
        })
    });
    let p = pantalla(&mut a, 200, 50);
    assert!(p.contains("free(#1) en main.c:16"), "{p}");
    assert!(p.contains("⚠ colgante"), "{p}");
    a.accion(jonesy_tui::accion::Accion::Detener);
}

#[test]
fn guardar_el_buffer_del_inicio_y_guardar_como() {
    // Hallazgo: lo que se escribía en el buffer sin nombre del inicio no se podía guardar.
    let dir = proyecto(&[(".jonesy.toml", "[ripley]\nactivo = false\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    assert!(a.buf().buf.ruta.is_none());
    escribir(&mut a, "int main(void) { return 0; }");
    tecla(&mut a, KeyCode::Char('s'), KeyModifiers::CONTROL);
    // Ctrl+S pregunta dónde, con un nombre libre propuesto.
    assert!(
        matches!(&a.modal, Some(Modal::GuardarComo { texto }) if texto == "main.c"),
        "{:?}",
        a.mensaje
    );
    for _ in 0..6 {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, "src/hola.c");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let ruta = dir.path().join("src/hola.c");
    assert_eq!(
        std::fs::read_to_string(&ruta).unwrap(),
        "int main(void) { return 0; }"
    );
    // Canónicas: el temporal cambia de nombre (/var es /private/var en macOS, RUNNER~1 en Windows).
    let abierta = a
        .buf()
        .buf
        .ruta
        .clone()
        .expect("el buffer quedó con su ruta");
    assert_eq!(
        abierta.canonicalize().unwrap(),
        ruta.canonicalize().unwrap()
    );
    assert!(!a.buf().buf.modificado());
    assert!(pantalla(&mut a, 120, 30).contains("hola.c"));

    // Archivo → Guardar como… no pisa un archivo que ya existe.
    std::fs::write(dir.path().join("otro.c"), "// ya estaba\n").unwrap();
    a.accion(jonesy_tui::accion::Accion::GuardarComo);
    for _ in 0..20 {
        tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    }
    escribir(&mut a, "otro.c");
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a
        .mensaje
        .as_ref()
        .is_some_and(|(m, _, _)| m.contains("Ya existe otro.c")));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("otro.c")).unwrap(),
        "// ya estaba\n"
    );
    assert!(matches!(a.modal, Some(Modal::GuardarComo { .. })));
}

#[test]
fn los_hallazgos_siguen_a_su_linea_al_editar() {
    // Hallazgo: las anotaciones de gaff quedaban en su número de línea mientras el código se
    // corría, hasta el próximo análisis.
    let dir = proyecto(&[
        (
            "main.c",
            "int main(void)\n{\n    int x;\n    return 0;\n}\n",
        ),
        (
            ".jonesy.toml",
            "[ripley]\nactivo = false\n[integraciones]\nen_vivo = false\n",
        ),
    ]);
    let (mut a, _rx) = app(dir.path(), false);
    let ruta = dir.path().join("main.c");
    a.abrir_archivo(&ruta, true);
    let ruta = a.buf().buf.ruta.clone().unwrap();
    a.diag_herramientas.insert(
        ("gaff".into(), ruta.clone()),
        vec![jonesy_core::diagnostico::Diagnostico {
            archivo: Some(ruta.clone()),
            linea: 3,
            mensaje: "x sin usar".into(),
            herramienta: Some("gaff".into()),
            ..Default::default()
        }],
    );
    let linea_gaff = |a: &App| a.diag_herramientas.values().flatten().next().unwrap().linea;
    // Dos líneas nuevas arriba (Enter al final de la línea 1).
    let fin = a.buf().buf.linea_columna_a_pos(0, 14);
    a.buf_mut().buf.mover_a(fin, false);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(linea_gaff(&a), 5);
    // Enter al principio de su línea: baja con el código.
    let inicio = a.buf().buf.linea_columna_a_pos(4, 0);
    a.buf_mut().buf.mover_a(inicio, false);
    tecla(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(linea_gaff(&a), 6);
    // Borrar las líneas vacías de arriba la vuelve a subir.
    let p = a.buf().buf.linea_columna_a_pos(2, 0);
    a.buf_mut().buf.mover_a(p, false);
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(linea_gaff(&a), 4);
    let p = a.buf().buf.linea_columna_a_pos(2, 0);
    a.buf_mut().buf.mover_a(p, false);
    tecla(&mut a, KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(linea_gaff(&a), 3);
    assert!(a
        .diagnosticos_linea(&ruta, 2)
        .iter()
        .any(|d| d.mensaje == "x sin usar"));
    assert_eq!(
        a.buf().buf.contenido().lines().nth(2).map(str::trim),
        Some("int x;")
    );
}

#[test]
#[cfg(unix)] // gcc y gdb
fn el_depurador_dice_su_estado_y_cuando_reiniciar() {
    for herramienta in ["gcc", "gdb"] {
        if std::process::Command::new(herramienta)
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
    }
    // Hallazgo: no era claro el estado del depurador ni cuándo detener y reiniciar.
    let codigo = "#include <stdio.h>\n\nint main(void)\n{\n    int x = 1;\n    printf(\"%d\\n\", x);\n    return 0;\n}\n";
    let dir = proyecto(&[
        ("main.c", codigo),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let pos = a.buf().buf.linea_columna_a_pos(5, 4);
    a.buf_mut().buf.mover_a(pos, false);
    tecla(&mut a, KeyCode::Char('b'), KeyModifiers::CONTROL);
    tecla(&mut a, KeyCode::F(5), KeyModifiers::NONE);
    let detenido = |a: &App| {
        a.depuracion
            .as_ref()
            .is_some_and(|d| d.fase() == jonesy_tui::app::FaseDepuracion::Detenido)
    };
    esperar(&mut a, &rx, detenido);
    let p = pantalla(&mut a, 160, 40);
    assert!(p.contains("⏸ DETENIDO") && p.contains("F10 paso"), "{p}");
    // Sin cambios, al terminar F5 vuelve a correr el mismo programa.
    assert!(a.depuracion.as_ref().is_some_and(|d| !d.codigo_cambiado));

    // Editar el C mientras se depura: hay que reiniciar para depurar la versión nueva.
    let pos = a.buf().buf.linea_columna_a_pos(4, 13);
    a.buf_mut().buf.mover_a(pos, false);
    escribir(&mut a, "0");
    assert!(a.depuracion.as_ref().unwrap().codigo_cambiado);
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("⚠ CÓDIGO CAMBIADO") && p.contains("↻ Reiniciar"),
        "{p}"
    );

    // Termina: F5 ya no corre el ejecutable viejo sino que recompila y vuelve a empezar.
    tecla(&mut a, KeyCode::F(5), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        a.depuracion
            .as_ref()
            .is_some_and(|d| d.fase() == jonesy_tui::app::FaseDepuracion::Termino)
    });
    let p = pantalla(&mut a, 160, 40);
    assert!(
        p.contains("terminó (código 0)") && p.contains("[F5 Reiniciar]"),
        "{p}"
    );
    tecla(&mut a, KeyCode::F(5), KeyModifiers::NONE);
    esperar(&mut a, &rx, |a| {
        detenido(a) && !a.depuracion.as_ref().unwrap().codigo_cambiado
    });
    assert!(std::fs::read_to_string(dir.path().join("main.c"))
        .unwrap()
        .contains("int x = 10;"));
    a.accion(jonesy_tui::accion::Accion::Detener);
}

#[test]
#[cfg(unix)] // sh
fn el_explorador_ve_los_archivos_creados_desde_afuera() {
    // Hallazgo: el plugin de holden creaba holden_mocks.c y no aparecía en el explorador.
    let manifiesto = r#"
[[integracion]]
nombre = "mocks"
descripcion = "Crea un archivo como holden generate"
binario = "sh"
cuando = "manual"
archivos = ["*.c"]

  [[integracion.accion]]
  titulo = "Generar mocks"
  comando = "touch {dir}/holden_mocks.c"
  modo = "panel"
"#;
    let dir = proyecto(&[
        ("main.c", MAIN),
        (".jonesy/integraciones/mocks.toml", manifiesto),
        (".jonesy.toml", "[ripley]\nactivo = false\n"),
    ]);
    let (mut a, rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("main.c"), true);
    let nombres = |a: &App| -> Vec<String> {
        a.explorador
            .filas
            .iter()
            .map(|f| f.nombre.clone())
            .collect()
    };
    pantalla(&mut a, 120, 30);
    assert!(!nombres(&a).contains(&"holden_mocks.c".to_string()));
    a.correr_accion_herramienta("mocks", 0);
    esperar(&mut a, &rx, |a| a.tareas_en_curso().is_empty());
    assert!(nombres(&a).contains(&"holden_mocks.c".to_string()));
    assert_eq!(
        a.explorador.seleccionada().unwrap().nombre,
        "holden_mocks.c"
    );
    assert!(
        a.mensaje
            .as_ref()
            .is_some_and(|(m, _, _)| m.contains("mocks creó holden_mocks.c")),
        "{:?}",
        a.mensaje
    );

    // Un archivo creado desde la terminal aparece en el sondeo siguiente, sin apretar r, y la
    // selección sigue en su archivo.
    std::fs::write(dir.path().join("aaa.c"), "").unwrap();
    std::thread::sleep(jonesy_tui::app::SONDEO_GIT + Duration::from_millis(100));
    a.tic();
    assert!(nombres(&a).contains(&"aaa.c".to_string()));
    assert_eq!(
        a.explorador.seleccionada().unwrap().nombre,
        "holden_mocks.c"
    );
}

// ------------------------------------------------------------------ cierre de paneles con el mouse

fn clic_en_cierre_en(a: &mut App, zona: ratatui::layout::Rect) {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    a.evento(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: zona.x + 1,
        row: zona.y,
        modifiers: KeyModifiers::NONE,
    }));
}

fn clic_en_cierre(a: &mut App, panel: PanelCerrable) {
    let (zona, _) = *a
        .zonas
        .cierres_paneles
        .iter()
        .find(|(_, p)| *p == panel)
        .unwrap_or_else(|| panic!("sin botón para {panel:?}"));
    clic_en_cierre_en(a, zona);
}

fn tiene_cierre(a: &App, panel: PanelCerrable) -> bool {
    a.zonas.cierres_paneles.iter().any(|(_, p)| *p == panel)
}

#[test]
fn cada_panel_se_cierra_con_su_boton() {
    let dir = proyecto(&[("main.c", MAIN), ("consigna.md", "# Consigna\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('t'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::F(4), KeyModifiers::NONE);
    let p = pantalla(&mut a, 160, 45);
    assert!(p.contains("[×]"), "{p}");

    clic_en_cierre(&mut a, PanelCerrable::Navegador);
    assert!(a.navegador.is_none());
    clic_en_cierre_tras_dibujar(&mut a, PanelCerrable::Inferior);
    assert!(!a.panel_inferior);
    clic_en_cierre_tras_dibujar(&mut a, PanelCerrable::Lateral);
    assert!(a.lateral.is_none());
    clic_en_cierre_tras_dibujar(&mut a, PanelCerrable::QuickDoc);
    assert!(!a.quickdoc_visible);
    clic_en_cierre_tras_dibujar(&mut a, PanelCerrable::Consigna);
    assert!(!a.consigna_visible);
    pantalla(&mut a, 160, 45);
    assert!(a.zonas.cierres_paneles.is_empty());
}

fn clic_en_cierre_tras_dibujar(a: &mut App, panel: PanelCerrable) {
    pantalla(a, 160, 45);
    clic_en_cierre(a, panel);
}

#[test]
fn cerrar_el_panel_con_foco_lo_devuelve_al_editor_y_dice_como_volver() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    assert_eq!(a.foco, Foco::Navegador);
    pantalla(&mut a, 120, 30);

    clic_en_cierre(&mut a, PanelCerrable::Navegador);

    assert_eq!(a.foco, Foco::Editor);
    let aviso = a.mensaje.as_ref().map(|m| m.0.clone()).unwrap_or_default();
    assert!(aviso.contains("Alt+E"), "{aviso}");
}

#[test]
fn cerrar_un_panel_sin_foco_no_se_lo_quita_a_otro() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('g'), KeyModifiers::ALT);
    assert_eq!(a.foco, Foco::Lateral);
    pantalla(&mut a, 160, 40);

    clic_en_cierre(&mut a, PanelCerrable::Navegador);

    assert_eq!(a.foco, Foco::Lateral);
    assert!(a.lateral.is_some());
}

#[test]
fn cerrar_un_panel_maximizado_vuelve_a_la_vista_normal() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    tecla(&mut a, KeyCode::Char('z'), KeyModifiers::ALT);
    assert!(a.maximizado);
    pantalla(&mut a, 120, 30);

    clic_en_cierre(&mut a, PanelCerrable::Navegador);

    assert!(!a.maximizado);
    assert!(a.navegador.is_none());
}

#[test]
fn con_un_modal_abierto_el_boton_no_cierra_el_panel() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    pantalla(&mut a, 120, 30);
    let zona = *a
        .zonas
        .cierres_paneles
        .iter()
        .find(|(_, p)| *p == PanelCerrable::Navegador)
        .unwrap();
    tecla(&mut a, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert!(a.modal.is_some());
    pantalla(&mut a, 120, 30);

    clic_en_cierre_en(&mut a, zona.0);

    assert!(a.navegador.is_some());
}

#[test]
fn las_pestanas_de_la_barra_izquierda_no_ceden_su_lugar() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 120, 30);
    assert!(
        p.contains("Archivos") && p.contains("Proyecto") && p.contains("Esquema"),
        "{p}"
    );

    let r = a.areas.izquierdo.unwrap();
    let (zona, _) = *a
        .zonas
        .cierres_paneles
        .iter()
        .find(|(_, p)| *p == PanelCerrable::Navegador)
        .unwrap();
    assert!(a
        .zonas
        .pestanas_nav
        .iter()
        .all(|(t, _)| !t.intersects(zona)));
    assert_eq!(zona.y, r.y + r.height - 1, "va al borde inferior");

    clic_en_cierre(&mut a, PanelCerrable::Navegador);
    assert!(a.navegador.is_none());
}

#[test]
fn el_boton_no_tapa_las_pestanas_del_panel_inferior() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    tecla(&mut a, KeyCode::Char('t'), KeyModifiers::ALT);
    for ancho in [40, 60, 90, 120, 160] {
        pantalla(&mut a, ancho, 30);
        for (zona, panel) in &a.zonas.cierres_paneles {
            if *panel == PanelCerrable::Inferior {
                assert!(
                    a.zonas
                        .pestanas_inferior
                        .iter()
                        .all(|(r, _)| !r.intersects(*zona)),
                    "{ancho}"
                );
            }
        }
    }
    pantalla(&mut a, 160, 30);
    assert!(tiene_cierre(&a, PanelCerrable::Inferior));
}

#[test]
fn la_vista_previa_se_cierra_con_su_boton() {
    let dir = proyecto(&[("main.c", MAIN), ("notas.md", "# Notas\n")]);
    let (mut a, _rx) = app(dir.path(), false);
    a.abrir_archivo(&dir.path().join("notas.md"), true);
    tecla(&mut a, KeyCode::Char('p'), KeyModifiers::CONTROL);
    assert!(a.preview_markdown);
    pantalla(&mut a, 120, 30);

    clic_en_cierre(&mut a, PanelCerrable::Preview);

    assert!(!a.preview_markdown);
}

#[test]
fn en_ascii_el_boton_no_usa_unicode() {
    let dir = proyecto(&[("main.c", MAIN)]);
    let (mut a, _rx) = app(dir.path(), false);
    a.sim.ascii = true;
    tecla(&mut a, KeyCode::Char('e'), KeyModifiers::ALT);
    let p = pantalla(&mut a, 120, 30);
    assert!(p.contains("[x]") && !p.contains("[×]"), "{p}");
}
