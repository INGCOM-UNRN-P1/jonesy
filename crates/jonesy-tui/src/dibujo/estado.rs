//! Dibujo de la barra de estado.

use super::*;

// ------------------------------------------------------------------ barra de estado

pub(super) fn dibujar_estado(f: &mut Frame, app: &mut App, r: Rect) {
    let fondo = Style::default()
        .bg(tema::fondo_barra())
        .fg(tema::texto_barra());
    f.render_widget(Block::default().style(fondo), r);
    let izq = partes_izquierda(app, fondo);
    let necesario: u16 = izq.iter().map(|s| s.width() as u16).sum();
    let mut botones = botones_estado(app);
    achicar_botones(
        &mut botones,
        r.width,
        app.mensaje.is_some().then_some(necesario),
    );
    let ancho_der = ancho_botones(&botones);
    let ancho_izq = r.width.saturating_sub(ancho_der);
    f.render_widget(
        Paragraph::new(Line::from(izq)).style(fondo),
        Rect {
            width: ancho_izq,
            ..r
        },
    );
    if ancho_der <= r.width {
        let mut x = r.x + ancho_izq;
        for (t, a) in botones {
            let w = UnicodeWidthStr::width(t.as_str()) as u16;
            let zona = Rect::new(x, r.y, w, 1);
            f.render_widget(Paragraph::new(t).style(fondo.fg(tema::acento())), zona);
            app.zonas.botones.push((zona, a));
            x += w + 1;
        }
    }
}

/// Izquierda de la barra: examen, vista, archivo, posición, valor bajo el cursor, módulo,
/// tareas en curso y el último aviso.
fn partes_izquierda(app: &App, fondo: Style) -> Vec<Span<'static>> {
    let b = &app.buf().buf;
    let (l, c) = b.linea_columna();
    let mut izq: Vec<Span> = vec![];
    if app.examen.is_some() {
        izq.push(Span::styled(
            " EXAMEN ",
            Style::default()
                .bg(tema::error())
                .fg(tema::sobre_acento())
                .add_modifier(Modifier::BOLD),
        ));
    }
    if app.modo() == Modo::Compacto {
        let vista = match app.vista {
            Vista::Consigna => "F7 consigna",
            Vista::Codigo => "F8 código",
            Vista::Terminal => "F9 terminal",
            Vista::Doc => "F4 doc",
            Vista::Navegador => "Alt+E navegador",
        };
        izq.push(Span::styled(
            format!(" {vista} "),
            Style::default().bg(tema::fondo_seleccion()),
        ));
    }
    izq.push(Span::styled(
        format!(" {}{} ", b.nombre(), if b.modificado() { "*" } else { "" }),
        fondo.add_modifier(Modifier::BOLD),
    ));
    let posicion = match app.buf().hex.as_deref() {
        Some(v) => format!("offset 0x{:x} ", v.cursor),
        None => format!("Ln {}, Col {} ", l + 1, c + 1),
    };
    izq.push(Span::styled(posicion, fondo.fg(tema::atenuado())));
    // Depurando: el valor del nombre bajo el cursor o el mouse.
    if let Some((nombre, Some(Ok(valor)))) = &app.valor_cursor {
        let corto: String = valor.chars().take(40).collect();
        izq.push(Span::styled(
            format!("{nombre} = {corto} "),
            fondo.fg(tema::acento()).add_modifier(Modifier::BOLD),
        ));
    }
    // Módulo (biblioteca o ejercicio) del archivo activo: ahí actúan F6, Ctrl+F5 y F5.
    if let Some(m) = app.proyecto.modulo_activo(app.buf().buf.ruta.as_deref()) {
        izq.push(Span::styled(
            format!("[{}] ", m.nombre),
            fondo.fg(tema::acento()),
        ));
    }
    let tareas = app.tareas_en_curso();
    if !tareas.is_empty() {
        izq.push(Span::styled(
            format!(" {}… ", tareas.join(", ")),
            fondo.fg(tema::nota()).add_modifier(Modifier::ITALIC),
        ));
    }
    if let Some((m, n, _)) = &app.mensaje {
        let color = match n {
            Nivel::Info => tema::nota(),
            Nivel::Ok => tema::ok(),
            Nivel::Aviso => tema::advertencia(),
            Nivel::Error => tema::error(),
        };
        izq.push(Span::styled(format!(" {m}"), fondo.fg(color)));
    }
    izq
}

