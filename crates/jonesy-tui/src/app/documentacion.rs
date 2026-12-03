//! Consigna de deckard, pistas y documentación del proyecto (quick-doc). (N-JONESY-02)

use super::*;

impl App {
    /// La consigna del ejercicio de deckard del archivo activo (o de la raíz): cambia al
    /// pasar a un archivo de otro ejercicio (una guía con varios).
    pub fn consigna_de_deckard(&mut self) {
        let desde = self
            .buffers
            .get(self.activo)
            .and_then(|b| b.buf.ruta.clone())
            .unwrap_or_else(|| self.proyecto.raiz.clone());
        let Some(e) = jonesy_core::deckard::buscar_desde(&desde, &self.proyecto.raiz)
            .or_else(|| jonesy_core::deckard::leer(&self.proyecto.raiz))
        else {
            return;
        };
        if self
            .deckard
            .as_ref()
            .is_some_and(|d| d.id == e.id && d.dir == e.dir)
        {
            return;
        }
        let primera = self.deckard.is_none();
        self.deckard = Some(e);
        self.refrescar_consigna_deckard(false);
        if primera {
            self.consigna_visible = true;
        }
    }

    /// Arma la consigna con las pistas vistas hasta ahora.
    pub(super) fn refrescar_consigna_deckard(&mut self, conservar_desplazamiento: bool) {
        let Some(e) = &self.deckard else { return };
        let vistas = self.pistas_vistas.get(&e.id).copied().unwrap_or(0);
        let ruta = ["enunciado.md", "README.md", "ejercicio.yaml"]
            .iter()
            .map(|n| e.dir.join(n))
            .find(|p| p.is_file())
            .unwrap_or_else(|| e.dir.join("enunciado.md"));
        let desplazamiento = if conservar_desplazamiento {
            self.consigna
                .as_ref()
                .map(|c| c.desplazamiento)
                .unwrap_or(0)
        } else {
            0
        };
        self.consigna = Some(Consigna {
            ruta,
            fuente: jonesy_core::deckard::markdown(e, vistas),
            doc: None,
            desplazamiento,
            enlace: None,
        });
    }

    /// Ayuda → Ver la siguiente pista (o p en la consigna): una pista más del ejercicio de
    /// deckard. En el examen queda en la bitácora.
    pub(super) fn siguiente_pista(&mut self) {
        let Some(e) = self.deckard.clone() else {
            self.avisar(
                "Esta consigna no tiene pistas (las traen los ejercicios de deckard).",
                Nivel::Info,
            );
            return;
        };
        let vistas = self.pistas_vistas.get(&e.id).copied().unwrap_or(0);
        if e.pistas.is_empty() {
            self.avisar("Este ejercicio no tiene pistas.", Nivel::Info);
            return;
        }
        if vistas >= e.pistas.len() {
            self.avisar("Ya viste todas las pistas de este ejercicio.", Nivel::Info);
            return;
        }
        let n = vistas + 1;
        self.pistas_vistas.insert(e.id.clone(), n);
        self.tel(TelemetryEvent::CommandExec {
            command: format!("pista {n} de {} del ejercicio {}", e.pistas.len(), e.id),
            exit_code: Some(0),
        });
        self.refrescar_consigna_deckard(true);
        self.consigna_visible = true;
        self.guardar_sesion();
        let texto: String = e.pistas[vistas].chars().take(120).collect();
        self.avisar(
            format!("Pista {n} de {}: {texto}", e.pistas.len()),
            Nivel::Info,
        );
    }

    pub(super) fn ruta_api(&self) -> PathBuf {
        jonesy_core::documentacion::DocProyecto::ruta_api(
            &self.proyecto.raiz,
            &self.proyecto.config.documentacion.dir,
        )
    }

    /// Busca y carga `doc/api.json` (generado con make doc) y calcula su vigencia.
    pub fn cargar_doc(&mut self) {
        use jonesy_core::documentacion::{DocProyecto, EstadoDoc};
        let ruta = self.ruta_api();
        self.comando_doc = self.calcular_comando_doc();
        self.doc_modificado = std::fs::metadata(&ruta).and_then(|m| m.modified()).ok();
        match DocProyecto::cargar(&ruta) {
            Ok(d) => {
                self.doc = Some(d);
                self.reevaluar_doc();
            }
            Err(e) => {
                self.doc = None;
                self.estado_doc = if ruta.exists() {
                    EstadoDoc::Invalida(e)
                } else {
                    EstadoDoc::Ausente
                };
            }
        }
    }

    pub fn reevaluar_doc(&mut self) {
        if let Some(d) = &self.doc {
            self.estado_doc = d.estado(&self.proyecto.raiz, &self.proyecto.estructura);
        }
    }

