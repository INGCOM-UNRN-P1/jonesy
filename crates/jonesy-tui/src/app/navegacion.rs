//! Navegación: barra izquierda, símbolos, definiciones, búsquedas y marcadores. (N-JONESY-02)

use super::*;

impl App {
    /// Muestra la barra izquierda en la pestaña `p`, o la oculta si ya estaba en ella con foco.
    pub fn alternar_navegador(&mut self, p: PestanaNav) {
        if self.navegador == Some(p) && self.foco == Foco::Navegador {
            self.navegador = None;
            self.cambiar_foco(Foco::Editor);
            if self.vista == Vista::Navegador {
                self.vista = Vista::Codigo;
            }
            return;
        }
        self.navegador = Some(p);
        self.cambiar_foco(Foco::Navegador);
        if self.modo() == Modo::Compacto {
            self.vista = Vista::Navegador;
        }
        let activo = self.activo_ruta();
        match p {
            PestanaNav::Archivos => match &activo {
                Some(r) => self.explorador.revelar(r, &self.proyecto.raiz),
                None => self.explorador.reconstruir(&self.proyecto.raiz),
            },
            PestanaNav::Proyecto => {
                if let Some(r) = &activo {
                    self.vista_proyecto.revelar(&self.proyecto.estructura, r);
                }
            }
            PestanaNav::Esquema => self.revelar_en_esquema(),
        }
    }

    /// Símbolos del buffer activo (se recalculan sólo si cambió).
    pub fn simbolos_activos(&mut self) -> Vec<jonesy_core::simbolos::Simbolo> {
        let b = &self.buf().buf;
        let clave = (b.ruta.clone(), b.version);
        if let Some((r, v, s)) = &self.esquema_cache {
            if (r, *v) == (&clave.0, clave.1) {
                return s.clone();
            }
        }
        let s = if b.lenguaje == jonesy_core::buffer::Lenguaje::C {
            jonesy_core::simbolos::de_texto(&b.contenido())
        } else {
            vec![]
        };
        self.esquema_cache = Some((clave.0, clave.1, s.clone()));
        s
    }

    /// Elige en el esquema el símbolo donde está el cursor.
    pub(super) fn revelar_en_esquema(&mut self) {
        let linea = self.buf().buf.linea_columna().0;
        let s = self.simbolos_activos();
        self.esquema_sel = s.iter().rposition(|x| x.linea <= linea).unwrap_or(0);
    }

    /// Salta al símbolo `i` del esquema.
    pub(super) fn ir_a_simbolo(&mut self, i: usize, foco_editor: bool) {
        let s = self.simbolos_activos();
        let Some(x) = s.get(i) else { return };
        self.esquema_sel = i;
        let b = &mut self.buf_mut().buf;
        let pos = b.linea_columna_a_pos(x.linea, x.columna);
        b.mover_a(pos, false);
        centrar(b, 8);
        if foco_editor {
            self.cambiar_foco(Foco::Editor);
            if self.vista == Vista::Navegador {
                self.vista = Vista::Codigo;
            }
        }
    }

    /// Vuelve a leer Makefiles, library.json y tp.sh (y el árbol de archivos).
    pub fn refrescar_estructura(&mut self) {
        self.proyecto.estructura = jonesy_core::estructura::Estructura::descubrir(
            &self.proyecto.raiz,
            &self.proyecto.config.modulo,
        );
        self.explorador.reconstruir(&self.proyecto.raiz);
        self.cargar_doc();
    }

    /// Recuerda dónde está el cursor (para volver con Alt+←).
    pub(super) fn recordar_posicion(&mut self) {
        if let Some(r) = self.activo_ruta() {
            let pos = self.buf().buf.cursor;
            if self.historial_nav.last() != Some(&(r.clone(), pos)) {
                self.historial_nav.push((r, pos));
                if self.historial_nav.len() > 50 {
                    self.historial_nav.remove(0);
                }
            }
        }
    }

    /// F12 / Ctrl+clic: la definición de la función, tipo o macro bajo el cursor (en el
    /// buffer, aunque no esté guardado, o en los .c/.h del proyecto).
    pub fn ir_a_definicion(&mut self) {
        let b = &self.buf().buf;
        let Some(nombre) = b.palabra_en(b.cursor).filter(|p| !p.is_empty()) else {
            self.avisar("Poné el cursor sobre un nombre.", Nivel::Aviso);
            return;
        };
        let ruta = b.ruta.clone();
        let texto = b.contenido();
        let actual = ruta.as_deref().map(|r| (r, texto.as_str()));
        match jonesy_core::simbolos::definicion(&nombre, actual, &self.proyecto.raiz) {
            Some((archivo, s)) => {
                self.recordar_posicion();
                self.ir_a(&archivo, s.linea + 1, s.columna + 1);
                self.cambiar_foco(Foco::Editor);
                self.avisar(
                    format!(
                        "{} · {}:{} (Alt+← vuelve)",
                        s.texto,
                        self.proyecto.relativa(&archivo),
                        s.linea + 1
                    ),
                    Nivel::Info,
                );
            }
            None => {
                let base = jonesy_doc::Base::embebida();
                let cabecera = base
                    .funcion(&nombre)
                    .map(|f| f.cabecera.clone())
                    .or_else(|| base.tipo(&nombre).map(|t| t.cabecera.clone()));
                self.avisar(
                    match cabecera {
                        Some(h) => format!(
                            "«{nombre}» es de la biblioteca estándar (<{h}>): el quick-doc (F4) la explica."
                        ),
                        None => format!("No encontré la definición de «{nombre}» en el proyecto."),
                    },
                    Nivel::Aviso,
                );
            }
        }
    }

