//! Dibujo de la barra izquierda: archivos, proyecto y esquema.

use jonesy_core::estructura::TipoModulo;

use super::*;
use crate::navegador::{FilaProyecto, PestanaNav};

pub(super) fn dibujar_navegador(f: &mut Frame, app: &mut App, r: Rect) {
    let foco = app.foco == Foco::Navegador && app.modal.is_none();
    let b = bloque_app(app, "", foco);
    let i = b.inner(r);
    f.render_widget(b, r);
    if i.height < 3 {
        return;
    }
    // Pestañas sobre el borde superior.
    let mut x = r.x + 1;
    for p in [
        PestanaNav::Archivos,
        PestanaNav::Proyecto,
        PestanaNav::Esquema,
    ] {
        let t = match p {
            PestanaNav::Archivos => " Archivos ",
            PestanaNav::Proyecto => " Proyecto ",
            PestanaNav::Esquema => " Esquema ",
        };
        let w = t.chars().count() as u16;
        if x + w > r.x + r.width {
            break;
        }
        let estilo = if app.navegador == Some(p) {
            Style::default()
                .fg(if foco {
                    tema::sobre_acento()
                } else {
                    tema::fuerte()
                })
                .bg(if foco {
                    tema::acento()
                } else {
                    tema::fondo_seleccion()
                })
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(tema::atenuado())
        };
        let zona = Rect::new(x, r.y, w, 1);
        f.render_widget(Paragraph::new(t).style(estilo), zona);
        app.zonas.pestanas_nav.push((zona, p));
        x += w + 1;
    }
    match app.navegador {
        Some(PestanaNav::Archivos) => dibujar_archivos(f, app, i, foco),
        Some(PestanaNav::Proyecto) => dibujar_proyecto(f, app, i, foco),
        Some(PestanaNav::Esquema) => dibujar_esquema(f, app, i, foco),
        None => {}
    }
}

/// Los íconos de carpeta plegada y desplegada.
fn iconos_plegado(ascii: bool) -> (&'static str, &'static str) {
    if ascii {
        ("+", "-")
    } else {
        ("▸", "▾")
    }
}

