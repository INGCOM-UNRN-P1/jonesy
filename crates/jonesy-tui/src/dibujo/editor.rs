//! Dibujo de la zona del editor: consigna, pestañas, texto y vista previa.

use std::collections::HashMap;

use jonesy_core::buffer::Buffer;

use super::*;

// ------------------------------------------------------------------ consigna

pub(super) fn dibujar_consigna(f: &mut Frame, app: &mut App, r: Rect) {
    let foco = app.foco == Foco::Consigna;
    let titulo = if app.examen.is_some() {
        " Consigna (solo lectura) "
    } else {
        " Consigna "
    };
    let b = bloque_app(app, titulo, foco);
    let interior = b.inner(r);
    f.render_widget(b, r);
    let sim = app.sim.clone();
    let Some(c) = &mut app.consigna else { return };
    if c.doc.as_ref().is_none_or(|(w, _)| *w != interior.width) {
        c.doc = Some((
            interior.width,
            markdown::renderizar(&c.fuente, interior.width, &sim),
        ));
    }
    let (_, doc) = c.doc.as_ref().unwrap();
    c.desplazamiento = c.desplazamiento.min(doc.lineas.len().saturating_sub(1));
    let lineas: Vec<Line> = doc
        .lineas
        .iter()
        .skip(c.desplazamiento)
        .take(interior.height as usize)
        .cloned()
        .collect();
    f.render_widget(Paragraph::new(lineas), interior);
    if foco {
        resaltar_enlace(f.buffer_mut(), interior, doc, c.desplazamiento, c.enlace);
    }
}

/// Invierte las celdas del enlace elegido con Tab (si está a la vista).
fn resaltar_enlace(
    buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    doc: &markdown::Documento,
    desp: usize,
    sel: Option<usize>,
) {
    let Some(e) = sel.and_then(|i| doc.enlaces.get(i)) else {
        return;
    };
    if e.linea < desp || e.linea >= desp + area.height as usize {
        return;
    }
    let y = area.y + (e.linea - desp) as u16;
    for x in e.ini..e.fin.min(area.width as usize) {
        let celda = &mut buf[(area.x + x as u16, y)];
        celda.set_style(celda.style().add_modifier(Modifier::REVERSED));
    }
}

// ------------------------------------------------------------------ editor

pub(super) fn dibujar_area_editor(f: &mut Frame, app: &mut App, r: Rect) -> Option<(u16, u16)> {
    // Fila de pestañas de buffers.
    let (tabs, cuerpo) = (
        Rect { height: 1, ..r },
        Rect {
            y: r.y + 1,
            height: r.height.saturating_sub(1),
            ..r
        },
    );
    dibujar_pestanas_buffers(f, app, tabs);
    let md = app.buf().buf.lenguaje == Lenguaje::Markdown;
    if app.preview_markdown && md && cuerpo.width >= 40 {
        let mitad = cuerpo.width / 2;
        let izq = Rect {
            width: mitad,
            ..cuerpo
        };
        let der = Rect {
            x: cuerpo.x + mitad,
            width: cuerpo.width - mitad,
            ..cuerpo
        };
        let c = dibujar_editor(f, app, izq);
        dibujar_preview(f, app, der);
        c
    } else {
        dibujar_editor(f, app, cuerpo)
    }
}

/// Título de cada pestaña; con nombres repetidos se agrega el directorio.
fn titulos_pestanas(app: &App) -> Vec<String> {
    let nombres: Vec<String> = app.buffers.iter().map(|b| b.buf.nombre()).collect();
    app.buffers
        .iter()
        .zip(&nombres)
        .map(|(b, n)| {
            let repetido = nombres.iter().filter(|m| *m == n).count() > 1;
            match (&b.buf.ruta, repetido) {
                (Some(r), true) => {
                    let dir = r
                        .parent()
                        .map(|d| app.proyecto.relativa(d))
                        .filter(|d| !d.is_empty())
                        .unwrap_or_else(|| ".".into());
                    format!("{n} ({dir})")
                }
                _ => n.clone(),
            }
        })
        .collect()
}

