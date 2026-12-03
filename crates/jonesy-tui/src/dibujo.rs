//! Dibujo de la interfaz completa a partir del estado de [`App`].

use std::path::Path;

use jonesy_core::{Lenguaje, Severidad};
use jonesy_doc::{Base, Contexto, Funcion};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::accion::{self, Accion};
use crate::app::{
    columnas_visuales, mismo_archivo, App, Foco, Lateral, Modal, Nivel, PanelCerrable, Pestana,
    ZonaEditor,
};
use crate::layout::{self, Modo, Vista};
use crate::markdown;
use crate::paleta;
use crate::resaltado;
use crate::tema::{self, estilo_clase};

mod diff;
mod editor;
mod estado;
mod hex;
mod inferior;
mod lateral;
mod modales;
mod navegador;
mod quickdoc;
use diff::dibujar_diff;
use editor::{dibujar_area_editor, dibujar_consigna};
use estado::dibujar_estado;
use hex::dibujar_hex;
use inferior::{dibujar_inferior, icono_severidad};
use lateral::dibujar_lateral;
use modales::dibujar_modal;
use navegador::dibujar_navegador;
use quickdoc::dibujar_quickdoc;
pub use quickdoc::lineas_quickdoc;

/// Lo que ocupa el botón [×] de un panel, y el ancho desde el que lo lleva.
const ANCHO_CIERRE: u16 = 3;
const ANCHO_MINIMO_CON_CIERRE: u16 = 12;

pub fn dibujar(f: &mut Frame, app: &mut App) {
    let area = f.area();
    // Fondo y texto del tema en toda la pantalla (Reset en los temas que usan los de la
    // terminal).
    f.render_widget(
        Block::default().style(Style::default().bg(tema::fondo()).fg(tema::texto())),
        area,
    );
    app.tam = (area.width, area.height);
    app.zonas = Default::default();
    let modo = app.modo();
    let pedido = layout::Pedido {
        area,
        hay_consigna: app.consigna.is_some() && (app.consigna_visible || modo == Modo::Compacto),
        quickdoc_visible: app.quickdoc_visible,
        quickdoc_posicion: app.quickdoc_posicion,
        panel_inferior: app.panel_inferior,
        vista: app.vista,
        lateral: app.lateral.is_some(),
        lateral_minimo: if app.lateral == Some(Lateral::CatScan) {
            45
        } else {
            0
        },
        izquierdo: app.navegador.is_some(),
        tam: app.paneles,
    };
    app.areas = layout::calcular(&pedido);
    // Panel maximizado (Alt+Z): el que tiene el foco, en todo el cuerpo.
    if app.maximizado {
        let cual = match app.foco {
            Foco::Consigna => layout::Maximo::Consigna,
            Foco::Inferior => layout::Maximo::Inferior,
            Foco::Lateral => layout::Maximo::Lateral,
            Foco::Navegador => layout::Maximo::Izquierdo,
            _ => layout::Maximo::Editor,
        };
        if let Some(m) = layout::maximizar(&app.areas, cual) {
            app.areas = m;
        }
    }
    let a = app.areas.clone();
    let mut cursor: Option<(u16, u16)> = None;

    dibujar_menu(f, app, a.menu);
    if let Some(r) = a.izquierdo {
        dibujar_navegador(f, app, r);
    }
    if let Some(r) = a.consigna {
        dibujar_consigna(f, app, r);
    }
    if let Some(r) = a.editor {
        cursor = dibujar_area_editor(f, app, r);
    }
    if let Some(r) = a.inferior {
        if let Some(c) = dibujar_inferior(f, app, r) {
            cursor = Some(c);
        }
    }
    if let Some(r) = a.lateral {
        dibujar_lateral(f, app, r);
    }
    if let Some(r) = a.quickdoc {
        if a.quickdoc_flotante {
            limpiar(f, r);
        }
        dibujar_quickdoc(f, app, r);
    }
    dibujar_cierres(f, app, &a);
    dibujar_estado(f, app, a.estado);
    if app.modal.is_some() {
        cursor = dibujar_modal(f, app, area);
    }
    if let Some((x, y)) = cursor {
        f.set_cursor_position(Position { x, y });
    }
}