    /// Alt+←: vuelve a donde se estaba antes de ir a una definición.
    pub fn volver(&mut self) {
        let Some((ruta, pos)) = self.historial_nav.pop() else {
            self.avisar("No hay a dónde volver.", Nivel::Aviso);
            return;
        };
        if self.abrir_archivo(&ruta, true).is_some() {
            let b = &mut self.buf_mut().buf;
            b.mover_a(pos.min(b.largo()), false);
            centrar(b, 8);
            self.cambiar_foco(Foco::Editor);
        }
    }

    /// Busca en todos los archivos y muestra los resultados en la pestaña Búsqueda.
    pub fn buscar_en_proyecto(&mut self, patron: &str, mayusculas: bool, palabra: bool) {
        if patron.is_empty() {
            return;
        }
        // Lo sin guardar también cuenta: se guarda antes (como al compilar).
        self.guardar_todo();
        let r = jonesy_core::busqueda::buscar(&self.proyecto.raiz, patron, mayusculas, palabra);
        let (n, archivos, truncado) = (r.hallazgos.len(), r.archivos, r.truncado);
        self.busqueda_proyecto = Some((patron.to_string(), r));
        self.sel_busqueda = 0;
        self.panel_inferior = true;
        self.pestana = Pestana::Busqueda;
        self.cambiar_foco(Foco::Inferior);
        if self.modo() == Modo::Compacto {
            self.vista = Vista::Terminal;
        }
        self.avisar(
            if n == 0 {
                format!("«{patron}» no aparece en el proyecto.")
            } else {
                format!(
                    "«{patron}»: {n} línea(s) en {archivos} archivo(s){}. Enter abre.",
                    if truncado {
                        " (se muestran las primeras)"
                    } else {
                        ""
                    }
                )
            },
            if n == 0 { Nivel::Aviso } else { Nivel::Info },
        );
    }

    /// Shift+F12: dónde se usa la función o variable del cursor, en todo el proyecto (sin
    /// comentarios ni cadenas). Los resultados van al panel Búsqueda.
    pub fn buscar_referencias(&mut self) {
        let b = &self.buf().buf;
        let Some(nombre) = b.palabra_en(b.cursor).filter(|p| {
            p.chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_')
        }) else {
            self.avisar(
                "Poné el cursor sobre un nombre para ver dónde se usa.",
                Nivel::Aviso,
            );
            return;
        };
        self.guardar_todo();
        let r = jonesy_core::busqueda::referencias(&self.proyecto.raiz, &nombre);
        let (n, archivos) = (r.hallazgos.len(), r.archivos);
        self.busqueda_proyecto = Some((nombre.clone(), r));
        self.sel_busqueda = 0;
        self.panel_inferior = true;
        self.pestana = Pestana::Busqueda;
        self.cambiar_foco(Foco::Inferior);
        if self.modo() == Modo::Compacto {
            self.vista = Vista::Terminal;
        }
        self.avisar(
            if n == 0 {
                format!("«{nombre}» no se usa en los .c y .h del proyecto.")
            } else {
                format!("«{nombre}»: {n} referencia(s) en {archivos} archivo(s). Enter abre.")
            },
            if n == 0 { Nivel::Aviso } else { Nivel::Info },
        );
    }

    /// Abre el resultado `i` de la búsqueda en el proyecto.
    pub(super) fn abrir_hallazgo(&mut self, i: usize) {
        let Some(h) = self
            .busqueda_proyecto
            .as_ref()
            .and_then(|(_, r)| r.hallazgos.get(i).cloned())
        else {
            return;
        };
        self.sel_busqueda = i;
        self.recordar_posicion();
        self.ir_a(&h.archivo, h.linea + 1, h.columna + 1);
        let fin = h.rangos[0].1 - h.rangos[0].0;
        let b = &mut self.buf_mut().buf;
        let pos = b.cursor;
        b.mover_a(pos + fin, true);
        b.ancla = Some(pos);
    }

