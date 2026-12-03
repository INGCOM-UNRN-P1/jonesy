//! Buffers y archivos: abrir, editar, guardar, cerrar, crear, renombrar y borrar. (N-JONESY-02)

use super::*;

impl App {
    /// Abre (o activa) un archivo; devuelve su índice.
    pub fn abrir_archivo(&mut self, ruta: &Path, activar: bool) -> Option<usize> {
        let ruta = jonesy_core::canonica(ruta);
        if let Some(i) = self
            .buffers
            .iter()
            .position(|b| b.buf.ruta.as_deref() == Some(&ruta))
        {
            if activar {
                self.cambiar_buffer(i);
            }
            return Some(i);
        }
        // Un ejecutable, un .o, un .a…: el visor hexadecimal, no el editor.
        if ruta.is_file() && jonesy_core::hex::archivo_binario(&ruta) {
            return self.abrir_pestana_hex(&ruta, activar);
        }
        let mut buf = if ruta.exists() {
            match Buffer::abrir(&ruta) {
                Ok(b) => b,
                Err(e) => {
                    self.avisar(
                        format!("No se pudo abrir {}: {e}", ruta.display()),
                        Nivel::Error,
                    );
                    return None;
                }
            }
        } else {
            let mut b = Buffer::desde_texto("");
            b.lenguaje = Lenguaje::de_ruta(&ruta);
            b.ruta = Some(ruta.clone());
            b
        };
        if self.examen.is_some() {
            let protegido = self
                .consigna
                .as_ref()
                .is_some_and(|c| mismo_archivo(&c.ruta, &ruta))
                || ruta
                    .file_name()
                    .is_some_and(|n| n == jonesy_core::proyecto::ARCHIVO_CONFIG)
                || ruta.starts_with(self.proyecto.dir_estado());
            if protegido || self.examen_entregado() {
                buf.solo_lectura = true;
            }
        }
        // Un buffer vacío sin ruta (el inicial) se reemplaza.
        if self.buffers.len() == 1
            && self.buffers[0].buf.ruta.is_none()
            && !self.buffers[0].buf.modificado()
        {
            self.buffers.clear();
        }
        self.buffers.push(BufferAbierto::nuevo(buf));
        let i = self.buffers.len() - 1;
        if activar {
            self.cambiar_buffer(i);
        }
        Some(i)
    }

    pub(super) fn cambiar_buffer(&mut self, i: usize) {
        if i < self.buffers.len() && i != self.activo {
            self.activo = i;
            self.tel(TelemetryEvent::FocusChange {
                panel: format!("buffer:{}", self.id_buffer(i)),
                focused: true,
            });
        }
        self.foco = Foco::Editor;
        if self.modo() == Modo::Compacto {
            self.vista = Vista::Codigo;
        }
        self.consigna_de_deckard();
    }

