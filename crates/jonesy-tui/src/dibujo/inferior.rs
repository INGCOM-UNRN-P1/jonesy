//! Dibujo del panel inferior: terminal, búsqueda, problemas y depurador.

use crate::app::{Depuracion, FaseDepuracion};

use super::*;

// ------------------------------------------------------------------ panel inferior

pub(super) fn dibujar_inferior(f: &mut Frame, app: &mut App, r: Rect) -> Option<(u16, u16)> {
    let foco = app.foco == Foco::Inferior && app.modal.is_none();
    // Pestañas en la fila superior (sobre el borde).
    let fila = Rect { height: 1, ..r };
    f.render_widget(
        Block::default().style(
            Style::default()
                .bg(tema::fondo_barra())
                .fg(tema::texto_barra()),
        ),
        fila,
    );
    let mut x = r.x + 1;
    for p in Pestana::TODAS {
        let mut titulo = p.titulo().to_string();
        match p {
            Pestana::Problemas => {
                let n = app.diagnosticos().len();
                if n > 0 {
                    titulo = format!("{titulo} ({n})");
                }
            }
            Pestana::Depurador if app.depuracion.is_none() => continue,
            Pestana::Busqueda => match &app.busqueda_proyecto {
                None => continue,
                Some((_, r)) => titulo = format!("{titulo} ({})", r.hallazgos.len()),
            },
            Pestana::Ejecucion if app.ejecucion.is_none() => continue,
            _ => {}
        }
        let w = titulo.chars().count() as u16 + 2;
        if x + w > r.x + r.width {
            break;
        }
        let estilo = if p == app.pestana {
            Style::default()
                .bg(if foco {
                    tema::acento()
                } else {
                    tema::fondo_seleccion()
                })
                .fg(if foco {
                    tema::sobre_acento()
                } else {
                    tema::fuerte()
                })
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .bg(tema::fondo_barra())
                .fg(tema::atenuado_barra())
        };
        let zona = Rect::new(x, r.y, w, 1);
        f.render_widget(Paragraph::new(format!(" {titulo} ")).style(estilo), zona);
        app.zonas.pestanas_inferior.push((zona, p));
        x += w + 1;
    }
    let cuerpo = Rect {
        y: r.y + 1,
        height: r.height.saturating_sub(1),
        ..r
    };
    match app.pestana {
        Pestana::Problemas => {
            dibujar_problemas(f, app, cuerpo);
            None
        }
        Pestana::Busqueda => {
            dibujar_busqueda(f, app, cuerpo);
            None
        }
        Pestana::Salida => {
            let total = app.salida.len();
            let alto = cuerpo.height as usize;
            app.salida_desplazamiento = app.salida_desplazamiento.min(total.saturating_sub(alto));
            let fin = total - app.salida_desplazamiento;
            let ini = fin.saturating_sub(alto);
            let lineas: Vec<Line> = app.salida[ini..fin]
                .iter()
                .map(|(t, e)| {
                    Line::styled(
                        t.clone(),
                        if *e {
                            Style::default().fg(tema::error())
                        } else {
                            Style::default()
                        },
                    )
                })
                .collect();
            f.render_widget(Paragraph::new(lineas), cuerpo);
            None
        }
        Pestana::Terminal | Pestana::Ejecucion => {
            app.zonas.deck = Some(cuerpo);
            let es_terminal = app.pestana == Pestana::Terminal;
            let deck = if es_terminal {
                app.terminal.as_mut()
            } else {
                app.ejecucion.as_mut()
            };
            let Some(d) = deck else {
                f.render_widget(
                    Paragraph::new("Alt+T abre la terminal.")
                        .style(Style::default().fg(tema::atenuado())),
                    cuerpo,
                );
                return None;
            };
            let (filas, cols) = d.con_pantalla(|s| s.size());
            if (filas, cols) != (cuerpo.height, cuerpo.width)
                && cuerpo.height > 1
                && cuerpo.width > 1
            {
                d.redimensionar(cuerpo.height, cuerpo.width);
            }
            d.tomar_pendiente();
            let vivo = d.vivo();
            let c = d.con_pantalla(|s| {
                crate::vt::dibujar_pantalla(s, cuerpo, f.buffer_mut(), foco && vivo)
            });
            if !vivo {
                let aviso = if es_terminal {
                    " [terminal cerrada: Alt+T abre otra] "
                } else {
                    " [terminado] "
                };
                let w = aviso.chars().count() as u16;
                if cuerpo.width > w {
                    f.buffer_mut().set_string(
                        cuerpo.x + cuerpo.width - w,
                        r.y,
                        aviso,
                        Style::default()
                            .fg(tema::atenuado_barra())
                            .bg(tema::fondo_barra()),
                    );
                }
            }
            c
        }
        Pestana::Depurador => dibujar_depurador(f, app, cuerpo, foco),
    }
}

