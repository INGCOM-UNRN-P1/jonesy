//! Funciones auxiliares sin estado: columnas, tabs, anclas, rutas y paneles (N-JONESY-02).

use super::*;

pub fn mismo_archivo(a: &Path, b: &Path) -> bool {
    a == b
        || a.canonicalize()
            .ok()
            .zip(b.canonicalize().ok())
            .is_some_and(|(x, y)| x == y)
}

pub const ANCHO_TAB: usize = 4;

/// Columna visual de cada carácter (tabs a múltiplos de 4, anchos dobles).
pub fn columnas_visuales(chars: &[char]) -> Vec<usize> {
    let mut v = Vec::with_capacity(chars.len() + 1);
    let mut col = 0;
    for &c in chars {
        v.push(col);
        col += ancho_char(c, col);
    }
    v.push(col);
    v
}

pub fn ancho_char(c: char, col: usize) -> usize {
    if c == '\t' {
        ANCHO_TAB - col % ANCHO_TAB
    } else {
        unicode_width::UnicodeWidthChar::width(c)
            .unwrap_or(0)
            .max(1)
    }
}

/// Índice de carácter para una columna visual.
pub fn columna_de_visual(chars: &[char], objetivo: usize) -> usize {
    let cols = columnas_visuales(chars);
    for i in 0..chars.len() {
        if cols[i + 1] > objetivo {
            return if objetivo - cols[i] > (cols[i + 1] - cols[i]) / 2 {
                i + 1
            } else {
                i
            };
        }
    }
    chars.len()
}

/// La explicación de F1 para un hallazgo traducido (daedalus, tetsuo): título, lo que dijo
/// el compilador o el programa, el porqué, qué hacer y el apunte.
pub fn markdown_traduccion(t: &Diagnostico, original: &str) -> String {
    let mut s = format!("# {}\n\n", t.mensaje);
    let original = original.trim();
    if !original.is_empty() && original != t.mensaje {
        s.push_str(&format!("> `{original}`\n\n"));
    }
    if let Some(e) = &t.explicacion {
        s.push_str(e.trim());
        s.push('\n');
    }
    if let Some(q) = &t.sugerencia {
        s.push_str(&format!("\n**Qué hacer:** {}\n", q.trim()));
    }
    if let Some(e) = &t.enlace {
        s.push_str(&format!("\n**Apunte:** {e}\n"));
    }
    if let Some(h) = &t.herramienta {
        s.push_str(&format!("\n_Explicación de {h}._\n"));
    }
    s
}

pub(super) fn centrar(b: &mut Buffer, margen: usize) {
    let (l, _) = b.linea_columna();
    if l < b.desplazamiento || l >= b.desplazamiento + margen * 2 {
        b.desplazamiento = l.saturating_sub(margen);
    }
}

pub(super) fn desindentar(b: &mut Buffer) -> Option<Delta> {
    let (l, _) = b.linea_columna();
    let inicio = b.linea_columna_a_pos(l, 0);
    let linea = b.linea_texto(l);
    let n = linea.chars().take(4).take_while(|c| *c == ' ').count();
    if n == 0 {
        return None;
    }
    let cursor = b.cursor;
    b.mover_a(inicio, false);
    b.mover_a(inicio + n, true);
    let d = b.insertar("");
    let nuevo = cursor.saturating_sub(n).max(inicio);
    b.mover_a(nuevo, false);
    d
}

/// Filas de Configuración del entorno → Apariencia → Tamaños de paneles: (título, unidad).
pub const CAMPOS_PANELES: [(&str, &str); 6] = [
    ("Barra izquierda (archivos y proyecto)", "columnas"),
    ("Consigna", "% (0 = según el modo)"),
    ("quick-doc a la derecha", "%"),
    ("quick-doc en el dock inferior", "filas"),
    ("Panel lateral derecho (git, reglas, variables)", "%"),
    ("Panel inferior (problemas, terminal, depurador)", "filas"),
];

/// Valor actual de la fila `i` de [`CAMPOS_PANELES`].
pub fn valor_panel(t: &TamPaneles, i: usize) -> u16 {
    [
        t.izquierdo,
        t.consigna,
        t.quickdoc,
        t.dock,
        t.lateral,
        t.inferior,
    ][i]
}

/// Suma `delta` pasos a la fila `i` (columnas y filas de a 1, porcentajes de a 5).
pub fn ajustar_panel(t: &mut TamPaneles, i: usize, delta: i32) {
    let campo = match i {
        0 => &mut t.izquierdo,
        1 => &mut t.consigna,
        2 => &mut t.quickdoc,
        3 => &mut t.dock,
        4 => &mut t.lateral,
        _ => &mut t.inferior,
    };
    let paso = if matches!(i, 1 | 2 | 4) { 5 } else { 1 };
    // La consigna salta de 0 (automático) a 15 y vuelve a 0 por debajo de 15.
    let nuevo = *campo as i32 + delta * paso;
    *campo = if i == 1 && nuevo < 15 {
        if delta > 0 {
            15
        } else {
            0
        }
    } else {
        nuevo.max(0) as u16
    };
    *t = t.acotar();
}

/// Nombre de la carpeta que crea `git clone` para una URL.
pub fn nombre_de_repo(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let ultimo = u.rsplit(['/', ':']).next().unwrap_or(u);
    let n = ultimo.strip_suffix(".git").unwrap_or(ultimo);
    if n.is_empty() {
        "repositorio".into()
    } else {
        n.to_string()
    }
}