    /// Aplica una edición al buffer activo y la registra en la telemetría.
    pub(super) fn editar(&mut self, f: impl FnOnce(&mut Buffer) -> Option<Delta>) {
        if self.examen_en_pausa() {
            self.avisar(
                "El examen está en pausa: no se puede editar hasta que se reanude.",
                Nivel::Aviso,
            );
            return;
        }
        if self.buf().buf.solo_lectura {
            self.avisar("Archivo de solo lectura.", Nivel::Aviso);
            return;
        }
        let id = self.id_buffer(self.activo);
        let b = self.buf_mut();
        if let Some(d) = f(&mut b.buf) {
            let es_c = b.buf.lenguaje == jonesy_core::buffer::Lenguaje::C;
            if let (Some(dep), true) = (self.depuracion.as_mut(), es_c) {
                if !std::mem::replace(&mut dep.codigo_cambiado, true) {
                    self.avisar(
                        "Cambiaste el código mientras depurás: lo que corre es la versión anterior. ↻ Reiniciar (Ctrl+Shift+F5) recompila.",
                        Nivel::Aviso,
                    );
                }
            }
            let b = self.buf_mut();
            b.ultimo_cambio = Instant::now();
            // Breakpoints, marcadores y hallazgos (gaff, ripley, el compilador…) siguen a su
            // línea si se agregan o quitan líneas, hasta que el próximo análisis los renueve.
            let corrimiento =
                d.insertado.matches('\n').count() as isize - d.saltos_borrados as isize;
            if corrimiento != 0 {
                if let Some(ruta) = b.buf.ruta.clone() {
                    let offset = d.offset.min(b.buf.largo());
                    let linea = b.buf.texto.char_to_line(offset) + 1;
                    // Un Enter al principio de la línea la corre entera, con lo que tenga.
                    let desde = if offset == b.buf.texto.line_to_char(linea - 1) {
                        linea
                    } else {
                        linea + 1
                    };
                    let correr = |l: usize| -> usize {
                        if l >= desde {
                            (l as isize + corrimiento).max(linea as isize) as usize
                        } else {
                            l
                        }
                    };
                    for marcas in [&mut self.breakpoints, &mut self.marcadores] {
                        *marcas = std::mem::take(marcas)
                            .into_iter()
                            .map(|(p, l)| if p == ruta { (p, correr(l)) } else { (p, l) })
                            .collect();
                    }
                    for d in self
                        .diag_compilador
                        .iter_mut()
                        .chain(self.diag_herramientas.values_mut().flatten())
                        .chain(self.diag_plugins.values_mut().flatten())
                    {
                        if d.archivo
                            .as_deref()
                            .is_some_and(|a| mismo_archivo(a, &ruta))
                        {
                            d.linea = correr(d.linea);
                        }
                    }
                }
            }
            self.tel(TelemetryEvent::TextDelta {
                buffer_id: id,
                offset: d.offset,
                inserted: d.insertado,
                deleted_len: d.borrados,
            });
        }
    }

    pub fn guardar(&mut self, i: usize) -> bool {
        let id = self.id_buffer(i);
        let b = &mut self.buffers[i].buf;
        let Some(ruta) = b.ruta.clone() else {
            // El buffer sin nombre (el del inicio, por ejemplo): se pregunta dónde guardarlo.
            if i == self.activo {
                self.pedir_guardar_como();
            } else {
                self.avisar(
                    "Ese buffer no tiene archivo: activalo y guardalo con Ctrl+S.",
                    Nivel::Aviso,
                );
            }
            return false;
        };
        if b.solo_lectura {
            return false;
        }
        match b.guardar_con_limpieza(self.proyecto.config.formato.limpiar_espacios) {
            Ok((bytes, delta)) => {
                if let Some(d) = delta {
                    self.tel(TelemetryEvent::TextDelta {
                        buffer_id: id.clone(),
                        offset: d.offset,
                        inserted: d.insertado,
                        deleted_len: d.borrados,
                    });
                }
                self.tel(TelemetryEvent::BufferSave {
                    buffer_id: id,
                    total_bytes: bytes,
                });
                self.al_guardar(&ruta, i);
                true
            }
            Err(e) => {
                self.avisar(
                    format!("No se pudo guardar {}: {e}", self.proyecto.relativa(&ruta)),
                    Nivel::Error,
                );
                false
            }
        }
    }

    pub(super) fn guardar_todo(&mut self) -> bool {
        let mut ok = true;
        let mut error = None;
        for i in 0..self.buffers.len() {
            if self.buffers[i].buf.modificado()
                && self.buffers[i].buf.ruta.is_some()
                && !self.buffers[i].buf.solo_lectura
                && !self.guardar(i)
            {
                ok = false;
                error = self.mensaje.clone();
            }
        }
        if !ok {
            self.mensaje = error;
            // Un guardado parcial no debe lanzar una compilación automática.
            self.compilar_tras_guardar = false;
        }
        ok
    }