fn dibujar_pestanas_buffers(f: &mut Frame, app: &mut App, r: Rect) {
    f.render_widget(
        Block::default().style(Style::default().bg(tema::fondo_linea())),
        r,
    );
    let ascii = app.sim.ascii;
    let titulos = titulos_pestanas(app);
    let textos: Vec<String> = app
        .buffers
        .iter()
        .zip(&titulos)
        .map(|(b, t)| {
            let marca = match (b.buf.modificado(), b.buf.solo_lectura, ascii) {
                (true, _, false) => " ●",
                (true, _, true) => " *",
                (false, true, false) => " 🔒",
                (false, true, true) => " RO",
                _ => "",
            };
            format!(" {t}{marca} ")
        })
        .collect();
    let cierre = if ascii { "x " } else { "× " };
    let ancho = |i: usize| UnicodeWidthStr::width(textos[i].as_str()) as u16 + 2 + 1;
    // La pestaña activa siempre a la vista: se corre la primera visible si hace falta.
    let disponible = r.width.saturating_sub(4);
    app.primera_pestana = app.primera_pestana.min(app.activo);
    while app.primera_pestana < app.activo
        && (app.primera_pestana..=app.activo).map(ancho).sum::<u16>() > disponible
    {
        app.primera_pestana += 1;
    }
    let mut x = r.x;
    if app.primera_pestana > 0 {
        let zona = Rect::new(x, r.y, 2, 1);
        f.render_widget(
            Paragraph::new(if ascii { "<" } else { "‹" })
                .style(Style::default().fg(tema::acento())),
            zona,
        );
        app.zonas.desborde_pestanas.push((zona, -1));
        x += 2;
    }
    let mut ultima = app.primera_pestana;
    #[allow(clippy::needless_range_loop)] // `i` también indexa app.buffers y las zonas
    for i in app.primera_pestana..app.buffers.len() {
        let w = ancho(i);
        if x + w > r.x + r.width.saturating_sub(2) && i > app.primera_pestana {
            break;
        }
        let activa = i == app.activo;
        let estilo = if activa {
            Style::default()
                .bg(tema::fondo_seleccion())
                .fg(tema::fuerte())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .bg(tema::fondo_linea())
                .fg(tema::atenuado())
        };
        let ancho_texto = w - 3;
        let zona = Rect::new(x, r.y, ancho_texto, 1);
        f.render_widget(Paragraph::new(textos[i].clone()).style(estilo), zona);
        let zona_cierre = Rect::new(x + ancho_texto, r.y, 2, 1);
        f.render_widget(
            Paragraph::new(cierre).style(estilo.remove_modifier(Modifier::BOLD).fg(if activa {
                tema::error()
            } else {
                tema::atenuado()
            })),
            zona_cierre,
        );
        app.zonas.pestanas_buffers.push((zona, i));
        app.zonas.cierres_buffers.push((zona_cierre, i));
        x += w;
        ultima = i;
    }
    if ultima + 1 < app.buffers.len() {
        let zona = Rect::new(r.x + r.width - 2, r.y, 2, 1);
        f.render_widget(
            Paragraph::new(if ascii { ">" } else { "›" })
                .style(Style::default().fg(tema::acento())),
            zona,
        );
        app.zonas.desborde_pestanas.push((zona, 1));
    }
}