/// Derecha de la barra: git y botones (RF-2.1: compilar con un clic).
fn botones_estado(app: &App) -> Vec<(String, Accion)> {
    let mut botones: Vec<(String, Accion)> = vec![
        ("[F6 Compilar]".into(), Accion::Compilar),
        (
            match app
                .clave_ejercicio()
                .and_then(|k| app.entradas.get(&k))
                .and_then(|p| p.file_name())
            {
                Some(n) => format!("[^F5 Ejecutar < {}]", n.to_string_lossy()),
                None => "[^F5 Ejecutar]".into(),
            },
            Accion::Ejecutar,
        ),
        (
            if let Some(d) = &app.depuracion {
                match (d.fase(), d.codigo_cambiado) {
                    (crate::app::FaseDepuracion::Termino, true) => "[F5 Reiniciar]",
                    (crate::app::FaseDepuracion::Termino, false) => "[F5 Correr de nuevo]",
                    _ => "[F5 Continuar]",
                }
            } else if app.ultimo_fallo.is_some() {
                "[F5 Ver dónde falló]"
            } else {
                "[F5 Depurar]"
            }
            .into(),
            Accion::Depurar,
        ),
        ("[Terminal]".into(), Accion::Terminal),
    ];
    // Conmutador de compilar al guardar (Alt+B); achicado queda «[✓]» o «[✗]».
    botones.insert(
        1,
        (
            format!(
                "[{} compilar al guardar]",
                if app.compilar_al_guardar {
                    "✓"
                } else {
                    "✗"
                }
            ),
            Accion::CompilarAlGuardar,
        ),
    );
    // Pruebas del ejercicio, si su Makefile (o el de la raíz) tiene objetivo test.
    if app
        .proyecto
        .comando_probar(app.activo_ruta().as_deref())
        .is_some()
    {
        botones.insert(2, ("[^F6 Probar]".into(), Accion::Probar));
    }
    // Documentación del proyecto ausente o vieja: botón para regenerarla (no se versiona).
    if let Some(aviso) = app.aviso_doc() {
        botones.insert(
            0,
            (
                format!("[{aviso}: {}]", app.etiqueta_comando_doc()),
                Accion::GenerarDoc,
            ),
        );
    }
    let git = app
        .git_estado
        .as_ref()
        .map(|e| e.resumen())
        .unwrap_or_default();
    if app.repo.is_some() {
        botones.push((
            format!("[{} {}]", app.sim.rama, git.trim()),
            Accion::PanelGit,
        ));
    }
    botones
}

/// Ancho que ocupan los botones, con un espacio tras cada uno.
fn ancho_botones(b: &[(String, Accion)]) -> u16 {
    b.iter()
        .map(|(t, _)| UnicodeWidthStr::width(t.as_str()) as u16 + 1)
        .sum()
}

/// Ajusta los botones al ancho. `aviso` es el ancho de la izquierda cuando hay un aviso
/// que mostrar.
fn achicar_botones(botones: &mut Vec<(String, Accion)>, ancho: u16, aviso: Option<u16>) {
    // Si no entran, se descartan los últimos botones: la izquierda (archivo, posición,
    // vista y mensajes) conserva al menos 36 columnas.
    while !botones.is_empty() && ancho_botones(botones) + 36 > ancho {
        botones.pop();
    }
    // Con un aviso, que se lea entero: los botones se achican a su tecla («[F6]»),
    // primero los de texto fijo y al final los que dicen algo del momento («Ver dónde
    // falló», «Ejecutar < entrada.txt»); si todavía no entra, se descartan los últimos.
    // Un aviso que no entraría ni sin botones (los largos también salen en su panel)
    // los deja como están.
    let Some(necesario) = aviso.filter(|n| *n <= ancho) else {
        return;
    };
    let orden = [
        Accion::Terminal,
        Accion::CompilarAlGuardar,
        Accion::PanelGit,
        Accion::Compilar,
        Accion::Probar,
        Accion::GenerarDoc,
        Accion::Ejecutar,
        Accion::Depurar,
    ];
    for accion in orden {
        if necesario + ancho_botones(botones) <= ancho {
            break;
        }
        for (t, a) in botones.iter_mut() {
            if *a == accion {
                if let Some((tecla, _)) = t.split_once(' ') {
                    *t = format!("{tecla}]");
                }
            }
        }
    }
    while !botones.is_empty() && necesario + ancho_botones(botones) > ancho {
        botones.pop();
    }
}