    /// Elige la próxima coincidencia después del cursor (o de la elegida), circular.
    pub(super) fn siguiente_coincidencia(&mut self, patron: &str, mayusculas: bool, palabra: bool) {
        let b = &mut self.buf_mut().buf;
        let v = b.coincidencias(patron, mayusculas, palabra);
        let desde = b.seleccion().map(|(_, f)| f).unwrap_or(b.cursor);
        match v.iter().find(|(a, _)| *a >= desde).or(v.first()) {
            Some(&(a, z)) => {
                b.mover_a(a, false);
                b.mover_a(z, true);
                centrar(b, 8);
            }
            None => {
                b.mover_a(b.cursor, false);
                self.avisar(format!("No hay más «{patron}»."), Nivel::Aviso);
            }
        }
    }

    pub(super) fn buscar_siguiente(&mut self) {
        if self.busqueda.is_empty() {
            self.modal = Some(Modal::Buscar {
                texto: String::new(),
            });
            return;
        }
        let patron = self.busqueda.clone();
        let b = &mut self.buf_mut().buf;
        let desde = b.seleccion().map(|(_, f)| f).unwrap_or(b.cursor);
        match b.buscar(&patron, desde) {
            Some(p) => {
                b.mover_a(p, false);
                b.mover_a(p + patron.chars().count(), true);
                centrar(b, 8);
            }
            None => self.avisar(format!("No se encontró «{patron}»."), Nivel::Aviso),
        }
    }

    /// Ctrl+F2: pone o quita un marcador en la línea del cursor.
    pub(super) fn alternar_marcador(&mut self) {
        let Some(ruta) = self.activo_ruta() else {
            return;
        };
        let linea = self.buf().buf.linea_columna().0 + 1;
        let clave = (ruta, linea);
        if !self.marcadores.remove(&clave) {
            self.marcadores.insert(clave);
            self.avisar(
                format!("Marcador en la línea {linea} (Shift+F2 va al siguiente)."),
                Nivel::Info,
            );
        }
        self.guardar_sesion();
    }

    /// Shift+F2: el próximo marcador después del cursor (en este archivo y después en
    /// los demás, en orden), dando la vuelta.
    pub(super) fn siguiente_marcador(&mut self) {
        if self.marcadores.is_empty() {
            self.avisar("No hay marcadores: Ctrl+F2 pone uno.", Nivel::Aviso);
            return;
        }
        let actual = (
            self.activo_ruta().unwrap_or_default(),
            self.buf().buf.linea_columna().0 + 1,
        );
        let (p, l) = self
            .marcadores
            .iter()
            .find(|m| **m > actual)
            .or_else(|| self.marcadores.iter().next())
            .cloned()
            .unwrap();
        self.recordar_posicion();
        self.ir_a(&p, l, 1);
        self.cambiar_foco(Foco::Editor);
    }

    /// Ver → Marcadores: la lista para elegir uno.
    pub(super) fn lista_marcadores(&mut self) {
        let opciones: Vec<OpcionPaleta> = self
            .marcadores
            .iter()
            .map(|(p, l)| {
                let texto = std::fs::read_to_string(p)
                    .ok()
                    .and_then(|t| t.lines().nth(l - 1).map(|x| x.trim().to_string()))
                    .unwrap_or_default();
                OpcionPaleta {
                    titulo: format!("{}:{l}  {texto}", self.proyecto.relativa(p)),
                    atajo: String::new(),
                    que: QuePaleta::Linea(p.clone(), *l),
                }
            })
            .collect();
        if opciones.is_empty() {
            self.avisar("No hay marcadores: Ctrl+F2 pone uno.", Nivel::Aviso);
            return;
        }
        self.modal = Some(Modal::Paleta {
            filtro: String::new(),
            sel: 0,
            opciones,
        });
    }

    /// Alt+I: del .c a su .h y del .h a su .c.
    pub(super) fn ir_a_pareja(&mut self) {
        let Some(ruta) = self.activo_ruta() else {
            return;
        };
        let es_c = matches!(
            ruta.extension().and_then(|e| e.to_str()),
            Some("c" | "h" | "C" | "H")
        );
        if !es_c {
            self.avisar("Alt+I va del .c a su .h (y del .h al .c).", Nivel::Aviso);
            return;
        }
        match self.proyecto.archivo_pareja(&ruta) {
            Some(p) => {
                self.recordar_posicion();
                self.abrir_archivo(&p, true);
                self.cambiar_foco(Foco::Editor);
            }
            None => {
                let stem = ruta
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let otra = if ruta.extension().is_some_and(|e| e == "h" || e == "H") {
                    "c"
                } else {
                    "h"
                };
                self.avisar(
                    format!("No encontré {stem}.{otra} en el proyecto."),
                    Nivel::Aviso,
                );
            }
        }
    }
}