    pub(super) fn al_guardar(&mut self, ruta: &Path, i: usize) {
        if ruta.starts_with(self.proyecto.dir_estado().join("plugins"))
            && ruta.extension().is_some_and(|e| e == "py")
        {
            self.recargar_plugins();
            self.avisar(
                "Plugin guardado y recargado: sus comandos están en la paleta (Ctrl+K).",
                Nivel::Ok,
            );
            return;
        }
        if ruta.extension().is_some_and(|e| e == "h" || e == "c") && self.doc.is_some() {
            self.reevaluar_doc();
        }
        if self.compilar_al_guardar && ruta.extension().is_some_and(|e| e == "h" || e == "c") {
            self.compilar_tras_guardar = true;
        }
        let texto = self.buffers[i].buf.contenido();
        let nativos = self.registro.diagnosticar(ruta, &texto);
        self.diag_plugins.insert(ruta.to_path_buf(), nativos);
        if let Some(p) = &self.plugins {
            p.pedir(PedidoPlugin::AlGuardar {
                archivo: ruta.to_path_buf(),
                texto,
            });
        }
        let al_guardar: Vec<(String, bool)> = self
            .integraciones_activas()
            .filter(|x| x.cuando == jonesy_core::integraciones::Cuando::Guardar && x.aplica_a(ruta))
            .map(|x| (x.nombre.clone(), x.lento))
            .collect();
        for (nombre, lento) in al_guardar {
            if lento {
                self.integraciones_programadas
                    .insert((nombre, ruta.to_path_buf()), Instant::now() + DEMORA_LENTAS);
            } else {
                self.lanzar_integracion(&nombre, ruta);
            }
        }
        self.refrescar_git();
    }

    /// Lo que creó una acción de herramienta (holden generate, corbel scaffold…), cuando
    /// terminó: se muestra en el explorador y se avisa dónde quedó, en lugar de dejar que el
    /// alumno lo busque.
    pub(super) fn revisar_archivos_nuevos(&mut self) {
        if self.archivos_antes.is_none()
            || !self.tareas_en_curso().is_empty()
            || self.ejecucion.as_mut().is_some_and(|d| d.vivo())
        {
            return;
        }
        let Some((integracion, antes)) = self.archivos_antes.take() else {
            return;
        };
        let nuevos: Vec<PathBuf> = crate::navegador::archivos_del_proyecto(&self.proyecto.raiz)
            .difference(&antes)
            .cloned()
            .collect();
        self.explorador.reconstruir(&self.proyecto.raiz);
        self.refrescar_git();
        let Some(primero) = nuevos.first() else {
            return;
        };
        self.explorador.revelar(primero, &self.proyecto.raiz);
        self.huella_explorador = self.explorador.huella(&self.proyecto.raiz);
        let nombres: Vec<String> = nuevos
            .iter()
            .take(3)
            .map(|r| self.proyecto.relativa(r))
            .collect();
        let resto = if nuevos.len() > 3 {
            format!(" y {} más", nuevos.len() - 3)
        } else {
            String::new()
        };
        self.avisar(
            format!(
                "{integracion} creó {}{resto}: está marcado en el explorador (Alt+E); Enter lo abre.",
                nombres.join(", ")
            ),
            Nivel::Ok,
        );
    }

    /// Después de una herramienta que modificó el archivo en disco (gaff fix, corbel
    /// scaffold), el buffer toma el contenido nuevo como una edición (Ctrl+Z la deshace).
    pub(super) fn recargar_desde_disco(&mut self, archivo: &Path, titulo: &str) {
        let Ok(nuevo) = std::fs::read_to_string(archivo) else {
            return;
        };
        let Some(i) = self
            .buffers
            .iter()
            .position(|b| b.buf.ruta.as_deref() == Some(archivo))
        else {
            return;
        };
        if self.buffers[i].buf.contenido() == nuevo {
            self.avisar(format!("{titulo}: no hubo cambios."), Nivel::Info);
            return;
        }
        let anterior = self.activo;
        self.activo = i;
        let (l, c) = self.buf().buf.linea_columna();
        self.editar(|b| {
            let d = b.reemplazar_todo(&nuevo);
            let pos = b.linea_columna_a_pos(l, c);
            b.mover_a(pos, false);
            b.marcar_guardado();
            d
        });
        self.activo = anterior;
        self.avisar(format!("{titulo}: listo (Ctrl+Z lo deshace)."), Nivel::Ok);
    }

