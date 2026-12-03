//! Dibujo del visor hexadecimal.

use crate::app::VisorHex;

use super::*;

/// El visor hexadecimal en la zona del editor (pestaña de un binario): una línea con
/// qué es el archivo, offset · bytes · ASCII con el cursor y la última coincidencia, y
/// al pie el valor del byte del cursor y las teclas.
pub(super) fn dibujar_hex(f: &mut Frame, app: &mut App, r: Rect, foco: bool) -> Option<(u16, u16)> {
    app.zonas.editor = Some(ZonaEditor {
        texto: r,
        gutter: Rect { width: 0, ..r },
    });
    let activo = app.activo;
    let v = app.buffers[activo].hex.as_deref_mut()?;
    if r.height < 4 {
        return None;
    }
    f.render_widget(
        Paragraph::new(Line::styled(
            format!(" {}", v.resumen),
            Style::default()
                .fg(tema::acento())
                .add_modifier(Modifier::BOLD),
        )),
        Rect { height: 1, ..r },
    );
    let i = Rect {
        x: r.x + 1,
        y: r.y + 1,
        width: r.width.saturating_sub(1),
        height: r.height - 1,
    };
    let cuerpo = Rect {
        height: i.height - 2,
        ..i
    };
    let pie = Rect {
        y: i.y + i.height - 2,
        height: 2,
        ..i
    };
    if let Some((titulo, lineas, desp)) = &v.detalle {
        dibujar_detalle(f, titulo, lineas, *desp, cuerpo, pie);
    } else {
        dibujar_bytes(f, v, cuerpo, pie);
    }
    dibujar_entrada(f, v, pie, foco)
}

/// Fila del pie donde van las teclas o el campo de entrada.
fn fila_ayuda(pie: Rect) -> Rect {
    Rect {
        y: pie.y + 1,
        height: 1,
        ..pie
    }
}

/// Un detalle (información del ELF, símbolos…) en lugar de los bytes.
fn dibujar_detalle(
    f: &mut Frame,
    titulo: &str,
    lineas: &[String],
    desp: usize,
    cuerpo: Rect,
    pie: Rect,
) {
    let tenue = Style::default().fg(tema::atenuado());
    let mut l: Vec<Line> = vec![Line::styled(
        titulo.to_string(),
        Style::default()
            .fg(tema::acento())
            .add_modifier(Modifier::BOLD),
    )];
    l.extend(
        lineas
            .iter()
            .skip(desp)
            .take(cuerpo.height as usize - 1)
            .map(|x| Line::raw(x.clone())),
    );
    f.render_widget(Paragraph::new(l).wrap(Wrap { trim: false }), cuerpo);
    f.render_widget(
        Paragraph::new(Line::styled(
            "↑ ↓ RePág AvPág desplazan · g ir a un offset · Esc vuelve a los bytes",
            tenue,
        )),
        fila_ayuda(pie),
    );
}

/// Offset · bytes · ASCII, y al pie el valor del byte del cursor y las teclas.
fn dibujar_bytes(f: &mut Frame, v: &mut VisorHex, cuerpo: Rect, pie: Rect) {
    let tenue = Style::default().fg(tema::atenuado());
    let ancho = jonesy_core::hex::ancho_para(cuerpo.width as usize);
    let alto = cuerpo.height as usize;
    // Si cambió el ancho, la primera fila se alinea al nuevo.
    if v.ancho != ancho {
        v.ancho = ancho;
        v.inicio = v.inicio / ancho * ancho;
    }
    v.alto = alto;
    let ir = v.cursor;
    v.ir(ir);
    let l = if v.datos.is_empty() {
        vec![Line::styled("(archivo vacío)", tenue)]
    } else {
        filas_de_bytes(v, ancho, alto)
    };
    f.render_widget(Paragraph::new(l), cuerpo);
    f.render_widget(
        Paragraph::new(Line::styled(
            info_byte(v),
            Style::default().fg(tema::texto()),
        )),
        Rect { height: 1, ..pie },
    );
    let ayuda =
        "g ir a · / buscar · n siguiente · i información · s símbolos · ? atajos · Ctrl+W cierra";
    f.render_widget(Paragraph::new(Line::styled(ayuda, tenue)), fila_ayuda(pie));
}

