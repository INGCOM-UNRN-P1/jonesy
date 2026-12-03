//! Dibujo del quick-doc: la documentación de la función bajo el cursor.

use super::*;

// ------------------------------------------------------------------ quick-doc

/// Función de `doc/api.json` en el formato del quick-doc.
fn funcion_de_proyecto(f: &jonesy_core::documentacion::FuncionDoc) -> Funcion {
    let tipos = jonesy_core::documentacion::tipos_de_parametros(&f.firma);
    let descripcion = match (f.brief.is_empty(), f.descripcion.is_empty()) {
        (false, false) => format!("{}\n{}", f.brief, f.descripcion),
        (false, true) => f.brief.clone(),
        _ => f.descripcion.clone(),
    };
    Funcion {
        nombre: f.nombre.clone(),
        cabecera: String::new(),
        firma: f.firma.clone(),
        descripcion,
        retorno: f.retorno.clone(),
        parametros: f
            .parametros
            .iter()
            .enumerate()
            .map(|(i, (n, d))| jonesy_doc::Parametro {
                tipo: tipos.get(i).cloned().unwrap_or_default(),
                nombre: n.clone(),
                desc: d.clone(),
            })
            .collect(),
        trampas: vec![],
        reglas: vec![],
    }
}

fn funcion_doc<'a>(app: &'a App, nombre: &str) -> Option<std::borrow::Cow<'a, Funcion>> {
    if let Some(f) = Base::embebida().funcion(nombre) {
        return Some(std::borrow::Cow::Borrowed(f));
    }
    // Documentación del proyecto generada con make doc (corbel).
    if let Some(f) = app.doc.as_ref().and_then(|d| d.funciones.get(nombre)) {
        return Some(std::borrow::Cow::Owned(funcion_de_proyecto(f)));
    }
    app.funciones_usuario
        .as_ref()
        .and_then(|(_, _, v)| v.iter().find(|f| f.nombre == nombre))
        .map(|f| std::borrow::Cow::Owned(f.clone()))
}

/// Título y líneas del quick-doc para lo que está bajo el cursor. `_ancho` no se usa:
/// el párrafo envuelve al dibujar.
pub fn lineas_quickdoc(app: &mut App, _ancho: u16) -> (String, Vec<Line<'static>>) {
    let activo = app.activo;
    let b = &app.buffers[activo].buf;
    if b.lenguaje != Lenguaje::C {
        return (
            " quick-doc ".into(),
            vec![Line::styled(
                "Ayuda de funciones de C: abrí un archivo .c o .h.",
                Style::default().fg(tema::atenuado()),
            )],
        );
    }
    let version = b.version;
    if app
        .funciones_usuario
        .as_ref()
        .is_none_or(|(i, v, _)| *i != activo || *v != version)
    {
        app.funciones_usuario = Some((
            activo,
            version,
            jonesy_doc::funciones_del_codigo(&b.contenido()),
        ));
    }
    let b = &app.buffers[activo].buf;
    // Ventana alrededor del cursor: el lexer no necesita el archivo entero.
    let ini = b.cursor.saturating_sub(4000);
    let fin = (b.cursor + 200).min(b.largo());
    let ventana: Vec<char> = b.texto.slice(ini..fin).chars().collect();
    let ctx = jonesy_doc::contexto(&ventana, b.cursor - ini);
    let (nombre, activo_param) = match &ctx {
        Contexto::Llamada { funcion, parametro } => (funcion.clone(), Some(*parametro)),
        Contexto::Identificador(id) => (id.clone(), None),
        Contexto::Nada => (String::new(), None),
    };
    let atenuado = Style::default().fg(tema::atenuado());
    if nombre.is_empty() {
        return (
            " quick-doc ".into(),
            vec![Line::styled(
                "Posá el cursor sobre una función o escribí «(» para ver su firma.",
                atenuado,
            )],
        );
    }
    if let Some(func) = funcion_doc(app, &nombre) {
        return (
            format!(" {} ", func.nombre),
            lineas_funcion(app, &func, activo_param),
        );
    }
    if let Some(t) = Base::embebida().tipo(&nombre) {
        return (format!(" {} ", t.nombre), lineas_tipo(t, app.sim.ascii));
    }
    (
        " quick-doc ".into(),
        vec![Line::styled(
            format!("Sin documentación para «{nombre}»."),
            atenuado,
        )],
    )
}

/// Firma, cabecera, descripción, retorno, parámetros, trampas y reglas de una función,
/// con el parámetro activo resaltado.
fn lineas_funcion(app: &App, func: &Funcion, activo_param: Option<usize>) -> Vec<Line<'static>> {
    let atenuado = Style::default().fg(tema::atenuado());
    let mut l = vec![firma_resaltada(func, activo_param)];
    if !func.cabecera.is_empty() {
        l.push(Line::styled(
            format!("#include <{}>", func.cabecera.trim_matches(['<', '>'])),
            atenuado,
        ));
    }
    if !func.descripcion.is_empty() {
        l.push(Line::raw(func.descripcion.clone()));
    }
    if !func.retorno.is_empty() {
        l.push(Line::from(vec![
            Span::styled("Retorno: ", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(func.retorno.clone()),
        ]));
    }
    for (i, p) in func.parametros.iter().enumerate() {
        let activo = activo_param.is_some_and(|a| a == i);
        let estilo = if activo {
            Style::default()
                .fg(tema::advertencia())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        l.push(Line::from(vec![
            Span::styled(format!("  {} {}", p.tipo, p.nombre), estilo),
            Span::styled(
                if p.desc.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", p.desc)
                },
                if activo { estilo } else { atenuado },
            ),
        ]));
    }
    for t in &func.trampas {
        l.push(Line::styled(
            format!("{} {t}", if app.sim.ascii { "!" } else { "⚠" }),
            Style::default().fg(tema::advertencia()),
        ));
    }
    if !func.reglas.is_empty() {
        l.push(Line::styled(
            format!("Reglas: {}", func.reglas.join(", ")),
            Style::default().fg(tema::estilo()),
        ));
    }
    lineas_doc_proyecto(app, &func.nombre, &mut l);
    l
}