    /// Cierra la pestaña `i` (pidiendo confirmación si tiene cambios).
    pub fn cerrar_pestana(&mut self, i: usize) {
        if i < self.buffers.len() {
            self.activo = i;
            self.cerrar_buffer(false);
        }
    }

    pub(super) fn cerrar_buffer(&mut self, forzar: bool) {
        if self.buf().buf.modificado() && !forzar {
            self.modal = Some(Modal::Confirmar {
                titulo: "Cerrar archivo".into(),
                mensaje: format!(
                    "{} tiene cambios sin guardar. ¿Cerrar igual? (s/n)",
                    self.buf().buf.nombre()
                ),
                que: Confirmacion::CerrarBuffer,
            });
            return;
        }
        self.buffers.remove(self.activo);
        if self.buffers.is_empty() {
            self.buffers
                .push(BufferAbierto::nuevo(Buffer::desde_texto("")));
        }
        self.activo = self.activo.min(self.buffers.len() - 1);
    }

    pub(super) fn ir_a(&mut self, ruta: &Path, linea: usize, columna: usize) {
        if let Some(i) = self.abrir_archivo(ruta, true) {
            let b = &mut self.buffers[i].buf;
            let pos = b.linea_columna_a_pos(linea.saturating_sub(1), columna.saturating_sub(1));
            b.mover_a(pos, false);
            centrar(b, 10);
        }
    }

    /// Crea un archivo vacío (o una carpeta) y lo abre.
    /// Archivo → Guardar como (y Ctrl+S en un buffer sin archivo): pide la ruta, con el nombre
    /// actual o, si no tiene, uno libre según el lenguaje.
    pub(super) fn pedir_guardar_como(&mut self) {
        if self.buf().buf.solo_lectura {
            self.avisar("Este buffer es de sólo lectura.", Nivel::Aviso);
            return;
        }
        let texto = match &self.buf().buf.ruta {
            Some(r) => self.proyecto.relativa(r),
            None => {
                let ext = if self.buf().buf.lenguaje == jonesy_core::buffer::Lenguaje::Markdown {
                    "md"
                } else {
                    "c"
                };
                std::iter::once(format!("main.{ext}"))
                    .chain((1..).map(|n| format!("nuevo{n}.{ext}")))
                    .find(|n| !self.proyecto.raiz.join(n).exists())
                    .unwrap_or_default()
            }
        };
        self.modal = Some(Modal::GuardarComo { texto });
    }