/// Pestaña Archivos: el árbol del proyecto con las marcas de git.
fn dibujar_archivos(f: &mut Frame, app: &mut App, i: Rect, foco: bool) {
    let (pleg, despl) = iconos_plegado(app.sim.ascii);
    if app.explorador.filas.is_empty() {
        app.explorador.reconstruir(&app.proyecto.raiz);
    }
    // Los atajos al pie, en tantas líneas como hagan falta (la barra es angosta).
    let atajos = pie_atajos(
        &[
            "n nuevo",
            "m carpeta",
            "F2 renombrar",
            "Supr borrar",
            "r relee",
            "? atajos",
        ],
        i.width as usize,
    );
    let pie = (atajos.len() as u16).min(i.height / 2);
    let lista = Rect {
        height: i.height.saturating_sub(pie),
        ..i
    };
    let alto = lista.height as usize;
    let e = &app.explorador;
    let base = e.sel.saturating_sub(alto.saturating_sub(1));
    app.zonas.lista_nav = Some((lista, base));
    let marcas = crate::navegador::marcas_git(
        app.git_estado.as_ref(),
        app.repo
            .as_ref()
            .map(|r| r.dir.as_path())
            .unwrap_or(&app.proyecto.raiz),
    );
    let activo = app.buf().buf.ruta.clone();
    let lineas: Vec<Line> = e
        .filas
        .iter()
        .enumerate()
        .skip(base)
        .take(alto)
        .map(|(n, fila)| {
            let sel = n == e.sel;
            let fondo = if sel && foco {
                tema::fondo_seleccion()
            } else {
                tema::fondo()
            };
            let icono = if fila.es_dir {
                if e.expandidos.contains(&fila.ruta) {
                    despl
                } else {
                    pleg
                }
            } else {
                " "
            };
            let es_activo = activo.as_deref() == Some(fila.ruta.as_path());
            let mut estilo = Style::default().bg(fondo);
            if fila.es_dir {
                estilo = estilo.fg(tema::acento());
            }
            if es_activo {
                estilo = estilo.add_modifier(Modifier::BOLD).fg(tema::fuerte());
            }
            let marca = marcas.get(&fila.ruta).copied();
            let color_marca = match marca {
                Some('?') => tema::ok(),
                Some('M') | Some('•') => tema::advertencia(),
                Some('D') | Some('!') => tema::error(),
                _ => tema::nota(),
            };
            let nombre = format!(
                "{}{} {}{}",
                "  ".repeat(fila.nivel),
                icono,
                fila.nombre,
                if fila.es_dir { "/" } else { "" }
            );
            let ancho = lista.width as usize;
            let nombre: String = nombre.chars().take(ancho.saturating_sub(2)).collect();
            let relleno = ancho.saturating_sub(UnicodeWidthStr::width(nombre.as_str()) + 2);
            Line::from(vec![
                Span::styled(nombre, estilo),
                Span::styled(" ".repeat(relleno), Style::default().bg(fondo)),
                Span::styled(
                    marca
                        .map(|c| format!("{c} "))
                        .unwrap_or_else(|| "  ".into()),
                    Style::default().fg(color_marca).bg(fondo),
                ),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lineas), lista);
    f.render_widget(
        Paragraph::new(
            atajos
                .into_iter()
                .map(|l| Line::styled(l, Style::default().fg(tema::atenuado())))
                .collect::<Vec<_>>(),
        ),
        Rect {
            y: lista.y + lista.height,
            height: pie,
            ..i
        },
    );
}

/// Pestaña Proyecto: módulos de make, sus objetivos y los comandos de tp.sh.
fn dibujar_proyecto(f: &mut Frame, app: &mut App, i: Rect, foco: bool) {
    let ascii = app.sim.ascii;
    let (pleg, despl) = iconos_plegado(ascii);
    let est = app.proyecto.estructura.clone();
    if est.vacia() {
        f.render_widget(
            Paragraph::new("No encontré Makefiles ni tp.sh en el proyecto. F6 compila el archivo activo con gcc.")
                .style(Style::default().fg(tema::atenuado()))
                .wrap(Wrap { trim: true }),
            i,
        );
        return;
    }
    let filas = app.vista_proyecto.filas(&est);
    let v = &mut app.vista_proyecto;
    v.sel = v.sel.min(filas.len().saturating_sub(1));
    // Pie con la descripción completa de la fila elegida.
    let descripcion = match filas.get(v.sel) {
        Some(FilaProyecto::Objetivo(m, o)) => {
            let md = &est.modulos[*m];
            format!(
                "{} — {}",
                md.comando(&md.objetivos[*o].nombre),
                md.objetivos[*o].descripcion
            )
        }
        Some(FilaProyecto::Modulo(m)) => {
            let md = &est.modulos[*m];
            let mut d = if md.rel.is_empty() {
                "Makefile de la raíz".to_string()
            } else {
                md.rel.clone()
            };
            if let Some(p) = &md.programa {
                d.push_str(&format!(" · programa: {p}"));
            }
            if !md.dependencias.is_empty() {
                d.push_str(&format!(" · usa: {}", md.dependencias.join(", ")));
            }
            if let Some(r) = &md.repositorio {
                d.push_str(&format!(" · {r}"));
            }
            d
        }
        Some(FilaProyecto::ComandoTp(c)) => format!(
            "./tp.sh {} — {}",
            est.tp_sh[*c].uso, est.tp_sh[*c].descripcion
        ),
        Some(FilaProyecto::TpSh) => "Gestor del TP: bibliotecas y ejercicios".into(),
        _ => String::new(),
    };
    // Pie: la descripción completa de la fila y los atajos, sin cortar (hasta la
    // mitad del alto).
    let ancho_pie = i.width as usize;
    let mut texto_pie: Vec<Line> = envolver(&descripcion, ancho_pie)
        .into_iter()
        .map(|l| Line::styled(l, Style::default().fg(tema::nota())))
        .collect();
    texto_pie.extend(
        pie_atajos(&["Enter corre", "→← despliega", "r relee"], ancho_pie)
            .into_iter()
            .map(|l| Line::styled(l, Style::default().fg(tema::atenuado()))),
    );
    let pie = (texto_pie.len() as u16).min(i.height / 2);
    let lista = Rect {
        height: i.height - pie,
        ..i
    };
    let alto = lista.height as usize;
    let base = v.sel.saturating_sub(alto.saturating_sub(1));
    app.zonas.lista_nav = Some((lista, base));
    let v = &app.vista_proyecto;
    let ancho = lista.width as usize;
    let lineas: Vec<Line> = filas
        .iter()
        .enumerate()
        .skip(base)
        .take(alto)
        .map(|(n, fila)| {
            let fondo = if n == v.sel && foco {
                tema::fondo_seleccion()
            } else {
                tema::fondo()
            };
            let st = Style::default().bg(fondo);
            let spans: Vec<Span> = match fila {
                FilaProyecto::Grupo(t) => vec![Span::styled(
                    t.titulo().to_uppercase(),
                    st.fg(tema::atenuado()).add_modifier(Modifier::BOLD),
                )],
                FilaProyecto::Modulo(m) => {
                    let md = &est.modulos[*m];
                    let icono = if v.desplegados.contains(&md.rel) {
                        despl
                    } else {
                        pleg
                    };
                    let nombre = if md.tipo == TipoModulo::Raiz {
                        "Makefile".to_string()
                    } else {
                        md.nombre.clone()
                    };
                    let extra = md
                        .version
                        .as_ref()
                        .map(|v| format!(" {v}"))
                        .unwrap_or_default();
                    vec![
                        Span::styled(
                            format!("{icono} {nombre}"),
                            st.fg(tema::acento()).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(extra, st.fg(tema::atenuado())),
                    ]
                }
                FilaProyecto::Objetivo(m, o) => {
                    let obj = &est.modulos[*m].objetivos[*o];
                    vec![
                        Span::styled(
                            format!("   {} ", if ascii { ">" } else { "▶" }),
                            st.fg(tema::ok()),
                        ),
                        Span::styled(
                            format!("{:<9}", obj.nombre),
                            st.add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(obj.descripcion.clone(), st.fg(tema::atenuado())),
                    ]
                }
                FilaProyecto::TpSh => {
                    let icono = if v.tp_desplegado { despl } else { pleg };
                    vec![Span::styled(
                        format!("{icono} tp.sh"),
                        st.fg(tema::estilo()).add_modifier(Modifier::BOLD),
                    )]
                }
                FilaProyecto::ComandoTp(c) => {
                    let cmd = &est.tp_sh[*c];
                    vec![
                        Span::styled(
                            format!("   {} ", if ascii { ">" } else { "▶" }),
                            st.fg(tema::estilo()),
                        ),
                        Span::styled(cmd.uso.clone(), st),
                    ]
                }
            };
            // Recorta al ancho y rellena el fondo de la selección.
            let mut usado = 0;
            let mut recortados = vec![];
            for sp in spans {
                let resto = ancho.saturating_sub(usado);
                if resto == 0 {
                    break;
                }
                let t: String = sp.content.chars().take(resto).collect();
                usado += UnicodeWidthStr::width(t.as_str());
                recortados.push(Span::styled(t, sp.style));
            }
            recortados.push(Span::styled(" ".repeat(ancho.saturating_sub(usado)), st));
            Line::from(recortados)
        })
        .collect();
    f.render_widget(Paragraph::new(lineas), lista);
    let zona_pie = Rect {
        y: lista.y + lista.height,
        height: pie,
        ..i
    };
    f.render_widget(Paragraph::new(texto_pie), zona_pie);
}

/// Pestaña Esquema: funciones, tipos y macros del archivo activo.
fn dibujar_esquema(f: &mut Frame, app: &mut App, i: Rect, foco: bool) {
    let ascii = app.sim.ascii;
    let simbolos = app.simbolos_activos();
    let atajos = pie_atajos(&["Enter va", "↑↓ elegir", "Alt+S cierra"], i.width as usize);
    let pie = (atajos.len() as u16).min(i.height / 2);
    let lista = Rect {
        height: i.height.saturating_sub(pie),
        ..i
    };
    if simbolos.is_empty() {
        let texto = if app.buf().buf.lenguaje == jonesy_core::buffer::Lenguaje::C {
            "Este archivo no tiene funciones ni tipos todavía."
        } else {
            "El esquema es para archivos .c y .h."
        };
        f.render_widget(
            Paragraph::new(texto)
                .style(Style::default().fg(tema::atenuado()))
                .wrap(Wrap { trim: true }),
            lista,
        );
    } else {
        app.esquema_sel = app.esquema_sel.min(simbolos.len() - 1);
        let alto = lista.height as usize;
        let base = app.esquema_sel.saturating_sub(alto.saturating_sub(1));
        app.zonas.lista_nav = Some((lista, base));
        let cursor = app.buf().buf.linea_columna().0;
        let actual = simbolos.iter().rposition(|x| x.linea <= cursor);
        let ancho = lista.width as usize;
        let lineas: Vec<Line> = simbolos
            .iter()
            .enumerate()
            .skip(base)
            .take(alto)
            .map(|(n, x)| {
                let fondo = if n == app.esquema_sel && foco {
                    tema::fondo_seleccion()
                } else {
                    tema::fondo()
                };
                let color = match x.tipo {
                    jonesy_core::simbolos::Tipo::Funcion => tema::acento(),
                    jonesy_core::simbolos::Tipo::Prototipo => tema::atenuado(),
                    jonesy_core::simbolos::Tipo::Macro => tema::error(),
                    _ => tema::advertencia(),
                };
                let icono = if ascii {
                    match x.tipo {
                        jonesy_core::simbolos::Tipo::Funcion => "f",
                        jonesy_core::simbolos::Tipo::Prototipo => ".",
                        t => t.icono(),
                    }
                } else {
                    x.tipo.icono()
                };
                let mut nombre = x.nombre.clone();
                let num = format!("{}", x.linea + 1);
                let max = ancho.saturating_sub(num.len() + 4);
                if nombre.chars().count() > max {
                    nombre = nombre
                        .chars()
                        .take(max.saturating_sub(1))
                        .collect::<String>()
                        + "…";
                }
                let relleno = ancho.saturating_sub(nombre.chars().count() + num.len() + 3);
                let mut st = Style::default().bg(fondo);
                if Some(n) == actual {
                    st = st.add_modifier(Modifier::BOLD);
                }
                Line::from(vec![
                    Span::styled(format!(" {icono} "), st.fg(color)),
                    Span::styled(nombre, st),
                    Span::styled(" ".repeat(relleno), st),
                    Span::styled(num, st.fg(tema::atenuado())),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lineas), lista);
    }
    f.render_widget(
        Paragraph::new(
            atajos
                .into_iter()
                .map(|l| Line::styled(l, Style::default().fg(tema::atenuado())))
                .collect::<Vec<_>>(),
        ),
        Rect {
            y: lista.y + lista.height,
            height: pie,
            ..i
        },
    );
}