/// Firma con el parámetro activo resaltado (RF-9.1).
fn firma_resaltada(func: &Funcion, activo_param: Option<usize>) -> Line<'static> {
    let mut firma: Vec<Span<'static>> = vec![];
    let texto = func.firma.clone();
    match (activo_param, texto.find('('), texto.rfind(')')) {
        (Some(p), Some(a), Some(z)) if a < z && !func.parametros.is_empty() => {
            firma.push(Span::styled(
                texto[..=a].to_string(),
                Style::default().fg(tema::acento()),
            ));
            let partes: Vec<&str> = texto[a + 1..z].split(',').collect();
            for (i, parte) in partes.iter().enumerate() {
                let es_activo = i == p.min(partes.len() - 1)
                    && !(texto.contains("...") && p >= partes.len() && i != partes.len() - 1);
                let estilo = if es_activo {
                    Style::default()
                        .fg(tema::advertencia())
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else {
                    Style::default()
                };
                firma.push(Span::styled(parte.to_string(), estilo));
                if i + 1 < partes.len() {
                    firma.push(Span::raw(","));
                }
            }
            firma.push(Span::styled(
                texto[z..].to_string(),
                Style::default().fg(tema::acento()),
            ));
        }
        _ => firma.push(Span::styled(
            texto.clone(),
            Style::default()
                .fg(tema::acento())
                .add_modifier(Modifier::BOLD),
        )),
    }
    Line::from(firma)
}

/// Origen y vigencia de la documentación del proyecto (funciones que no son de la
/// biblioteca estándar): pre y poscondiciones, cabecera y si hay que regenerarla.
fn lineas_doc_proyecto(app: &App, nombre: &str, l: &mut Vec<Line<'static>>) {
    if Base::embebida().funcion(nombre).is_some() {
        return;
    }
    let Some(f) = app.doc.as_ref().and_then(|d| d.funciones.get(nombre)) else {
        return;
    };
    let atenuado = Style::default().fg(tema::atenuado());
    for p in &f.pre {
        l.push(Line::styled(
            format!("Pre: {p}"),
            Style::default().fg(tema::nota()),
        ));
    }
    for p in &f.post {
        l.push(Line::styled(
            format!("Post: {p}"),
            Style::default().fg(tema::nota()),
        ));
    }
    if !f.ver.is_empty() {
        l.push(Line::styled(format!("Ver: {}", f.ver.join(", ")), atenuado));
    }
    if !f.documentada {
        l.push(Line::styled(
            format!("Sin documentar: corbel scaffold {}", f.cabecera),
            Style::default().fg(tema::advertencia()),
        ));
    }
    let archivo = f.cabecera.rsplit('/').next().unwrap_or(&f.cabecera);
    l.push(Line::styled(
        format!("#include \"{archivo}\" · {} · doc/", f.modulo),
        atenuado,
    ));
    if let jonesy_core::documentacion::EstadoDoc::Desactualizada(motivo) = &app.estado_doc {
        l.push(Line::styled(
            format!(
                "{} Puede estar desactualizada ({motivo}): corré make doc",
                if app.sim.ascii { "!" } else { "⚠" }
            ),
            Style::default().fg(tema::advertencia()),
        ));
    }
}

/// Un tipo de la biblioteca estándar: nombre, cabecera, descripción y trampas.
fn lineas_tipo(t: &jonesy_doc::Tipo, ascii: bool) -> Vec<Line<'static>> {
    let atenuado = Style::default().fg(tema::atenuado());
    let mut l = vec![
        Line::styled(
            t.nombre.clone(),
            Style::default()
                .fg(tema::acento())
                .add_modifier(Modifier::BOLD),
        ),
        Line::styled(
            format!("#include <{}>", t.cabecera.trim_matches(['<', '>'])),
            atenuado,
        ),
        Line::raw(t.descripcion.clone()),
    ];
    for tr in &t.trampas {
        l.push(Line::styled(
            format!("{} {tr}", if ascii { "!" } else { "⚠" }),
            Style::default().fg(tema::advertencia()),
        ));
    }
    l
}

pub(super) fn dibujar_quickdoc(f: &mut Frame, app: &mut App, r: Rect) {
    let interior_w = r.width.saturating_sub(2);
    let (titulo, lineas) = lineas_quickdoc(app, interior_w);
    let b = bloque_app(app, titulo, app.foco == Foco::Doc);
    let interior = b.inner(r);
    f.render_widget(b, r);
    f.render_widget(Paragraph::new(lineas).wrap(Wrap { trim: false }), interior);
}