    /// Guarda el buffer activo en `rel` (relativo al proyecto) y sigue editando ese archivo. No
    /// pisa otro archivo que ya exista.
    pub(super) fn guardar_como(&mut self, rel: &str) {
        let rel = rel.trim().trim_start_matches('/');
        if rel.is_empty() {
            return;
        }
        let ruta = self.proyecto.raiz.join(rel);
        if rel.split('/').any(|c| c == "..") || ruta.is_dir() {
            self.avisar(
                "Elegí un nombre de archivo dentro del proyecto.",
                Nivel::Aviso,
            );
            self.modal = Some(Modal::GuardarComo { texto: rel.into() });
            return;
        }
        let actual = self.buf().buf.ruta.clone();
        if ruta.exists() && actual.as_deref() != Some(ruta.as_path()) {
            self.avisar(format!("Ya existe {rel}: elegí otro nombre."), Nivel::Aviso);
            self.modal = Some(Modal::GuardarComo { texto: rel.into() });
            return;
        }
        let i = self.activo;
        let b = &mut self.buffers[i].buf;
        let lenguaje = b.lenguaje;
        b.ruta = Some(ruta.clone());
        b.lenguaje = jonesy_core::buffer::Lenguaje::de_ruta(&ruta);
        if self.guardar(i) {
            self.explorador.reconstruir(&self.proyecto.raiz);
            self.explorador.revelar(&ruta, &self.proyecto.raiz);
            self.refrescar_git();
            self.avisar(format!("Guardado como {rel}."), Nivel::Ok);
        } else {
            // No se pudo escribir: el buffer vuelve a su archivo de antes.
            let b = &mut self.buffers[i].buf;
            b.ruta = actual;
            b.lenguaje = lenguaje;
        }
    }

    pub(super) fn crear_archivo(&mut self, rel: &str, carpeta: bool) {
        let rel = rel.trim().trim_start_matches('/');
        if rel.is_empty() {
            return;
        }
        let ruta = self.proyecto.raiz.join(rel);
        if !ruta.starts_with(&self.proyecto.raiz) || rel.split('/').any(|c| c == "..") {
            self.avisar(
                "La ruta tiene que quedar dentro del proyecto.",
                Nivel::Aviso,
            );
            return;
        }
        if ruta.exists() {
            if !carpeta && ruta.is_file() {
                self.abrir_archivo(&ruta, true);
            } else {
                self.avisar(format!("Ya existe {rel}."), Nivel::Aviso);
            }
            return;
        }
        let creado = if carpeta {
            std::fs::create_dir_all(&ruta)
        } else {
            ruta.parent()
                .map(std::fs::create_dir_all)
                .unwrap_or(Ok(()))
                .and_then(|_| {
                    std::fs::write(&ruta, plantilla_para(&ruta, &self.proyecto.dir_estado()))
                })
        };
        if let Err(e) = creado {
            self.avisar(format!("No se pudo crear {rel}: {e}"), Nivel::Error);
            return;
        }
        if carpeta {
            self.explorador.expandidos.insert(ruta.clone());
            self.explorador.revelar(&ruta, &self.proyecto.raiz);
            self.avisar(format!("Carpeta {rel} creada."), Nivel::Ok);
        } else {
            self.abrir_archivo(&ruta, true);
            self.explorador.revelar(&ruta, &self.proyecto.raiz);
            self.avisar(format!("Archivo {rel} creado."), Nivel::Ok);
        }
        self.refrescar_git();
    }

    /// Pide el nombre nuevo de un archivo o carpeta (F2 en el explorador).
    pub(super) fn pedir_renombrar(&mut self, ruta: &Path) {
        if self.examen.is_some() {
            self.avisar("En modo examen no se renombran archivos.", Nivel::Aviso);
            return;
        }
        let texto = self.proyecto.relativa(ruta);
        self.modal = Some(Modal::Renombrar {
            origen: ruta.to_path_buf(),
            texto,
        });
    }

    /// Renombra (o mueve) dentro del proyecto y actualiza los buffers abiertos.
    pub(super) fn renombrar(&mut self, origen: &Path, nuevo: &str) {
        let nuevo = nuevo.trim().trim_start_matches('/');
        let destino = self.proyecto.raiz.join(nuevo);
        if nuevo.is_empty() || nuevo.split('/').any(|c| c == "..") || destino == origen {
            return;
        }
        if destino.exists() {
            self.avisar(format!("Ya existe {nuevo}."), Nivel::Aviso);
            return;
        }
        if let Some(p) = destino.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if let Err(e) = std::fs::rename(origen, &destino) {
            self.avisar(format!("No se pudo renombrar: {e}"), Nivel::Error);
            return;
        }
        let destino = jonesy_core::canonica(&destino);
        for b in &mut self.buffers {
            if let Some(r) = b.buf.ruta.clone() {
                if let Ok(resto) = r.strip_prefix(origen) {
                    b.buf.ruta = Some(if resto.as_os_str().is_empty() {
                        destino.clone()
                    } else {
                        destino.join(resto)
                    });
                }
            }
        }
        self.explorador.revelar(&destino, &self.proyecto.raiz);
        self.refrescar_estructura();
        self.refrescar_git();
        self.avisar(format!("Renombrado a {nuevo}."), Nivel::Ok);
    }