fn dibujar_editor(f: &mut Frame, app: &mut App, r: Rect) -> Option<(u16, u16)> {
    if r.height == 0 || r.width < 8 {
        return None;
    }
    let foco = app.foco == Foco::Editor && app.modal.is_none();
    let activo = app.activo;
    if app.buffers[activo].hex.is_some() {
        return dibujar_hex(f, app, r, foco);
    }
    let ruta = app.buffers[activo].buf.ruta.clone();
    let lineas_total = app.buffers[activo].buf.lineas();
    let digitos = lineas_total.max(1).to_string().len().max(3) as u16;
    let ancho_gutter = 1 + digitos + 2;
    let gutter = Rect {
        width: ancho_gutter.min(r.width),
        ..r
    };
    let texto = Rect {
        x: r.x + gutter.width,
        width: r.width - gutter.width,
        ..r
    };
    app.zonas.editor = Some(ZonaEditor { texto, gutter });

    let m = marcas_del_archivo(app, ruta.as_deref());
    let margen = Margen {
        x: gutter.x,
        digitos,
    };
    let mouse = app.desplazado_por_mouse;
    let sim = app.sim.clone();
    let ba = &mut app.buffers[activo];
    let b = &mut ba.buf;
    let alto = texto.height as usize;
    let (cl, cc) = b.linea_columna();
    let cursor_chars: Vec<char> = b.linea_texto(cl).chars().collect();
    let cursor_vis = columnas_visuales(&cursor_chars)[cc.min(cursor_chars.len())];
    if !mouse {
        seguir_al_cursor(b, cl, cursor_vis, alto, texto.width as usize);
    }
    b.desplazamiento = b.desplazamiento.min(lineas_total.saturating_sub(1));
    let desp = b.desplazamiento;
    let desp_h = b.desplazamiento_h;
    let seleccion = b.seleccion();
    let version = b.version;
    let lenguaje = b.lenguaje;
    let pareja = (foco && lenguaje == Lenguaje::C)
        .then(|| b.pareja())
        .flatten();
    let mut estado = {
        let bref = &*b;
        ba.cache.estado_en(version, lenguaje, desp, |i| {
            bref.linea_texto(i).chars().collect()
        })
    };
    let b = &ba.buf;
    let buf = f.buffer_mut();
    for fila in 0..alto {
        let y = texto.y + fila as u16;
        let linea = desp + fila;
        // Fondo de la línea.
        let es_actual = linea == cl;
        let es_depurador = m.linea_depurador == Some(linea);
        let fondo = if es_depurador {
            tema::linea_depurador()
        } else if es_actual && foco {
            tema::fondo_linea()
        } else {
            tema::fondo()
        };
        for x in r.x..r.x + r.width {
            buf[(x, y)]
                .set_symbol(" ")
                .set_style(Style::default().bg(fondo));
        }
        if linea >= lineas_total {
            buf[(gutter.x + 1, y)]
                .set_symbol("~")
                .set_fg(tema::atenuado());
            continue;
        }
        let fila = Fila {
            y,
            linea,
            fondo,
            es_actual,
            es_depurador,
        };
        dibujar_gutter(buf, &margen, &fila, b, &m, &sim);
        // Texto con resaltado y selección.
        let chars: Vec<char> = b.linea_texto(linea).chars().collect();
        let tramos = resaltado::resaltar(lenguaje, &chars, &mut estado);
        let cols = columnas_visuales(&chars);
        let inicio_linea = b.linea_columna_a_pos(linea, 0);
        // Espacios al final (salvo donde se está escribiendo) y sangría que mezcla tabs y
        // espacios: se ven, para poder corregirlos.
        let util = chars.len()
            - chars
                .iter()
                .rev()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count();
        let marcar_final = lenguaje != Lenguaje::Markdown && !(linea == cl && cc >= util);
        let sangria = chars
            .iter()
            .take_while(|c| **c == ' ' || **c == '\t')
            .count();
        let subrayar = subrayados(&m.diags_col, linea, &chars);
        let mezclada = chars[..sangria].contains(&' ') && chars[..sangria].contains(&'\t');
        let mut t = 0;
        for (i, &c) in chars.iter().enumerate() {
            let vis = cols[i];
            if vis < desp_h {
                continue;
            }
            let x = vis - desp_h;
            if x >= texto.width as usize {
                break;
            }
            while t < tramos.len() && tramos[t].1 <= i {
                t += 1;
            }
            let mut estilo = Style::default().bg(fondo);
            if t < tramos.len() && tramos[t].0 <= i {
                estilo = estilo.patch(estilo_clase(tramos[t].2));
            }
            let pos = inicio_linea + i;
            // La llave o paréntesis del cursor y su pareja.
            if pareja.is_some_and(|(a, z)| pos == a || pos == z) {
                estilo = estilo
                    .bg(tema::fondo_seleccion())
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
            }
            if let Some((_, _, sev)) = subrayar.iter().find(|(a, z, _)| i >= *a && i < *z) {
                estilo = estilo
                    .fg(tema::color_severidad(*sev))
                    .add_modifier(Modifier::UNDERLINED);
            }
            if seleccion.is_some_and(|(a, z)| pos >= a && pos < z) {
                estilo = estilo.bg(tema::fondo_seleccion());
            }
            let celda = &mut buf[(texto.x + x as u16, y)];
            if i >= util && util < chars.len() && marcar_final {
                let marca = if sim.ascii { "." } else { "·" };
                celda
                    .set_symbol(marca)
                    .set_style(estilo.fg(tema::atenuado()).bg(tema::borrado()));
            } else if c == '\t' && mezclada && i < sangria {
                let marca = if sim.ascii { ">" } else { "→" };
                celda
                    .set_symbol(marca)
                    .set_style(estilo.fg(tema::advertencia()));
            } else if c == '\t' {
                // En Makefiles el TAB importa: se muestra para distinguirlo de los espacios.
                if lenguaje == Lenguaje::Makefile {
                    let marca = if sim.ascii { ">" } else { "→" };
                    celda
                        .set_symbol(marca)
                        .set_style(estilo.fg(tema::atenuado()));
                } else {
                    celda.set_symbol(" ").set_style(estilo);
                }
            } else {
                let mut s = [0u8; 4];
                celda.set_symbol(c.encode_utf8(&mut s)).set_style(estilo);
            }
        }
        // Selección que incluye el salto de línea.
        if seleccion
            .is_some_and(|(a, z)| inicio_linea + chars.len() >= a && inicio_linea + chars.len() < z)
        {
            let vis = cols[chars.len()];
            if vis >= desp_h && vis - desp_h < texto.width as usize {
                buf[(texto.x + (vis - desp_h) as u16, y)].set_bg(tema::fondo_seleccion());
            }
        }
        diagnostico_al_final(
            buf,
            &fila,
            &m.diags,
            texto,
            cols[chars.len()].saturating_sub(desp_h),
            sim.ascii,
        );
    }
    let _ = estado;
    if foco && cl >= desp && cl < desp + alto && cursor_vis >= desp_h {
        let x = texto.x + (cursor_vis - desp_h) as u16;
        if x < texto.x + texto.width {
            return Some((x, texto.y + (cl - desp) as u16));
        }
    }
    None
}