    /// Comando que genera la documentación: el objetivo doc del Makefile raíz (o del único
    /// módulo que lo tenga) o, sin Makefile que lo defina, corbel directamente.
    pub fn comando_doc(&self) -> Option<String> {
        self.comando_doc.clone()
    }

    pub(super) fn calcular_comando_doc(&self) -> Option<String> {
        let e = &self.proyecto.estructura;
        if let Some(r) = e.raiz().filter(|r| r.tiene("doc")) {
            return Some(r.comando("doc"));
        }
        let con_doc: Vec<_> = e.modulos.iter().filter(|m| m.tiene("doc")).collect();
        if con_doc.len() == 1 {
            return Some(con_doc[0].comando("doc"));
        }
        jonesy_core::proyecto::en_path("corbel").then(|| "corbel proyecto .".to_string())
    }

    /// Hay que avisar que falta correr make doc (y hay cómo hacerlo).
    pub fn aviso_doc(&self) -> Option<&'static str> {
        use jonesy_core::documentacion::EstadoDoc;
        self.comando_doc()?;
        if !self.proyecto_usa_doc() {
            return None;
        }
        match self.estado_doc {
            EstadoDoc::AlDia => None,
            EstadoDoc::Ausente => Some("sin doc"),
            EstadoDoc::Desactualizada(_) => Some("doc vieja"),
            EstadoDoc::Invalida(_) => Some("doc inválida"),
        }
    }

    /// Si conviene avisar sobre la documentación en este proyecto: lo dice
    /// `[documentacion] aviso` o, sin indicarlo, que el proyecto la use (algún objetivo
    /// doc, un corbel.toml o la carpeta doc/). Tener corbel instalado no alcanza.
    pub fn proyecto_usa_doc(&self) -> bool {
        if let Some(a) = self.proyecto.config.documentacion.aviso {
            return a;
        }
        let dir = self.ruta_api();
        self.proyecto
            .estructura
            .modulos
            .iter()
            .any(|m| m.tiene("doc"))
            || self.proyecto.raiz.join("corbel.toml").is_file()
            || dir.parent().is_some_and(|d| d.is_dir())
    }

    /// Cómo se nombra el comando en el botón: make doc o corbel (sin objetivo doc).
    pub fn etiqueta_comando_doc(&self) -> &'static str {
        match &self.comando_doc {
            Some(c) if c.starts_with("make") => "make doc",
            Some(_) => "corbel",
            None => "",
        }
    }

    pub(super) fn generar_doc(&mut self) {
        match self.comando_doc() {
            Some(cmd) => self.correr_en_panel(cmd),
            None => self.avisar(
                "No hay objetivo doc en el Makefile ni corbel instalado: corré «./tp.sh sync» o instalá corbel.",
                Nivel::Aviso,
            ),
        }
    }

    /// Sondeo liviano: si `api.json` cambió (terminó un make doc), se recarga.
    pub(super) fn sondear_doc(&mut self) {
        let actual = std::fs::metadata(self.ruta_api())
            .and_then(|m| m.modified())
            .ok();
        if actual != self.doc_modificado {
            self.cargar_doc();
        }
    }

    /// Editar → Documentar la función: el comentario `/** … */` de la función del cursor,
    /// con el esqueleto de corbel, y el texto del @brief seleccionado para escribirlo.
    pub(super) fn documentar_funcion(&mut self) {
        let b = &self.buf().buf;
        if b.lenguaje != Lenguaje::C {
            self.avisar("Documentar funciones es para archivos de C.", Nivel::Aviso);
            return;
        }
        let fuente = b.contenido();
        let Some(f) = jonesy_core::documentar::firma_en(&fuente, b.linea_columna().0) else {
            self.avisar(
                "Poné el cursor en una función (o justo arriba).",
                Nivel::Aviso,
            );
            return;
        };
        if jonesy_core::documentar::documentada(&fuente, f.linea) {
            self.avisar(
                format!("«{}» ya tiene su comentario de documentación.", f.nombre),
                Nivel::Info,
            );
            return;
        }
        let texto = jonesy_core::documentar::docblock(&f);
        let pos = b.linea_columna_a_pos(f.linea, 0);
        self.editar(|b| b.reemplazar_rango(pos, pos, &texto));
        // Seleccionado el texto del @brief, para escribir encima.
        if let Some(i) = texto.find("[Descripción breve") {
            let ini = pos + texto[..i].chars().count();
            let largo = texto[i..]
                .find(']')
                .map(|j| texto[i..i + j + 1].chars().count());
            if let Some(largo) = largo {
                let b = &mut self.buf_mut().buf;
                b.mover_a(ini, false);
                b.mover_a(ini + largo, true);
            }
        }
        self.avisar(
            format!(
                "Comentario de «{}»: escribí la descripción; los [ ] que quedan los marca corbel.",
                f.nombre
            ),
            Nivel::Ok,
        );
    }
}
