//! Dibujo del panel lateral (Git, Reglas, Variables, CatScan).

use super::*;

// ------------------------------------------------------------------ panel lateral

pub(super) fn dibujar_lateral(f: &mut Frame, app: &mut App, r: Rect) {
    let foco = app.foco == Foco::Lateral;
    match app.lateral {
        Some(Lateral::Git) => dibujar_git(f, app, r, foco),
        Some(Lateral::Reglas) => dibujar_reglas(f, app, r, foco),
        Some(Lateral::Variables) => dibujar_variables(f, app, r, foco),
        Some(Lateral::CatScan) => dibujar_catscan(f, app, r, foco),
        None => {}
    }
}

fn dibujar_git(f: &mut Frame, app: &mut App, r: Rect, foco: bool) {
    let b = bloque_app(app, " Git ", foco);
    let i = b.inner(r);
    f.render_widget(b, r);
    let Some(e) = app.git_estado.clone() else {
        f.render_widget(
            Paragraph::new("El proyecto no está en un repositorio git.")
                .style(Style::default().fg(tema::atenuado()))
                .wrap(Wrap { trim: true }),
            i,
        );
        if i.height > 3 {
            botones_fila(
                f,
                app,
                i.x,
                i.y + 2,
                i.width,
                &[
                    ("[ Clonar repositorio ]", Accion::GitClonar),
                    ("[ Abrir en Terminal ]", Accion::Terminal),
                ],
            );
        }
        return;
    };
    let mut cabecera = vec![Line::from(vec![
        Span::styled(
            format!(
                "{}{}",
                app.sim.rama,
                e.rama.clone().unwrap_or("(sin rama)".into())
            ),
            Style::default()
                .fg(tema::acento())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "{}{}",
                if e.adelante > 0 {
                    format!("  ↑{}", e.adelante)
                } else {
                    String::new()
                },
                if e.atras > 0 {
                    format!("  ↓{}", e.atras)
                } else {
                    String::new()
                }
            ),
            Style::default().fg(tema::advertencia()),
        ),
    ])];
    let ayuda = if app.git.log.is_some() {
        "Enter ver commit · m marca otro para comparar · z deshace el último · l volver · ? atajos"
    } else {
        "Espacio stage · a/u todo · c commit · d descarta · l log · s subir · b traer · Enter diff · ? atajos"
    };
    cabecera.push(Line::styled(ayuda, Style::default().fg(tema::atenuado())));
    let alto_cab = cabecera.len() as u16;
    f.render_widget(
        Paragraph::new(cabecera).wrap(Wrap { trim: true }),
        Rect {
            height: alto_cab.min(i.height),
            ..i
        },
    );
    // Botones (RF-11.5: las operaciones avanzadas se delegan a la terminal).
    if i.height > alto_cab + 2 {
        botones_fila(
            f,
            app,
            i.x,
            i.y + alto_cab,
            i.width,
            &[
                ("[Commit]", Accion::GitCommit),
                ("[Log]", Accion::GitLog),
                ("[Clonar]", Accion::GitClonar),
                ("[Abrir en Terminal]", Accion::Terminal),
            ],
        );
    }
    let lista = Rect {
        y: i.y + alto_cab + 2,
        height: i.height.saturating_sub(alto_cab + 2),
        ..i
    };
    let alto = lista.height as usize;
    if let Some(log) = &app.git.log {
        let sel = app.git.sel_log.min(log.len().saturating_sub(1));
        let base = sel.saturating_sub(alto.saturating_sub(1));
        app.zonas.lista_lateral = Some((lista, base));
        let lineas: Vec<Line> = log
            .iter()
            .enumerate()
            .skip(base)
            .take(alto)
            .map(|(n, c)| {
                let fondo = if n == sel {
                    tema::fondo_seleccion()
                } else {
                    tema::fondo()
                };
                let marca = if app.git.marcado.as_deref() == Some(c.hash.as_str()) {
                    "● "
                } else {
                    "  "
                };
                Line::from(vec![
                    Span::styled(marca, Style::default().fg(tema::acento()).bg(fondo)),
                    Span::styled(
                        format!("{} ", c.hash),
                        Style::default().fg(tema::advertencia()).bg(fondo),
                    ),
                    Span::styled(c.resumen.clone(), Style::default().bg(fondo)),
                    Span::styled(
                        format!(" · {}", c.cuando),
                        Style::default().fg(tema::atenuado()).bg(fondo),
                    ),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lineas), lista);
        return;
    }
    if e.entradas.is_empty() {
        f.render_widget(
            Paragraph::new("Árbol de trabajo limpio.").style(Style::default().fg(tema::ok())),
            lista,
        );
        return;
    }
    let sel = app.git.sel.min(e.entradas.len() - 1);
    let base = sel.saturating_sub(alto.saturating_sub(1));
    app.zonas.lista_lateral = Some((lista, base));
    let lineas: Vec<Line> = e
        .entradas
        .iter()
        .enumerate()
        .skip(base)
        .take(alto)
        .map(|(n, en)| {
            let fondo = if n == sel {
                tema::fondo_seleccion()
            } else {
                tema::fondo()
            };
            let (marca, color) = if en.en_stage() && !en.sin_stage() {
                ("[S]", tema::ok())
            } else if en.en_stage() {
                ("[±]", tema::advertencia())
            } else {
                ("[ ]", tema::atenuado())
            };
            Line::from(vec![
                Span::styled(format!("{marca} "), Style::default().fg(color).bg(fondo)),
                Span::styled(
                    format!("{:<10} ", en.describir()),
                    Style::default().fg(tema::atenuado()).bg(fondo),
                ),
                Span::styled(en.ruta.clone(), Style::default().bg(fondo)),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lineas), lista);
}

/// Fila de botones clicables; los que no entran se omiten.
fn botones_fila(
    f: &mut Frame,
    app: &mut App,
    x0: u16,
    y: u16,
    ancho: u16,
    botones: &[(&str, Accion)],
) {
    let mut x = x0;
    for (t, a) in botones {
        let w = UnicodeWidthStr::width(*t) as u16;
        if x + w > x0 + ancho {
            break;
        }
        let zona = Rect::new(x, y, w, 1);
        f.render_widget(
            Paragraph::new(*t).style(Style::default().fg(tema::acento())),
            zona,
        );
        app.zonas.botones.push((zona, *a));
        x += w + 1;
    }
}

fn dibujar_reglas(f: &mut Frame, app: &mut App, r: Rect, foco: bool) {
    let b = bloque_app(app, " Hallazgos por tema ", foco);
    let i = b.inner(r);
    f.render_widget(b, r);
    let grupos: Vec<(String, Vec<jonesy_core::Diagnostico>)> = app
        .reglas_agrupadas()
        .into_iter()
        .map(|(c, v)| (c, v.into_iter().cloned().collect()))
        .collect();
    if grupos.is_empty() {
        f.render_widget(
            Paragraph::new("Sin observaciones. Las herramientas del ecosistema (ripley, gaff, kaneda…) corren al guardar; F1 sobre un hallazgo lo explica y Archivo → Configuración del entorno muestra cuáles están activas.")
                .style(Style::default().fg(tema::atenuado()))
                .wrap(Wrap { trim: true }),
            i,
        );
        return;
    }
    // Árbol plano: encabezado de categoría + ítems; la selección cuenta sólo ítems.
    let total: usize = grupos.iter().map(|g| g.1.len()).sum();
    app.sel_regla = app.sel_regla.min(total.saturating_sub(1));
    let mut lineas = vec![];
    let mut n = 0;
    let mut fila_sel = 0;
    for (cat, v) in &grupos {
        lineas.push(Line::styled(
            format!("▾ {cat} ({})", v.len()),
            Style::default()
                .fg(tema::acento())
                .add_modifier(Modifier::BOLD),
        ));
        for d in v {
            let fondo = if n == app.sel_regla {
                tema::fondo_seleccion()
            } else {
                tema::fondo()
            };
            if n == app.sel_regla {
                fila_sel = lineas.len();
            }
            let archivo = d
                .archivo
                .as_deref()
                .and_then(Path::file_name)
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            lineas.push(Line::from(vec![
                Span::styled(
                    format!("  {} ", icono_severidad(d.severidad, app.sim.ascii)),
                    Style::default()
                        .fg(tema::color_severidad(d.severidad))
                        .bg(fondo),
                ),
                Span::styled(
                    format!("{archivo}:{} ", d.linea),
                    Style::default().fg(tema::atenuado()).bg(fondo),
                ),
                Span::styled(
                    d.codigo.clone().unwrap_or_default(),
                    Style::default().fg(tema::estilo()).bg(fondo),
                ),
                Span::styled(format!(" {}", d.mensaje), Style::default().bg(fondo)),
            ]));
            n += 1;
        }
    }
    let alto = i.height as usize;
    let desde = fila_sel.saturating_sub(alto.saturating_sub(1));
    f.render_widget(
        Paragraph::new(
            lineas
                .into_iter()
                .skip(desde)
                .take(alto)
                .collect::<Vec<_>>(),
        ),
        i,
    );
}

fn dibujar_variables(f: &mut Frame, app: &mut App, r: Rect, foco: bool) {
    let b = bloque_app(app, " Marcos y variables ", foco);
    let i = b.inner(r);
    f.render_widget(b, r);
    let Some(d) = &app.depuracion else {
        f.render_widget(
            Paragraph::new("F5 inicia la depuración.").style(Style::default().fg(tema::atenuado())),
            i,
        );
        return;
    };
    let mut l: Vec<Line> = vec![Line::styled(
        "Pila",
        Style::default()
            .fg(tema::acento())
            .add_modifier(Modifier::BOLD),
    )];
    for m in &d.marcos {
        let ubic = match (&m.archivo, m.linea) {
            (Some(a), Some(n)) => format!(
                "{}:{n}",
                a.file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            _ => m.direccion.clone(),
        };
        l.push(Line::from(vec![
            Span::styled(
                format!(" #{} ", m.nivel),
                Style::default().fg(tema::atenuado()),
            ),
            Span::styled(
                format!("{}()", m.funcion),
                Style::default().fg(tema::acento()),
            ),
            Span::styled(format!(" {ubic}"), Style::default().fg(tema::atenuado())),
        ]));
    }
    if !app.vigiladas.is_empty() {
        l.push(Line::raw(""));
        l.push(Line::styled(
            "Vigiladas",
            Style::default()
                .fg(tema::acento())
                .add_modifier(Modifier::BOLD),
        ));
        for (e, v) in &app.vigiladas {
            let (texto, estilo) = match v {
                Some(Ok(x)) => (x.clone(), estilo_clase(resaltado::Clase::Numero)),
                Some(Err(m)) => (m.clone(), Style::default().fg(tema::advertencia())),
                None => ("…".to_string(), Style::default().fg(tema::atenuado())),
            };
            l.push(Line::from(vec![
                Span::styled(" ◉ ", Style::default().fg(tema::atenuado())),
                Span::styled(e.clone(), Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(" = "),
                Span::styled(texto, estilo),
            ]));
        }
    }
    l.push(Line::raw(""));
    l.push(Line::styled(
        "Variables",
        Style::default()
            .fg(tema::acento())
            .add_modifier(Modifier::BOLD),
    ));
    let ancho = i.width as usize;
    for v in &d.variables {
        let mut cabeza = vec![
            Span::styled(
                if v.argumento { " ⇢ " } else { "   " },
                Style::default().fg(tema::atenuado()),
            ),
            Span::styled(format!("{} ", v.tipo), estilo_clase(resaltado::Clase::Tipo)),
            Span::styled(
                v.nombre.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" = "),
        ];
        match jonesy_core::gdb::presentar(&v.tipo, &v.valor) {
            jonesy_core::gdb::Presentacion::Texto(t) => {
                cabeza.push(Span::styled(t, estilo_clase(resaltado::Clase::Numero)));
                l.push(Line::from(cabeza));
            }
            jonesy_core::gdb::Presentacion::Cadena(s) => {
                cabeza.push(Span::styled(
                    format!("«{s}»"),
                    estilo_clase(resaltado::Clase::Cadena),
                ));
                cabeza.push(Span::styled(
                    format!(" ({} car.)", s.chars().count()),
                    Style::default().fg(tema::atenuado()),
                ));
                l.push(Line::from(cabeza));
            }
            jonesy_core::gdb::Presentacion::Tabla(elems) => {
                cabeza.push(Span::styled(
                    format!("{} elementos", elems.len()),
                    Style::default().fg(tema::atenuado()),
                ));
                l.push(Line::from(cabeza));
                // Índices arriba, valores abajo, en tantas filas como haga falta.
                let anchos: Vec<usize> = elems
                    .iter()
                    .enumerate()
                    .map(|(k, e)| k.to_string().len().max(e.chars().count()).min(24))
                    .collect();
                let mut k = 0;
                while k < elems.len() {
                    let mut usado = 5;
                    let mut fin = k;
                    while fin < elems.len() && (fin == k || usado + anchos[fin] + 3 <= ancho) {
                        usado += anchos[fin] + 3;
                        fin += 1;
                    }
                    let mut idx = vec![Span::styled("     ", Style::default())];
                    let mut val = vec![Span::styled("     ", Style::default())];
                    for j in k..fin {
                        let w = anchos[j];
                        let e: String = elems[j].chars().take(w).collect();
                        idx.push(Span::styled(
                            format!("[{j:^w$}]"),
                            Style::default().fg(tema::atenuado()),
                        ));
                        val.push(Span::styled(
                            format!(" {e:^w$} "),
                            estilo_clase(resaltado::Clase::Numero),
                        ));
                    }
                    l.push(Line::from(idx));
                    l.push(Line::from(val));
                    k = fin;
                }
            }
        }
    }
    if d.traza.is_some() || d.bishop.is_some() {
        l.push(Line::raw(""));
        l.push(Line::styled(
            "Alt+M: vista de memoria (stack y heap)",
            Style::default().fg(tema::atenuado()),
        ));
    }
    f.render_widget(Paragraph::new(l).wrap(Wrap { trim: false }), i);
}

fn dibujar_catscan(f: &mut Frame, app: &mut App, r: Rect, foco: bool) {
    let sim = app.sim.clone();
    let en_vivo = app.depuracion.as_ref().is_some_and(|d| d.bishop.is_some());
    let titulo = if en_vivo {
        " Memoria (bishop) "
    } else {
        " Memoria (cat-scan) "
    };
    let b = bloque_app(app, titulo, foco);
    let i = b.inner(r);
    f.render_widget(b, r);
    let Some(d) = &app.depuracion else { return };
    let mensaje = |f: &mut Frame, msg: &str| {
        f.render_widget(
            Paragraph::new(msg.to_string())
                .style(Style::default().fg(tema::atenuado()))
                .wrap(Wrap { trim: false }),
            i,
        );
    };
    // Con bishop, la memoria de la parada actual; si no, el paso de la traza de mem-trace
    // que corresponde a la parada.
    let (paso, notas, pie) = if d.bishop.is_some() {
        match &d.memoria {
            Some(Ok(paso)) => {
                let mut notas = jonesy_core::catscan::eventos_del_paso(paso);
                notas.extend(jonesy_core::catscan::fugas_del_paso(paso));
                (paso, notas, " en vivo ".to_string())
            }
            Some(Err(e)) => return mensaje(f, &format!("bishop no pudo leer la memoria: {e}")),
            None if d.gdb.corriendo => return mensaje(f, "El programa está corriendo…"),
            None if d.ubicacion.is_none() => {
                return mensaje(f, "La memoria se ve cuando el programa se detiene.")
            }
            None => return mensaje(f, "Leyendo la memoria…"),
        }
    } else {
        let (Some(t), Some(p)) = (&d.traza, d.paso_traza) else {
            return mensaje(
                f,
                if d.traza.is_none() {
                    "Esperando la traza de mem-trace… (con bishop instalado, la memoria se ve en vivo)"
                } else {
                    "Esta parada no figura en la traza de mem-trace."
                },
            );
        };
        // Abajo: lo que pasó con el heap en este paso y, en el último, cómo terminó.
        let mut notas = jonesy_core::catscan::eventos_del_paso(&t.steps[p]);
        if p + 1 == t.steps.len() {
            notas.extend(jonesy_core::catscan::resumen_final(t));
        }
        (
            &t.steps[p],
            notas,
            format!(" paso {}/{} ", p + 1, t.steps.len()),
        )
    };
    let alto_notas = (notas.len() as u16).min(i.height / 3);
    let lienzo_area = Rect {
        height: i.height - alto_notas,
        ..i
    };
    let lienzo = jonesy_core::catscan::dibujar(paso, lienzo_area.width as usize);
    let buf = f.buffer_mut();
    for (fila, celdas) in lienzo
        .filas
        .iter()
        .enumerate()
        .take(lienzo_area.height as usize)
    {
        for (col, c) in celdas.iter().enumerate().take(lienzo_area.width as usize) {
            let mut s = [0u8; 4];
            let ch = sim.degradar(c.c);
            buf[(i.x + col as u16, i.y + fila as u16)]
                .set_symbol(ch.encode_utf8(&mut s))
                .set_style(tema::tono_catscan(c.tono));
        }
    }
    for (n, (tono, texto)) in notas.iter().take(alto_notas as usize).enumerate() {
        let t: String = texto
            .chars()
            .map(|c| sim.degradar(c))
            .take(i.width as usize)
            .collect();
        buf.set_string(
            i.x,
            lienzo_area.y + lienzo_area.height + n as u16,
            t,
            tema::tono_catscan(*tono),
        );
    }
    if i.width as usize > pie.chars().count() && r.height > 1 {
        buf.set_string(
            r.x + r.width - pie.chars().count() as u16 - 1,
            r.y + r.height - 1,
            &pie,
            Style::default().fg(tema::atenuado()),
        );
    }
}