/// Lo que se marca en el margen y al final de las líneas del archivo activo.
struct MarcasArchivo {
    /// Línea (0-based) donde está detenido el depurador.
    linea_depurador: Option<usize>,
    marcas: Vec<usize>,
    bps: Vec<usize>,
    /// ✓/✗ junto a cada TEST(…) según la última corrida de las pruebas.
    resultados_pruebas: HashMap<String, bool>,
    /// (línea, columna 0-based, gravedad, texto) de los diagnósticos de este archivo.
    diags_col: Vec<(usize, usize, Severidad, String)>,
    /// (línea, gravedad, texto): lo mismo sin la columna.
    diags: Vec<(usize, Severidad, String)>,
}

fn marcas_del_archivo(app: &App, ruta: Option<&Path>) -> MarcasArchivo {
    let es_este = |a: &Path| ruta.is_some_and(|r| mismo_archivo(a, r));
    let linea_depurador = app
        .depuracion
        .as_ref()
        .and_then(|d| d.ubicacion.clone())
        .and_then(|(a, l)| es_este(&a).then_some(l - 1));
    let marcas = app
        .marcadores
        .iter()
        .filter(|(a, _)| es_este(a))
        .map(|(_, l)| l - 1)
        .collect();
    let bps = app
        .breakpoints
        .iter()
        .filter(|(a, _)| es_este(a))
        .map(|(_, l)| l - 1)
        .collect();
    let diags_col: Vec<(usize, usize, Severidad, String)> = match ruta {
        Some(p) => app
            .diagnosticos()
            .into_iter()
            .filter(|d| d.archivo.as_deref().is_some_and(|a| mismo_archivo(a, p)))
            .map(|d| {
                let codigo = d
                    .codigo
                    .as_deref()
                    .map(|c| format!(" [{c}]"))
                    .unwrap_or_default();
                let primero = if app.papel_en_cascada(d) == Some(false) {
                    "▶ empezá por acá: "
                } else {
                    ""
                };
                (
                    d.linea.saturating_sub(1),
                    d.columna.saturating_sub(1),
                    d.severidad,
                    format!(
                        "{primero}{}{codigo}",
                        d.resumen.as_deref().unwrap_or(&d.mensaje)
                    ),
                )
            })
            .collect(),
        None => vec![],
    };
    let diags = diags_col
        .iter()
        .map(|(l, _, s, t)| (*l, *s, t.clone()))
        .collect();
    MarcasArchivo {
        linea_depurador,
        marcas,
        bps,
        resultados_pruebas: app.resultados_pruebas.clone(),
        diags_col,
        diags,
    }
}