/// Las filas visibles: offset, bytes en hexadecimal y su versión ASCII, con el cursor y
/// la última coincidencia resaltados.
fn filas_de_bytes(v: &VisorHex, ancho: usize, alto: usize) -> Vec<Line<'static>> {
    let tenue = Style::default().fg(tema::atenuado());
    let (cursor, marca) = (v.cursor, v.marca);
    let en_marca = |o: usize| marca > 0 && o > cursor && o < cursor + marca;
    let mut l: Vec<Line> = vec![];
    for fila in 0..alto {
        let base = v.inicio + fila * ancho;
        if base >= v.datos.len() && !(v.datos.is_empty() && fila == 0) {
            break;
        }
        let mut spans = vec![Span::styled(format!("{base:08x}  "), tenue)];
        let mut ascii = vec![Span::styled("|", tenue)];
        for k in 0..ancho {
            let o = base + k;
            let estilo_byte = |b: u8| {
                let s = if b == 0 {
                    tenue
                } else if (0x20..0x7f).contains(&b) {
                    Style::default().fg(tema::texto())
                } else {
                    Style::default().fg(tema::acento())
                };
                if o == cursor {
                    s.add_modifier(Modifier::REVERSED)
                } else if en_marca(o) {
                    s.bg(tema::advertencia()).fg(tema::sobre_acento())
                } else {
                    s
                }
            };
            match v.datos.get(o) {
                Some(&b) => {
                    spans.push(Span::styled(format!("{b:02x}"), estilo_byte(b)));
                    ascii.push(Span::styled(
                        jonesy_core::hex::visible(b).to_string(),
                        estilo_byte(b),
                    ));
                }
                None => {
                    spans.push(Span::raw("  "));
                    ascii.push(Span::raw(" "));
                }
            }
            spans.push(Span::raw(if k % 8 == 7 && k + 1 < ancho {
                "  "
            } else {
                " "
            }));
        }
        ascii.push(Span::styled("|", tenue));
        spans.push(Span::raw(" "));
        spans.extend(ascii);
        l.push(Line::from(spans));
    }
    l
}

/// El byte del cursor: hexadecimal, decimal, carácter y como int de 4 bytes.
fn info_byte(v: &VisorHex) -> String {
    let cursor = v.cursor;
    match v.datos.get(cursor) {
        Some(&b) => {
            let int = v
                .datos
                .get(cursor..cursor + 4)
                .map(|x| {
                    format!(
                        " · int desde acá: {}",
                        i32::from_le_bytes([x[0], x[1], x[2], x[3]])
                    )
                })
                .unwrap_or_default();
            format!(
                "offset 0x{cursor:x} ({cursor}) de {} · byte 0x{b:02x} = {b} = {:?}{int}",
                v.datos.len(),
                jonesy_core::hex::visible(b)
            )
        }
        None => String::new(),
    }
}

/// El campo de «ir a» o de búsqueda, sobre el pie. Devuelve dónde va el cursor.
fn dibujar_entrada(f: &mut Frame, v: &VisorHex, pie: Rect, foco: bool) -> Option<(u16, u16)> {
    let (ir, texto) = v.entrada.as_ref()?;
    let etiqueta = if *ir {
        "Ir al offset (0x1f0, 1f0h o decimal): "
    } else {
        "Buscar (texto o bytes: 7f 45 4c 46): "
    };
    let linea = format!("{etiqueta}{texto}");
    let fila = fila_ayuda(pie);
    f.render_widget(Clear, fila);
    f.render_widget(
        Paragraph::new(Line::styled(
            linea.clone(),
            Style::default().fg(tema::acento()),
        )),
        fila,
    );
    foco.then_some((
        fila.x + (UnicodeWidthStr::width(linea.as_str()) as u16).min(fila.width.saturating_sub(1)),
        fila.y,
    ))
}