/// Contenido inicial de un archivo nuevo: los plugins Python arrancan con una plantilla
/// comentada (al_guardar y un comando de ejemplo); el resto, vacíos.
pub fn plantilla_para(ruta: &Path, dir_estado: &Path) -> &'static str {
    const PLANTILLA_PLUGIN: &str = include_str!("../../../../docs/plugin-ejemplo.py");
    if ruta.starts_with(dir_estado.join("plugins")) && ruta.extension().is_some_and(|e| e == "py") {
        PLANTILLA_PLUGIN
    } else {
        ""
    }
}

/// Índice del enlace siguiente (o anterior) al elegido, circular.
pub fn siguiente_enlace(d: &Documento, actual: Option<usize>, adelante: bool) -> Option<usize> {
    let n = d.enlaces.len();
    if n == 0 {
        return None;
    }
    Some(match (actual, adelante) {
        (None, true) => 0,
        (None, false) => n - 1,
        (Some(i), true) => (i + 1) % n,
        (Some(i), false) => (i + n - 1) % n,
    })
}

/// Desplazamiento que deja `linea` a la vista.
pub(super) fn a_la_vista(linea: usize, desplazamiento: usize, alto: usize) -> usize {
    if linea < desplazamiento {
        linea
    } else if linea >= desplazamiento + alto {
        linea + 1 - alto
    } else {
        desplazamiento
    }
}

/// Ancla de un encabezado como la arma GitHub: minúsculas, espacios a guiones, sin
/// puntuación.
pub fn ancla_de(titulo: &str) -> String {
    titulo
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// Línea del encabezado cuya ancla es `ancla`.
pub fn linea_de_ancla(d: &Documento, ancla: &str) -> Option<usize> {
    let buscada = ancla_de(ancla);
    d.encabezados
        .iter()
        .find(|(_, t)| ancla_de(t) == buscada)
        .map(|(l, _)| *l)
}

/// Ruta escrita en un campo: `~/x`, absoluta o relativa a `base`. None si está vacía.
pub fn expandir_ruta(texto: &str, base: &Path) -> Option<PathBuf> {
    let t = texto.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(resto) = t
        .strip_prefix("~/")
        .or(if t == "~" { Some("") } else { None })
    {
        return std::env::var_os("HOME").map(|h| PathBuf::from(h).join(resto));
    }
    let p = PathBuf::from(t);
    Some(if p.is_absolute() { p } else { base.join(p) })
}

/// Reemplaza tabs por espacios hasta la próxima columna múltiplo de 4.
pub fn expandir_tabs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut col = 0;
    for c in s.chars() {
        if c == '\t' {
            let n = ANCHO_TAB - col % ANCHO_TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// Edita un campo de texto de una línea; true si cambió.
pub fn editar_campo(campo: &mut String, k: &KeyEvent) -> bool {
    match k.code {
        KeyCode::Backspace => campo.pop().is_some(),
        KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => {
            campo.clear();
            true
        }
        KeyCode::Char(c)
            if !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            campo.push(c);
            true
        }
        _ => false,
    }
}

/// Bytes para el PTY de una tecla.
pub fn bytes_tecla(k: &KeyEvent) -> Option<Vec<u8>> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let t = match k.code {
        KeyCode::Char(c) if ctrl => Tecla::Ctrl(c),
        KeyCode::Char(c) if alt => Tecla::Alt(c),
        KeyCode::Char(c) => Tecla::Caracter(c),
        KeyCode::Enter => Tecla::Enter,
        KeyCode::Backspace => Tecla::Retroceso,
        KeyCode::Tab => Tecla::Tab,
        KeyCode::Esc => Tecla::Esc,
        KeyCode::Up => Tecla::Arriba,
        KeyCode::Down => Tecla::Abajo,
        KeyCode::Left => Tecla::Izquierda,
        KeyCode::Right => Tecla::Derecha,
        KeyCode::Home => Tecla::Inicio,
        KeyCode::End => Tecla::Fin,
        KeyCode::PageUp => Tecla::RePag,
        KeyCode::PageDown => Tecla::AvPag,
        KeyCode::Delete => Tecla::Suprimir,
        _ => return None,
    };
    Some(bytes_de_tecla(t))
}

pub(super) fn enlace_en(d: &Documento, linea: usize, col: usize) -> Option<String> {
    d.enlaces
        .iter()
        .find(|e| e.linea == linea && col >= e.ini && col < e.fin.max(e.ini + 1))
        .map(|e| e.destino.clone())
}

/// Colorea un diff unificado.
pub fn lineas_diff(texto: &str) -> Vec<Line<'static>> {
    use ratatui::style::{Modifier, Style};
    texto
        .lines()
        .map(|l| {
            let estilo = if l.starts_with("+++")
                || l.starts_with("---")
                || l.starts_with("diff ")
                || l.starts_with("index ")
            {
                Style::default().add_modifier(Modifier::BOLD)
            } else if l.starts_with('+') {
                Style::default().fg(tema::ok())
            } else if l.starts_with('-') {
                Style::default().fg(tema::error())
            } else if l.starts_with("@@") {
                Style::default().fg(tema::nota())
            } else if l.starts_with("commit ") {
                Style::default()
                    .fg(tema::advertencia())
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            Line::styled(l.replace('\t', "    "), estilo)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombre_de_repo_como_git() {
        assert_eq!(
            nombre_de_repo("https://github.com/INGCOM-UNRN-P1/plantilla-TP.git"),
            "plantilla-TP"
        );
        assert_eq!(nombre_de_repo("git@github.com:usuario/tp3.git"), "tp3");
        assert_eq!(nombre_de_repo("https://host/x/lista/"), "lista");
    }

    #[test]
    fn expande_tabs_a_multiplos_de_cuatro() {
        assert_eq!(expandir_tabs("4\tint *p;"), "4   int *p;");
        assert_eq!(expandir_tabs("\tx"), "    x");
    }
}