/// Desplaza la vista (vertical y horizontal) para que el cursor quede visible.
fn seguir_al_cursor(b: &mut Buffer, cl: usize, cursor_vis: usize, alto: usize, ancho: usize) {
    if cl < b.desplazamiento {
        b.desplazamiento = cl;
    } else if cl >= b.desplazamiento + alto {
        b.desplazamiento = cl + 1 - alto;
    }
    if cursor_vis < b.desplazamiento_h {
        b.desplazamiento_h = cursor_vis;
    } else if cursor_vis >= b.desplazamiento_h + ancho.saturating_sub(1) {
        b.desplazamiento_h = cursor_vis + 2 - ancho.max(2);
    }
}

/// Dónde se dibuja el margen: su columna y el ancho de los números de línea.
struct Margen {
    x: u16,
    digitos: u16,
}

/// Una fila visible del editor.
struct Fila {
    y: u16,
    /// Línea del buffer (0-based).
    linea: usize,
    fondo: Color,
    es_actual: bool,
    es_depurador: bool,
}

/// Margen de una línea: resultado de la prueba, marcador, breakpoint, número y diagnóstico.
fn dibujar_gutter(
    buf: &mut ratatui::buffer::Buffer,
    g: &Margen,
    fila: &Fila,
    b: &Buffer,
    m: &MarcasArchivo,
    sim: &tema::Simbolos,
) {
    let (x, y, fondo, linea) = (g.x, fila.y, fila.fondo, fila.linea);
    if !m.resultados_pruebas.is_empty() {
        let texto_linea = b.linea_texto(linea);
        let nombre = texto_linea
            .trim_start()
            .strip_prefix("TEST(")
            .map(|r| r.split([')', ',', ' ']).next().unwrap_or("").to_string());
        if let Some(paso) = nombre.and_then(|n| m.resultados_pruebas.get(&n)) {
            let (simbolo, color) = match (*paso, sim.ascii) {
                (true, false) => ("✓", tema::ok()),
                (true, true) => ("+", tema::ok()),
                (false, false) => ("✗", tema::error()),
                (false, true) => ("x", tema::error()),
            };
            buf[(x, y)]
                .set_symbol(simbolo)
                .set_style(Style::default().fg(color).bg(fondo));
        }
    }
    if m.marcas.contains(&linea) {
        buf[(x, y)]
            .set_symbol(if sim.ascii { "#" } else { "◆" })
            .set_fg(tema::acento());
    }
    if m.bps.contains(&linea) {
        buf[(x, y)].set_symbol(sim.breakpoint).set_fg(tema::error());
    }
    if fila.es_depurador {
        buf[(x, y)]
            .set_symbol(sim.linea_actual)
            .set_fg(tema::advertencia());
    }
    let num = format!("{:>w$}", linea + 1, w = g.digitos as usize);
    let estilo_num = if fila.es_actual {
        Style::default().fg(tema::fuerte())
    } else {
        Style::default().fg(tema::atenuado())
    };
    buf.set_string(x + 1, y, &num, estilo_num);
    let peor = m.diags.iter().filter(|d| d.0 == linea).map(|d| d.1).min();
    if let Some(s) = peor {
        buf[(x + 1 + g.digitos, y)]
            .set_symbol("▎")
            .set_fg(tema::color_severidad(s));
    }
}