    /// Pide confirmación para borrar (Supr en el explorador).
    pub(super) fn pedir_borrar(&mut self, ruta: &Path) {
        if self.examen.is_some() {
            self.avisar("En modo examen no se borran archivos.", Nivel::Aviso);
            return;
        }
        let rel = self.proyecto.relativa(ruta);
        let que = if ruta.is_dir() {
            let n = std::fs::read_dir(ruta).map(|i| i.count()).unwrap_or(0);
            format!("la carpeta {rel} y todo su contenido ({n} elemento(s) adentro)")
        } else {
            format!("el archivo {rel}")
        };
        self.borrar_pendiente = Some(ruta.to_path_buf());
        self.modal = Some(Modal::Confirmar {
            titulo: "Borrar".into(),
            mensaje: format!("¿Borrar {que}? No se puede deshacer desde jonesy (sí desde git, si estaba commiteado). (s/n)"),
            que: Confirmacion::Borrar,
        });
    }

    pub(super) fn borrar_ruta(&mut self) {
        let Some(ruta) = self.borrar_pendiente.take() else {
            return;
        };
        let r = if ruta.is_dir() {
            std::fs::remove_dir_all(&ruta)
        } else {
            std::fs::remove_file(&ruta)
        };
        if let Err(e) = r {
            self.avisar(format!("No se pudo borrar: {e}"), Nivel::Error);
            return;
        }
        // Las pestañas de lo borrado se cierran (sus cambios sin guardar se pierden con el archivo).
        self.buffers
            .retain(|b| b.buf.ruta.as_ref().is_none_or(|r| !r.starts_with(&ruta)));
        if self.buffers.is_empty() {
            self.buffers
                .push(BufferAbierto::nuevo(Buffer::desde_texto("")));
        }
        self.activo = self.activo.min(self.buffers.len() - 1);
        self.explorador.reconstruir(&self.proyecto.raiz);
        self.refrescar_estructura();
        self.refrescar_git();
        self.avisar(
            format!("Borrado {}.", self.proyecto.relativa(&ruta)),
            Nivel::Ok,
        );
    }

    /// Pide el nombre de un archivo o carpeta nueva, partiendo de `dir`.
    pub(super) fn pedir_nuevo(&mut self, dir: &Path, carpeta: bool) {
        let mut texto = self.proyecto.relativa(dir);
        if !texto.is_empty() && !texto.ends_with('/') {
            texto.push('/');
        }
        self.modal = Some(Modal::NuevoArchivo { texto, carpeta });
    }

    /// Enter sobre una fila de la vista de proyecto: despliega módulos y corre objetivos.
    pub(super) fn activar_fila_proyecto(&mut self, fila: Option<FilaProyecto>, ejecutar: bool) {
        match fila {
            Some(f @ (FilaProyecto::Modulo(_) | FilaProyecto::TpSh)) => {
                self.vista_proyecto.alternar(&f, &self.proyecto.estructura)
            }
            Some(FilaProyecto::Objetivo(m, o)) if ejecutar => {
                let nombre = self.proyecto.estructura.modulos[m].objetivos[o]
                    .nombre
                    .clone();
                self.correr_objetivo(m, &nombre);
            }
            Some(FilaProyecto::ComandoTp(i)) if ejecutar => self.correr_tp(i),
            _ => {}
        }
    }
}