pub(super) fn icono_severidad(s: Severidad, ascii: bool) -> &'static str {
    match (s, ascii) {
        (Severidad::Error, false) => "✖",
        (Severidad::Advertencia, false) => "▲",
        (Severidad::Nota, false) => "●",
        (Severidad::Estilo, false) => "◆",
        (Severidad::Error, true) => "E",
        (Severidad::Advertencia, true) => "W",
        (Severidad::Nota, true) => "N",
        (Severidad::Estilo, true) => "S",
    }
}

fn dibujar_busqueda(f: &mut Frame, app: &mut App, r: Rect) {
    let Some((patron, res)) = app.busqueda_proyecto.clone() else {
        return;
    };
    if res.hallazgos.is_empty() {
        f.render_widget(
            Paragraph::new(format!(" «{patron}» no aparece en el proyecto."))
                .style(Style::default().fg(tema::atenuado())),
            r,
        );
        return;
    }
    app.sel_busqueda = app.sel_busqueda.min(res.hallazgos.len() - 1);
    let alto = r.height as usize;
    let base = app.sel_busqueda.saturating_sub(alto.saturating_sub(1));
    app.zonas.lista_inferior = Some((r, base));
    let lineas: Vec<Line> = res
        .hallazgos
        .iter()
        .enumerate()
        .skip(base)
        .take(alto)
        .map(|(n, h)| {
            let fondo = if n == app.sel_busqueda {
                tema::fondo_seleccion()
            } else {
                tema::fondo()
            };
            let st = Style::default().bg(fondo);
            let mut spans = vec![Span::styled(
                format!(" {}:{} ", app.proyecto.relativa(&h.archivo), h.linea + 1),
                st.fg(tema::atenuado()),
            )];
            // La línea sin sangría, con lo encontrado resaltado.
            let chars: Vec<char> = h.texto.chars().collect();
            let sangria = chars.iter().take_while(|c| c.is_whitespace()).count();
            let mut ult = sangria;
            for (a, z) in &h.rangos {
                let a = (*a).max(sangria);
                if a > ult {
                    spans.push(Span::styled(chars[ult..a].iter().collect::<String>(), st));
                }
                if *z > a {
                    spans.push(Span::styled(
                        chars[a..*z].iter().collect::<String>(),
                        st.fg(tema::advertencia()).add_modifier(Modifier::BOLD),
                    ));
                }
                ult = (*z).max(ult);
            }
            if ult < chars.len() {
                spans.push(Span::styled(chars[ult..].iter().collect::<String>(), st));
            }
            Line::from(spans)
        })
        .collect();
    f.render_widget(Paragraph::new(lineas), r);
}