fn choca<T>(pestanas: &[(Rect, T)], zona: Rect) -> bool {
    pestanas.iter().any(|(r, _)| r.intersects(zona))
}

/// El botón [×] de cada panel, sobre su borde superior. Va después de dibujarlos a todos: una sola
/// función en lugar de una por panel, y el quick-doc flotante tapa a los que tiene debajo.
fn dibujar_cierres(f: &mut Frame, app: &mut App, a: &layout::Areas) {
    let preview = app.zonas.preview.map(|i| Rect {
        x: i.x.saturating_sub(1),
        y: i.y.saturating_sub(1),
        width: i.width + 2,
        height: i.height + 2,
    });
    let flotante = a.quickdoc.filter(|_| a.quickdoc_flotante);
    let paneles = [
        (a.quickdoc, PanelCerrable::QuickDoc, Foco::Doc),
        (a.izquierdo, PanelCerrable::Navegador, Foco::Navegador),
        (a.consigna, PanelCerrable::Consigna, Foco::Consigna),
        (a.inferior, PanelCerrable::Inferior, Foco::Inferior),
        (a.lateral, PanelCerrable::Lateral, Foco::Lateral),
        (preview, PanelCerrable::Preview, Foco::Preview),
    ];
    let texto = if app.sim.ascii { "[x]" } else { "[×]" };
    for (area, panel, foco) in paneles {
        let Some(r) = area.filter(|r| r.width >= ANCHO_MINIMO_CON_CIERRE && r.height >= 2) else {
            continue;
        };
        let x = r.x + r.width - ANCHO_CIERRE - 1;
        let mut zona = Rect::new(x, r.y, ANCHO_CIERRE, 1);
        // Las pestañas no ceden su lugar. La barra izquierda tiene borde inferior: con el ancho por
        // omisión sus tres pestañas llenan la fila. El panel inferior, si no entra, queda sin botón.
        if panel == PanelCerrable::Navegador && choca(&app.zonas.pestanas_nav, zona) {
            zona.y = r.y + r.height - 1;
        }
        if panel == PanelCerrable::Inferior && choca(&app.zonas.pestanas_inferior, zona) {
            continue;
        }
        if panel != PanelCerrable::QuickDoc && flotante.is_some_and(|q| q.intersects(zona)) {
            continue;
        }
        let color = if app.foco == foco {
            tema::error()
        } else {
            tema::atenuado()
        };
        f.render_widget(
            Paragraph::new(texto).style(Style::default().fg(color).add_modifier(Modifier::BOLD)),
            zona,
        );
        app.zonas.cierres_paneles.push((zona, panel));
    }
}

fn bloque<'a>(titulo: impl Into<Line<'a>>, foco: bool) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(if foco {
            tema::acento()
        } else {
            tema::atenuado()
        }))
        .title(titulo)
}

fn bloque_app<'a>(app: &App, titulo: impl Into<Line<'a>>, foco: bool) -> Block<'a> {
    let b = bloque(titulo, foco);
    if app.sim.ascii {
        b.border_set(ratatui::symbols::border::Set {
            top_left: "+",
            top_right: "+",
            bottom_left: "+",
            bottom_right: "+",
            vertical_left: "|",
            vertical_right: "|",
            horizontal_top: "-",
            horizontal_bottom: "-",
        })
    } else {
        b
    }
}

// ------------------------------------------------------------------ barra de menú

