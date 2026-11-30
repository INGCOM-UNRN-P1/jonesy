//! Dibujo de vistas diff lado a lado.

use super::*;

// ------------------------------------------------------------------ diff

/// Escribe una celda de diff (número + texto) en `x..x+ancho` de la fila `y`.
/// Cómo dibujar las celdas de un diff: lenguaje (para el resaltado) y desplazamiento
/// horizontal.
struct CtxDiff {
    lenguaje: Lenguaje,
    desp_h: usize,
}

/// Escribe una celda de diff (número + texto resaltado) en la fila `area`.
fn celda_diff(
    buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    celda: Option<&jonesy_core::diff::Celda>,
    izquierda: bool,
    marca: Option<char>,
    ctx: &CtxDiff,
) {
    use jonesy_core::diff::Tipo;
    let (x, y, ancho) = (area.x, area.y, area.width);
    let (fondo, fuerte) = if izquierda {
        (tema::borrado(), tema::borrado_fuerte())
    } else {
        (tema::agregado(), tema::agregado_fuerte())
    };
    let Some(c) = celda else {
        // Sin línea de este lado: relleno tenue.
        for i in 0..ancho {
            buf[(x + i, y)]
                .set_symbol("╱")
                .set_style(Style::default().fg(tema::relleno()));
        }
        return;
    };
    let fondo = if c.tipo == Tipo::Igual {
        tema::fondo()
    } else {
        fondo
    };
    let base = Style::default().bg(fondo);
    for i in 0..ancho {
        buf[(x + i, y)].set_symbol(" ").set_style(base);
    }
    let num = format!("{:>4} ", c.num);
    buf.set_string(x, y, &num, base.fg(tema::atenuado()));
    let mut col = x + 5;
    if let Some(m) = marca {
        buf.set_string(
            col,
            y,
            m.to_string(),
            base.fg(if izquierda { tema::error() } else { tema::ok() }),
        );
        col += 2;
    }
    // Resaltado de sintaxis de la línea (sin arrastrar estado: un diff muestra fragmentos).
    let chars: Vec<char> = c.texto.chars().collect();
    let tramos = resaltado::resaltar(ctx.lenguaje, &chars, &mut resaltado::Estado::default());
    let fin = x + ancho;
    if ctx.desp_h > 0 && !chars.is_empty() {
        buf.set_string(col.saturating_sub(1), y, "‹", base.fg(tema::atenuado()));
    }
    let mut t = 0;
    for (i, ch) in chars.iter().enumerate().skip(ctx.desp_h) {
        let w = unicode_width::UnicodeWidthChar::width(*ch)
            .unwrap_or(1)
            .max(1) as u16;
        if col + w > fin {
            buf.set_string(fin.saturating_sub(1), y, "›", base.fg(tema::atenuado()));
            break;
        }
        while t < tramos.len() && tramos[t].1 <= i {
            t += 1;
        }
        let mut estilo = base;
        if t < tramos.len() && tramos[t].0 <= i {
            estilo = estilo.patch(estilo_clase(tramos[t].2)).bg(fondo);
        }
        if c.resaltes.iter().any(|(a, b)| i >= *a && i < *b) {
            estilo = estilo.bg(fuerte).add_modifier(Modifier::BOLD);
        }
        let mut b = [0u8; 4];
        buf[(col, y)]
            .set_symbol(ch.encode_utf8(&mut b))
            .set_style(estilo);
        col += w;
    }
}