fn dibujar_problemas(f: &mut Frame, app: &mut App, r: Rect) {
    let diags: Vec<_> = app.diagnosticos().into_iter().cloned().collect();
    if diags.is_empty() {
        f.render_widget(
            Paragraph::new(" Sin problemas. F6 compila; al guardar corre ripley.")
                .style(Style::default().fg(tema::atenuado())),
            r,
        );
        return;
    }
    app.sel_problema = app.sel_problema.min(diags.len() - 1);
    let alto = r.height as usize;
    let base = app.sel_problema.saturating_sub(alto.saturating_sub(1));
    app.zonas.lista_inferior = Some((r, base));
    let lineas: Vec<Line> = diags
        .iter()
        .enumerate()
        .skip(base)
        .take(alto)
        .map(|(i, d)| {
            // Los del enlazador no tienen archivo ni línea.
            let ubic = match d.archivo.as_deref() {
                Some(a) => format!("{}:{}:{}", app.proyecto.relativa(a), d.linea, d.columna),
                None => "—".to_string(),
            };
            let sugerencia = d.sugerencia.as_deref().filter(|_| d.archivo.is_none());
            let fondo = if i == app.sel_problema {
                tema::fondo_seleccion()
            } else {
                tema::fondo()
            };
            let origen = match (&d.herramienta, d.origen) {
                (Some(h), _) => h.as_str(),
                (None, jonesy_core::Origen::Compilador) => "gcc",
                (None, jonesy_core::Origen::Ripley) => "ripley",
                (None, jonesy_core::Origen::Herramienta) => "herramienta",
                (None, jonesy_core::Origen::Plugin) => "plugin",
            };
            Line::from(vec![
                Span::styled(
                    format!(" {} ", icono_severidad(d.severidad, app.sim.ascii)),
                    Style::default()
                        .fg(tema::color_severidad(d.severidad))
                        .bg(fondo),
                ),
                Span::styled(
                    format!("{ubic} "),
                    Style::default().fg(tema::atenuado()).bg(fondo),
                ),
                // Cascada de errores: el primero se marca, los siguientes se atenúan.
                Span::styled(
                    match app.papel_en_cascada(d) {
                        Some(false) => "▶ empezá por acá: ",
                        _ => "",
                    },
                    Style::default()
                        .fg(tema::acento())
                        .bg(fondo)
                        .add_modifier(Modifier::BOLD),
                ),
                // Los de gcc reconocidos: en español (el original va al final).
                Span::styled(
                    d.resumen.clone().unwrap_or_else(|| d.mensaje.clone()),
                    if app.papel_en_cascada(d) == Some(true) {
                        Style::default().fg(tema::atenuado()).bg(fondo)
                    } else {
                        Style::default().bg(fondo)
                    },
                ),
                Span::styled(
                    if app.papel_en_cascada(d) == Some(true) {
                        " (¿consecuencia del primero?)"
                    } else {
                        ""
                    },
                    Style::default().fg(tema::atenuado()).bg(fondo),
                ),
                Span::styled(
                    sugerencia.map(|t| format!(" — {t}")).unwrap_or_default(),
                    Style::default().fg(tema::nota()).bg(fondo),
                ),
                Span::styled(
                    d.codigo
                        .as_deref()
                        .map(|c| format!(" [{c}]"))
                        .unwrap_or_default(),
                    Style::default().fg(tema::estilo()).bg(fondo),
                ),
                Span::styled(
                    if d.resumen.is_some() && d.origen == jonesy_core::Origen::Compilador {
                        format!(" ({origen} · F1 explica)")
                    } else {
                        format!(" ({origen})")
                    },
                    Style::default().fg(tema::atenuado()).bg(fondo),
                ),
                // El mensaje original al final: si no entra, es lo que se corta.
                Span::styled(
                    if d.resumen.is_some() {
                        format!(" {}", d.mensaje)
                    } else {
                        String::new()
                    },
                    Style::default().fg(tema::atenuado()).bg(fondo),
                ),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lineas), r);
}

fn dibujar_depurador(f: &mut Frame, app: &mut App, r: Rect, foco: bool) -> Option<(u16, u16)> {
    let Some(d) = &mut app.depuracion else {
        return None;
    };
    let fase = d.fase();
    let x = botones_depurador(f, r, fase, app.sim.ascii, &mut app.zonas.botones_depurador);
    if x < r.x + r.width {
        f.render_widget(
            Paragraph::new(linea_estado_depurador(d, fase, &app.sim)),
            Rect::new(x, r.y, r.x + r.width - x, 1),
        );
    }
    let cuerpo = Rect {
        y: r.y + 1,
        height: r.height.saturating_sub(1),
        ..r
    };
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
    let c1 = dibujar_programa(f, d, izq, foco && !d.foco_consola);
    let c2 = dibujar_consola_gdb(f, d, der, foco && d.foco_consola);
    c2.or(c1)
}

/// Barra de botones (RF-4.1). Devuelve la columna donde terminan.
fn botones_depurador(
    f: &mut Frame,
    r: Rect,
    fase: FaseDepuracion,
    sim_ascii: bool,
    zonas: &mut Vec<(Rect, Accion)>,
) -> u16 {
    // Terminado, F5 vuelve a correr (o reinicia si cambió el código).
    let continuar = if fase == FaseDepuracion::Termino {
        ("▶ Correr de nuevo", "> Correr de nuevo")
    } else {
        ("▶ Continuar", "> Continuar")
    };
    let botones: [(&str, &str, Accion); 6] = [
        (continuar.0, continuar.1, Accion::Depurar),
        ("↷ Paso", "Paso", Accion::Paso),
        ("↓ Entrar", "Entrar", Accion::Entrar),
        ("↑ Salir", "Salir", Accion::SalirFuncion),
        ("■ Detener", "Detener", Accion::Detener),
        ("↻ Reiniciar", "Reiniciar", Accion::ReiniciarDepuracion),
    ];
    let mut x = r.x;
    for (u, a_, accion) in botones {
        let t = format!("[{}]", if sim_ascii { a_ } else { u });
        let w = UnicodeWidthStr::width(t.as_str()) as u16;
        if x + w > r.x + r.width {
            break;
        }
        let zona = Rect::new(x, r.y, w, 1);
        f.render_widget(
            Paragraph::new(t).style(
                Style::default()
                    .fg(tema::acento())
                    .add_modifier(Modifier::BOLD),
            ),
            zona,
        );
        zonas.push((zona, accion));
        x += w + 1;
    }
    x
}

/// El estado, con lo que se puede hacer en él; si el código cambió, que hay que reiniciar.
fn linea_estado_depurador(
    d: &Depuracion,
    fase: FaseDepuracion,
    sim: &tema::Simbolos,
) -> Line<'static> {
    use FaseDepuracion as F;
    let (insignia, color, ayuda) = match fase {
        F::Iniciando => ("… INICIANDO", tema::atenuado(), "compilando y lanzando gdb"),
        F::Corriendo => (
            "▶ CORRIENDO",
            tema::ok(),
            "si pide datos, escribilos en «programa» · Shift+F5 lo corta",
        ),
        F::Detenido => (
            "⏸ DETENIDO",
            tema::acento(),
            "F10 paso · F11 entrar · F5 continuar",
        ),
        F::Fallo => (
            "✖ FALLÓ",
            tema::error(),
            "mirá la explicación en la consola · Shift+F5 termina",
        ),
        F::Termino => (
            "■ TERMINÓ",
            tema::atenuado(),
            "F5 lo corre de nuevo · Shift+F5 cierra el depurador",
        ),
    };
    // Lo que se depura ya no es el código del editor: eso va primero, en la insignia.
    let (insignia, color) = if d.codigo_cambiado {
        ("⚠ CÓDIGO CAMBIADO", tema::advertencia())
    } else {
        (insignia, color)
    };
    let mut partes = vec![Span::styled(
        format!(" {insignia} "),
        Style::default()
            .fg(tema::sobre_acento())
            .bg(color)
            .add_modifier(Modifier::BOLD),
    )];
    partes.push(Span::styled(
        format!(" {} ", d.estado),
        Style::default().fg(color),
    ));
    if d.codigo_cambiado {
        partes.push(Span::styled(
            "· ↻ Reiniciar (Ctrl+Shift+F5) recompila y vuelve a empezar",
            Style::default()
                .fg(tema::advertencia())
                .add_modifier(Modifier::BOLD),
        ));
    } else {
        partes.push(Span::styled(
            format!("· {ayuda}"),
            Style::default().fg(tema::atenuado()),
        ));
    }
    Line::from(
        partes
            .into_iter()
            .map(|s| {
                if sim.ascii {
                    Span::styled(
                        s.content
                            .chars()
                            .map(|c| sim.degradar(c))
                            .collect::<String>(),
                        s.style,
                    )
                } else {
                    s
                }
            })
            .collect::<Vec<_>>(),
    )
}

/// La E/S del programa depurado (su propio PTY) en la mitad izquierda.
fn dibujar_programa(
    f: &mut Frame,
    d: &mut Depuracion,
    izq: Rect,
    foco: bool,
) -> Option<(u16, u16)> {
    let bp = bloque(" programa (E/S) ", foco);
    let ip = bp.inner(izq);
    f.render_widget(bp, izq);
    match &mut d.pty {
        Some(pty) => {
            if d.tam_pty != (ip.height, ip.width) && ip.height > 1 && ip.width > 1 {
                pty.redimensionar(ip.height, ip.width);
                d.tam_pty = (ip.height, ip.width);
            }
            pty.tomar_pendiente();
            pty.con_pantalla(|s| crate::vt::dibujar_pantalla(s, ip, f.buffer_mut(), foco))
        }
        None => {
            f.render_widget(
                Paragraph::new("En esta plataforma la E/S del programa aparece en la consola de GDB (a la derecha).")
                    .style(Style::default().fg(tema::atenuado()))
                    .wrap(Wrap { trim: true }),
                ip,
            );
            None
        }
    }
}

/// La consola de GDB y su línea de entrada en la mitad derecha.
fn dibujar_consola_gdb(f: &mut Frame, d: &Depuracion, der: Rect, foco: bool) -> Option<(u16, u16)> {
    let bc = bloque(" consola gdb (Tab alterna) ", foco);
    let ic = bc.inner(der);
    f.render_widget(bc, der);
    let alto = ic.height.saturating_sub(1) as usize;
    let ini = d.consola.len().saturating_sub(alto);
    let lineas: Vec<Line> = d.consola[ini..]
        .iter()
        .map(|l| Line::raw(l.clone()))
        .collect();
    f.render_widget(
        Paragraph::new(lineas),
        Rect {
            height: ic.height.saturating_sub(1),
            ..ic
        },
    );
    let entrada = format!("(gdb) {}", d.entrada);
    let y = ic.y + ic.height.saturating_sub(1);
    f.buffer_mut()
        .set_string(ic.x, y, &entrada, Style::default().fg(tema::acento()));
    foco.then(|| {
        (
            ic.x + (UnicodeWidthStr::width(entrada.as_str()) as u16)
                .min(ic.width.saturating_sub(1)),
            y,
        )
    })
}