/// La columna exacta de cada diagnóstico de la línea: se subraya el token entero.
fn subrayados(
    diags_col: &[(usize, usize, Severidad, String)],
    linea: usize,
    chars: &[char],
) -> Vec<(usize, usize, Severidad)> {
    diags_col
        .iter()
        .filter(|(l, c, _, _)| *l == linea && *c > 0 && *c < chars.len())
        .map(|(_, c, s, _)| {
            let es_id = |x: char| x.is_alphanumeric() || x == '_';
            let fin = if es_id(chars[*c]) {
                (*c..chars.len())
                    .find(|&k| !es_id(chars[k]))
                    .unwrap_or(chars.len())
            } else {
                c + 1
            };
            (*c, fin, *s)
        })
        .collect()
}

/// Texto virtual: el diagnóstico más grave al final de la línea (RF-3.2). `fin_texto` es
/// la columna visible donde termina el texto de la línea.
fn diagnostico_al_final(
    buf: &mut ratatui::buffer::Buffer,
    fila: &Fila,
    diags: &[(usize, Severidad, String)],
    texto: Rect,
    fin_texto: usize,
    ascii: bool,
) {
    let (y, fondo) = (fila.y, fila.fondo);
    let Some((_, sev, msg)) = diags
        .iter()
        .filter(|d| d.0 == fila.linea)
        .min_by_key(|d| d.1)
    else {
        return;
    };
    let fin = fin_texto + 3;
    if fin + 4 < texto.width as usize {
        let disponible = texto.width as usize - fin;
        let icono = match sev {
            Severidad::Error => "■ ",
            Severidad::Advertencia => "▲ ",
            _ => "● ",
        };
        let icono = if ascii { "<< " } else { icono };
        let s: String = format!("{icono}{msg}").chars().take(disponible).collect();
        buf.set_string(
            texto.x + fin as u16,
            y,
            s,
            Style::default()
                .fg(tema::color_severidad(*sev))
                .bg(fondo)
                .add_modifier(Modifier::ITALIC),
        );
    }
}

fn dibujar_preview(f: &mut Frame, app: &mut App, r: Rect) {
    let foco_preview = app.foco == Foco::Preview && app.modal.is_none();
    let titulo = if foco_preview {
        " Vista previa · Tab enlaces · Enter abre "
    } else {
        " Vista previa "
    };
    let b = bloque_app(app, titulo, foco_preview);
    let interior = b.inner(r);
    f.render_widget(b, r);
    app.zonas.preview = Some(interior);
    let sim = app.sim.clone();
    let ba = &mut app.buffers[app.activo];
    let version = ba.buf.version;
    let vencido = ba.ultimo_cambio.elapsed() >= crate::app::DEBOUNCE_PREVIEW;
    let desactualizado = ba
        .preview
        .as_ref()
        .is_none_or(|(v, w, _)| *v != version || *w != interior.width);
    // Debounce (RF-8.2): no se rerenderiza mientras se tipea.
    if desactualizado && (vencido || ba.preview.is_none()) {
        let doc = markdown::renderizar(&ba.buf.contenido(), interior.width, &sim);
        ba.preview = Some((version, interior.width, doc));
    }
    if let Some((_, _, doc)) = &ba.preview {
        ba.preview_desplazamiento = ba
            .preview_desplazamiento
            .min(doc.lineas.len().saturating_sub(1));
        let lineas: Vec<Line> = doc
            .lineas
            .iter()
            .skip(ba.preview_desplazamiento)
            .take(interior.height as usize)
            .cloned()
            .collect();
        f.render_widget(Paragraph::new(lineas), interior);
        if foco_preview {
            resaltar_enlace(
                f.buffer_mut(),
                interior,
                doc,
                ba.preview_desplazamiento,
                ba.preview_enlace,
            );
        }
    }
}