fn dibujar_menu(f: &mut Frame, app: &mut App, r: Rect) {
    let fondo = Style::default()
        .bg(tema::fondo_barra())
        .fg(tema::texto_barra());
    f.render_widget(Block::default().style(fondo), r);
    // Sólo los nombres: no hace falta armar las entradas del proyecto.
    let menus = accion::menus(app.examen.is_some());
    let abierto = match app.modal {
        Some(Modal::Menu { indice, .. }) => Some(indice),
        _ => None,
    };
    let mut x = r.x + 1;
    for (i, m) in menus.iter().enumerate() {
        let nombre = m.nombre;
        let w = nombre.chars().count() as u16 + 2;
        if x + w > r.x + r.width {
            break;
        }
        let estilo = if abierto == Some(i) {
            Style::default()
                .bg(tema::fondo_menu_sel())
                .fg(tema::sobre_acento())
        } else {
            fondo
        };
        let zona = Rect::new(x, r.y, w, 1);
        // La letra mnemónica subrayada (Alt+letra, o F10 y la letra).
        let mut partes = vec![Span::styled(" ", estilo)];
        let mut marcada = false;
        for c in nombre.chars() {
            let st = if !marcada && c.to_lowercase().next() == Some(m.tecla) {
                marcada = true;
                // Subrayada; en los temas que la colorean (turbo: roja), también.
                let st = estilo.add_modifier(Modifier::UNDERLINED);
                if tema::tecla_menu() != Color::Reset && abierto != Some(i) {
                    st.fg(tema::tecla_menu())
                } else {
                    st
                }
            } else {
                estilo
            };
            partes.push(Span::styled(c.to_string(), st));
        }
        partes.push(Span::styled(" ", estilo));
        f.render_widget(Paragraph::new(Line::from(partes)), zona);
        app.zonas.menu.push((zona, i));
        x += w;
    }
    // Derecha: cronómetro y entrega en examen, o el nombre del proyecto.
    let mut derecha: Vec<Span> = vec![];
    let mut boton: Option<(String, Accion)> = None;
    if let Some(e) = &app.examen {
        if e.estado.entregado {
            derecha.push(Span::styled(
                " ENTREGADO ",
                Style::default()
                    .bg(tema::ok())
                    .fg(tema::sobre_acento())
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            if e.estado.pausado_desde.is_some() {
                derecha.push(Span::styled(
                    " EN PAUSA ",
                    Style::default()
                        .bg(tema::advertencia())
                        .fg(tema::sobre_acento())
                        .add_modifier(Modifier::BOLD),
                ));
            }
            if let Some(s) = e.estado.restante_s(jonesy_core::ahora_unix()) {
                let (h, m, seg) = (s.max(0) / 3600, (s.max(0) % 3600) / 60, s.max(0) % 60);
                let color = if s <= 300 {
                    tema::error()
                } else if s <= 900 {
                    tema::advertencia()
                } else {
                    tema::ok()
                };
                derecha.push(Span::styled(
                    format!(" {} {h}:{m:02}:{seg:02} ", app.sim.reloj),
                    fondo.fg(color).add_modifier(Modifier::BOLD),
                ));
            }
            // Cuándo se guardó por última vez (el examen se guarda solo).
            let hace = e.ultimo_autoguardado.elapsed().as_secs();
            derecha.push(Span::styled(
                if hace < 60 {
                    format!("guardado hace {hace} s ")
                } else {
                    format!("guardado hace {} min ", hace / 60)
                },
                fondo.fg(tema::atenuado_barra()),
            ));
            boton = Some((
                if e.entregando {
                    "[ Entregando… ]".into()
                } else {
                    "[ Entregar Examen ]".into()
                },
                Accion::Entregar,
            ));
        }
    } else if let Some(s) = &app.simulacro {
        let resta = s.duracion.saturating_sub(s.inicio.elapsed()).as_secs();
        let (h, m, seg) = (resta / 3600, (resta % 3600) / 60, resta % 60);
        let color = if resta <= 300 {
            tema::error()
        } else if resta <= 900 {
            tema::advertencia()
        } else {
            tema::ok()
        };
        derecha.push(Span::styled(
            format!(" SIMULACRO {} {h}:{m:02}:{seg:02} ", app.sim.reloj),
            fondo.fg(color).add_modifier(Modifier::BOLD),
        ));
        boton = Some(("[ Terminar simulacro ]".into(), Accion::TerminarSimulacro));
    } else {
        let nombre = app
            .proyecto
            .raiz
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        derecha.push(Span::styled(
            format!(" jonesy · {nombre} "),
            fondo.fg(tema::atenuado()),
        ));
    }
    let ancho_boton = boton
        .as_ref()
        .map(|(t, _)| t.chars().count() as u16 + 1)
        .unwrap_or(0);
    let ancho_der: u16 = derecha.iter().map(|s| s.width() as u16).sum::<u16>() + ancho_boton;
    if ancho_der < r.width.saturating_sub(x - r.x) {
        let zona = Rect::new(r.x + r.width - ancho_der, r.y, ancho_der - ancho_boton, 1);
        f.render_widget(Paragraph::new(Line::from(derecha)).style(fondo), zona);
        if let Some((t, a)) = boton {
            let zb = Rect::new(r.x + r.width - ancho_boton, r.y, ancho_boton - 1, 1);
            f.render_widget(
                Paragraph::new(t).style(
                    Style::default()
                        .bg(tema::advertencia())
                        .fg(tema::sobre_acento())
                        .add_modifier(Modifier::BOLD),
                ),
                zb,
            );
            app.zonas.botones.push((zb, a));
        }
    }
}

// ------------------------------------------------------------------ barra izquierda

/// Reparte atajos («n nuevo», «F2 renombrar»…) en líneas de `ancho` columnas, separados
/// por « · », sin cortar ninguno a la mitad.
pub fn pie_atajos(atajos: &[&str], ancho: usize) -> Vec<String> {
    let mut lineas: Vec<String> = vec![];
    let mut actual = String::new();
    for a in atajos {
        let largo = UnicodeWidthStr::width(actual.as_str());
        if !actual.is_empty() && largo + 3 + UnicodeWidthStr::width(*a) > ancho {
            lineas.push(std::mem::take(&mut actual));
        }
        if !actual.is_empty() {
            actual.push_str(" · ");
        }
        actual.push_str(a);
    }
    if !actual.is_empty() {
        lineas.push(actual);
    }
    lineas
}

/// Envuelve un texto por palabras en líneas de `ancho` columnas.
fn envolver(texto: &str, ancho: usize) -> Vec<String> {
    let mut lineas: Vec<String> = vec![];
    let mut actual = String::new();
    for p in texto.split_whitespace() {
        if !actual.is_empty()
            && UnicodeWidthStr::width(actual.as_str()) + 1 + UnicodeWidthStr::width(p) > ancho
        {
            lineas.push(std::mem::take(&mut actual));
        }
        if !actual.is_empty() {
            actual.push(' ');
        }
        actual.push_str(p);
    }
    if !actual.is_empty() {
        lineas.push(actual);
    }
    lineas
}

// ------------------------------------------------------------------ modales

/// Borra un área (para un modal o un panel flotante) y la pinta con el fondo del tema.
fn limpiar(f: &mut Frame, r: Rect) {
    f.render_widget(Clear, r);
    f.render_widget(
        Block::default().style(Style::default().bg(tema::fondo()).fg(tema::texto())),
        r,
    );
}

fn centrado(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 3,
        w,
        h,
    )
}

fn lista_modal(
    f: &mut Frame,
    app: &mut App,
    area: Rect,
    titulo: &str,
    filtro: &str,
    items: &[(String, String)],
    sel: usize,
) -> Option<(u16, u16)> {
    let r = centrado(area, 70, 18);
    limpiar(f, r);
    let b = bloque(titulo.to_string(), true);
    let i = b.inner(r);
    f.render_widget(b, r);
    let entrada = format!("> {filtro}");
    f.buffer_mut()
        .set_string(i.x, i.y, &entrada, Style::default().fg(tema::acento()));
    let lista = Rect {
        y: i.y + 1,
        height: i.height.saturating_sub(1),
        ..i
    };
    let alto = lista.height as usize;
    let sel = sel.min(items.len().saturating_sub(1));
    let base = sel.saturating_sub(alto.saturating_sub(1));
    app.zonas.modal_items = Some((lista, base));
    for (n, (t, atajo)) in items.iter().enumerate().skip(base).take(alto) {
        let fila = Rect::new(lista.x, lista.y + (n - base) as u16, lista.width, 1);
        let estilo = if n == sel {
            Style::default()
                .bg(tema::fondo_seleccion())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        let relleno = (lista.width as usize)
            .saturating_sub(UnicodeWidthStr::width(t.as_str()) + atajo.chars().count() + 2);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!(" {t}{}", " ".repeat(relleno)), estilo),
                Span::styled(format!("{atajo} "), estilo.fg(tema::atenuado())),
            ])),
            fila,
        );
    }
    Some((
        i.x + (UnicodeWidthStr::width(entrada.as_str()) as u16).min(i.width.saturating_sub(1)),
        i.y,
    ))
}