/// Modal de diferencias: lado a lado (vieja | nueva) o unificado, con el tramo cambiado
/// de cada línea resaltado.
pub(super) fn dibujar_diff(
    f: &mut Frame,
    area: Rect,
    titulo: &str,
    filas: &[jonesy_core::diff::FilaDiff],
    desplazamiento: usize,
    lado_a_lado: bool,
    ctx_base: (Lenguaje, usize),
) {
    use jonesy_core::diff::{FilaDiff, Tipo};
    // Lenguaje del archivo de las filas visibles: el del último encabezado de archivo
    // anterior (diffs de varios archivos) o el del diff.
    let lenguaje_de =
        |nombre: &str| Lenguaje::de_ruta(Path::new(nombre.rsplit(" → ").next().unwrap_or(nombre)));
    let mut ctx = CtxDiff {
        lenguaje: filas[..desplazamiento.min(filas.len())]
            .iter()
            .rev()
            .find_map(|f| match f {
                FilaDiff::Archivo(n) => Some(lenguaje_de(n)),
                _ => None,
            })
            .unwrap_or(ctx_base.0),
        desp_h: ctx_base.1,
    };
    let r = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    );
    limpiar(f, r);
    let (agregadas, borradas) = jonesy_core::diff::estadistica(filas);
    // En terminales angostas el lado a lado no entra: se muestra unificado.
    let lado_a_lado = lado_a_lado && r.width >= 70;
    let vista = if lado_a_lado {
        "lado a lado"
    } else {
        "unificado"
    };
    let b = bloque(
        Line::from(vec![
            Span::raw(format!(" {titulo} ")),
            Span::styled(format!("+{agregadas} "), Style::default().fg(tema::ok())),
            Span::styled(format!("−{borradas} "), Style::default().fg(tema::error())),
            Span::styled(
                format!("· {vista} · s alterna · n/p cambio · ←→ desplaza · Esc cierra "),
                Style::default().fg(tema::atenuado()),
            ),
        ]),
        true,
    );
    let i = b.inner(r);
    f.render_widget(b, r);
    // Las filas lógicas se expanden a filas de pantalla (en unificado un cambio son dos).
    let mut pantalla: Vec<(&FilaDiff, Option<bool>)> = vec![];
    for fila in filas.iter().skip(desplazamiento) {
        if pantalla.len() >= i.height as usize {
            break;
        }
        match fila {
            FilaDiff::Par { izq, der } if !lado_a_lado => {
                let igual = izq.as_ref().is_some_and(|c| c.tipo == Tipo::Igual);
                if igual {
                    pantalla.push((fila, None));
                } else {
                    if izq.is_some() {
                        pantalla.push((fila, Some(true)));
                    }
                    if der.is_some() {
                        pantalla.push((fila, Some(false)));
                    }
                }
            }
            _ => pantalla.push((fila, None)),
        }
    }
    let mitad = i.width / 2;
    let buf = f.buffer_mut();
    for (n, (fila, lado)) in pantalla.into_iter().take(i.height as usize).enumerate() {
        let y = i.y + n as u16;
        match fila {
            FilaDiff::Archivo(nombre) => {
                ctx.lenguaje = lenguaje_de(nombre);
                let t = format!(" {nombre} ");
                buf.set_string(
                    i.x,
                    y,
                    "━".repeat(i.width as usize),
                    Style::default().fg(tema::acento()),
                );
                buf.set_string(
                    i.x + 2,
                    y,
                    &t,
                    Style::default()
                        .fg(tema::acento())
                        .add_modifier(Modifier::BOLD),
                );
            }
            FilaDiff::Bloque(b) => {
                let t: String = b.chars().take(i.width as usize).collect();
                buf.set_string(i.x, y, t, Style::default().fg(tema::nota()));
            }
            FilaDiff::Par { izq, der } if lado_a_lado => {
                celda_diff(
                    buf,
                    Rect::new(i.x, y, mitad.saturating_sub(1), 1),
                    izq.as_ref(),
                    true,
                    None,
                    &ctx,
                );
                buf[(i.x + mitad - 1, y)]
                    .set_symbol("│")
                    .set_style(Style::default().fg(tema::atenuado()));
                celda_diff(
                    buf,
                    Rect::new(i.x + mitad, y, i.width - mitad, 1),
                    der.as_ref(),
                    false,
                    None,
                    &ctx,
                );
            }
            FilaDiff::Par { izq, der } => match lado {
                None => celda_diff(
                    buf,
                    Rect::new(i.x, y, i.width, 1),
                    izq.as_ref(),
                    true,
                    Some(' '),
                    &ctx,
                ),
                Some(true) => celda_diff(
                    buf,
                    Rect::new(i.x, y, i.width, 1),
                    izq.as_ref(),
                    true,
                    Some('-'),
                    &ctx,
                ),
                Some(false) => celda_diff(
                    buf,
                    Rect::new(i.x, y, i.width, 1),
                    der.as_ref(),
                    false,
                    Some('+'),
                    &ctx,
                ),
            },
        }
    }
    if filas.len() > i.height as usize {
        let pie = format!(" {}/{} ", desplazamiento + 1, filas.len());
        buf.set_string(
            r.x + r.width.saturating_sub(pie.chars().count() as u16 + 2),
            r.y + r.height - 1,
            pie,
            Style::default().fg(tema::atenuado()),
        );
    }
}

