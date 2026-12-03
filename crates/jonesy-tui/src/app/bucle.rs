//! Bucle principal: espera, temporizadores, avisos, eventos y pegado. (N-JONESY-02)

use super::*;

impl App {
    pub fn bucle<B: ratatui::backend::Backend>(
        &mut self,
        term: &mut ratatui::Terminal<B>,
        rx: Receiver<Aviso>,
    ) -> anyhow::Result<()> {
        term.draw(|f| crate::dibujo::dibujar(f, self))?;
        let mut ultimo_dibujo = Instant::now();
        while !self.salir {
            let espera = self.proxima_espera();
            let primero = match rx.recv_timeout(espera) {
                Ok(a) => Some(a),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let mut solo_despertar = true;
            let hubo_evento = primero.is_some();
            if let Some(a) = primero {
                solo_despertar &= matches!(a, Aviso::Despertar);
                self.procesar(a);
                while let Ok(a) = rx.try_recv() {
                    solo_despertar &= matches!(a, Aviso::Despertar);
                    self.procesar(a);
                    if self.salir {
                        break;
                    }
                }
            }
            let antes = self.firma_visible();
            self.tic();
            if self.salir {
                break;
            }
            // Sin eventos y sin cambios visibles no se dibuja: ratatui reescribiría el
            // cursor igual y la terminal recibiría bytes en reposo (§10: 0 B/s).
            if !hubo_evento && self.firma_visible() == antes {
                continue;
            }
            // Coalescencia: la salida masiva del deck se dibuja a 60 FPS como máximo.
            if solo_despertar && hubo_evento {
                let desde = ultimo_dibujo.elapsed();
                if desde < Duration::from_millis(16) {
                    std::thread::sleep(Duration::from_millis(16) - desde);
                }
            }
            term.draw(|f| crate::dibujo::dibujar(f, self))?;
            ultimo_dibujo = Instant::now();
        }
        Ok(())
    }

    /// Resumen barato de lo que se ve en pantalla y puede cambiar sin eventos de entrada
    /// (temporizadores, sondeos, procesos): si no cambió, no se redibuja.
    pub fn firma_visible(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.mensaje
            .as_ref()
            .map(|(m, _, _)| m.clone())
            .hash(&mut h);
        self.git_estado
            .as_ref()
            .map(|e| (e.resumen(), e.entradas.len()))
            .hash(&mut h);
        format!("{:?}", self.estado_doc).hash(&mut h);
        self.modal.is_some().hash(&mut h);
        self.ultimo_fallo.map(|f| f.senal).hash(&mut h);
        self.procesos.len().hash(&mut h);
        self.diagnosticos().len().hash(&mut h);
        self.depuracion
            .as_ref()
            .map(|d| (d.estado.clone(), d.ubicacion.clone(), d.consola.len()))
            .hash(&mut h);
        format!("{:?}{:?}", self.vigiladas, self.valor_cursor).hash(&mut h);
        // El cronómetro del examen cambia cada segundo.
        if let Some(e) = self.examen.as_ref().filter(|e| !e.estado.entregado) {
            e.estado.restante_s(jonesy_core::ahora_unix()).hash(&mut h);
        }
        // Vista previa de Markdown pendiente de renderizar (debounce cumplido).
        if self.preview_markdown {
            let b = self.buf();
            (b.preview.as_ref().map(|p| p.0) != Some(b.buf.version)
                && b.ultimo_cambio.elapsed() >= DEBOUNCE_PREVIEW)
                .hash(&mut h);
        }
        h.finish()
    }

    pub(super) fn proxima_espera(&self) -> Duration {
        let mut espera = Duration::from_secs(60);
        if self.examen.as_ref().is_some_and(|e| !e.estado.entregado) {
            espera = espera.min(Duration::from_secs(1));
        }
        if self.repo.is_some() || self.comando_doc().is_some() || self.doc.is_some() {
            espera = espera.min(SONDEO_GIT);
        }
        if let Some((_, _, t)) = &self.mensaje {
            espera = espera.min(
                Duration::from_secs(6)
                    .saturating_sub(t.elapsed())
                    .max(Duration::from_millis(50)),
            );
        }
        if self.preview_markdown {
            let b = self.buf();
            if b.preview.as_ref().is_none_or(|p| p.0 != b.buf.version) {
                espera = espera.min(
                    DEBOUNCE_PREVIEW
                        .saturating_sub(b.ultimo_cambio.elapsed())
                        .max(Duration::from_millis(10)),
                );
            }
        }
        if let Some(t) = self.integraciones_programadas.values().min() {
            espera = espera.min(
                t.saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(10)),
            );
        }
        if let Some(t) = self.espera_en_vivo() {
            espera = espera.min(t.max(Duration::from_millis(10)));
        }
        if let Some(t) = self.espera_estructura() {
            espera = espera.min(t.max(Duration::from_millis(10)));
        }
        if !self.procesos.is_empty() || self.vigilar_programa {
            espera = espera.min(Duration::from_millis(500));
        }
        espera
    }

    /// Tareas periódicas tras cada lote de eventos.
    pub fn tic(&mut self) {
        // Compilar al guardar; no mientras se depura (el programa en gdb es el anterior).
        if std::mem::take(&mut self.compilar_tras_guardar)
            && self.compilar_al_guardar
            && self.depuracion.is_none()
        {
            self.compilar(Luego::Guardado);
        }
        if self.clonando.is_some() && !self.ejecucion.as_mut().is_some_and(|d| d.vivo()) {
            let destino = self.clonando.take().unwrap();
            if destino.join(".git").is_dir() {
                self.modal = Some(Modal::Confirmar {
                    titulo: "Repositorio clonado".into(),
                    mensaje: format!(
                        "Se clonó en {}. ¿Abrirlo como proyecto? (s/n)",
                        destino.display()
                    ),
                    que: Confirmacion::AbrirClonado,
                });
                self.proyecto_pendiente = Some(destino);
            } else {
                self.avisar(
                    "git clone no terminó bien: mirá la pestaña Ejecución.",
                    Nivel::Error,
                );
            }
        }
        // tp.sh add-lib/add-ex/sync cambian la estructura: se relee al terminar.
        if self.refrescar_estructura && !self.ejecucion.as_mut().is_some_and(|d| d.vivo()) {
            self.refrescar_estructura = false;
            self.refrescar_estructura();
        }
        let vencidas: Vec<(String, PathBuf)> = self
            .integraciones_programadas
            .iter()
            .filter(|(_, t)| Instant::now() >= **t)
            .map(|(k, _)| k.clone())
            .collect();
        for (nombre, archivo) in vencidas {
            self.integraciones_programadas
                .remove(&(nombre.clone(), archivo.clone()));
            self.lanzar_integracion(&nombre, &archivo);
        }
        self.analizar_en_vivo();
        self.revisar_estructura();
        if self.vigilar_programa && self.ejecucion.as_mut().is_some_and(|d| d.vivo()) {
            self.vigilar_cuelgue();
        }
        if self.informe_memoria.is_some() && !self.ejecucion.as_mut().is_some_and(|d| d.vivo()) {
            self.fin_memoria_interactiva();
        }
        if self.git_remoto.is_some() && !self.ejecucion.as_mut().is_some_and(|d| d.vivo()) {
            let op = self.git_remoto.take().unwrap();
            self.fin_git_remoto(op);
        }
        self.recordar_commit();
        self.tic_simulacro();
        if self.vigilar_programa && !self.ejecucion.as_mut().is_some_and(|d| d.vivo()) {
            self.vigilar_programa = false;
            self.vigia = None;
            if let Some(m) = self.medida_de_la_ejecucion() {
                self.avisar(m, Nivel::Info);
            }
            let codigo = self.ejecucion.as_mut().and_then(|d| d.codigo_salida());
            if let Some(f) = codigo.and_then(|c| jonesy_core::fallos::de_codigo_salida(c.into())) {
                if f.error {
                    self.ultimo_fallo = Some(f);
                    self.avisar(
                        format!("{} ({}). F5: ver la línea donde falló.", f.titulo, f.senal),
                        Nivel::Error,
                    );
                }
            }
        }
        self.tic_examen();
        self.sondear_git();
        self.eventos_gdb();
        self.pedir_valor_cursor();
        if self.mensaje.as_ref().is_some_and(|(_, n, t)| {
            t.elapsed() > Duration::from_secs(if *n == Nivel::Error { 12 } else { 6 })
        }) {
            self.mensaje = None;
        }
        // CursorMove con un mínimo de 200 ms entre registros.
        if self.telemetria.is_some() {
            let (l, c) = self.buf().buf.linea_columna();
            let id = self.id_buffer(self.activo);
            if (id.clone(), l, c) != self.ultimo_cursor
                && self.ultimo_cursor_registrado.elapsed() >= Duration::from_millis(200)
            {
                self.ultimo_cursor = (id.clone(), l, c);
                self.ultimo_cursor_registrado = Instant::now();
                self.tel(TelemetryEvent::CursorMove {
                    buffer_id: id,
                    line: l + 1,
                    col: c + 1,
                });
            }
        }
    }

    pub fn procesar(&mut self, a: Aviso) {
        match a {
            Aviso::Terminal(ev) => self.evento(ev),
            Aviso::Despertar => {}
            Aviso::Proceso(s) => self.al_proceso(s),
            Aviso::Plugins(r) => self.al_plugin(r),
            Aviso::Casos(resultados) => {
                let total = resultados.len();
                let con = resultados.iter().filter(|r| r.coincide.is_some()).count();
                let bien = resultados
                    .iter()
                    .filter(|r| r.coincide == Some(true))
                    .count();
                self.avisar(
                    format!(
                        "Casos: {bien} de {con} coinciden con la salida esperada ({total} en total)."
                    ),
                    if bien == con { Nivel::Ok } else { Nivel::Error },
                );
                self.modal = Some(Modal::Casos { resultados, sel: 0 });
            }
            Aviso::Catalogo(reglas) => {
                self.cargando_catalogo = false;
                self.catalogo = Some(reglas);
                if let Some(p) = self.pendiente_catalogo.take() {
                    self.resolver_pendiente_catalogo(p);
                }
            }
            Aviso::ConteoMemoria(r) => match r {
                Ok(md) => {
                    let ancho = self.tam.0.saturating_sub(10).clamp(40, 110);
                    self.glosario_visor.clear();
                    self.modal = Some(Modal::Visor {
                        titulo: "Memoria por función".into(),
                        lineas: markdown::renderizar(&md, ancho, &self.sim).lineas,
                        desplazamiento: 0,
                    });
                }
                Err(e) => self.avisar(e, Nivel::Error),
            },
            Aviso::Doctor(texto) => {
                let ancho = self.tam.0.saturating_sub(10).clamp(40, 110);
                self.modal = Some(Modal::Visor {
                    titulo: "Diagnóstico del entorno".into(),
                    lineas: markdown::renderizar(&texto, ancho, &self.sim).lineas,
                    desplazamiento: 0,
                });
            }
            Aviso::Reporte(texto) => self.mostrar_reporte(texto),
            Aviso::Senal(s) => {
                self.finalizar(sistema::nombre_senal(s));
                self.salir = true;
            }
        }
    }

    pub fn evento(&mut self, ev: Event) {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.tecla(k),
            Event::Mouse(m) => self.mouse(m),
            Event::Paste(t) => self.pegar(t),
            Event::Resize(w, h) => self.tam = (w, h),
            Event::FocusLost => {
                self.tel(TelemetryEvent::FocusChange {
                    panel: "terminal".into(),
                    focused: false,
                });
                if self.examen.is_some() && !self.examen_entregado() {
                    self.guardar_todo();
                }
            }
            Event::FocusGained => self.tel(TelemetryEvent::FocusChange {
                panel: "terminal".into(),
                focused: true,
            }),
            _ => {}
        }
    }

    pub(super) fn pegar(&mut self, t: String) {
        let t = t.replace("\r\n", "\n").replace('\r', "\n");
        match &mut self.modal {
            Some(
                Modal::Buscar { texto }
                | Modal::IrALinea { texto }
                | Modal::Argumentos { texto, .. }
                | Modal::NuevoArchivo { texto, .. }
                | Modal::GuardarComo { texto }
                | Modal::Renombrar { texto, .. }
                | Modal::RenombrarSimbolo { texto, .. }
                | Modal::CodigoPausa { texto }
                | Modal::Vigilar { texto }
                | Modal::RutaPreferencias { texto, .. }
                | Modal::Clonar {
                    url: texto,
                    campo: 0,
                    ..
                }
                | Modal::Clonar { destino: texto, .. }
                | Modal::Commit { mensaje: texto },
            ) => {
                texto.push_str(&t);
                return;
            }
            Some(
                Modal::Paleta { filtro, .. }
                | Modal::Abrir { filtro, .. }
                | Modal::AbrirProyecto { filtro, .. },
            ) => {
                filtro.push_str(t.lines().next().unwrap_or(""));
                return;
            }
            Some(_) => return,
            None => {}
        }
        match self.foco {
            Foco::Inferior => {
                let datos = format!("\x1b[200~{t}\x1b[201~");
                match self.pestana {
                    Pestana::Terminal => {
                        if let Some(d) = &mut self.terminal {
                            let _ = d.escribir(datos.as_bytes());
                        }
                    }
                    Pestana::Ejecucion => {
                        if let Some(d) = &mut self.ejecucion {
                            let _ = d.escribir(t.as_bytes());
                        }
                    }
                    Pestana::Depurador => {
                        if let Some(d) = &mut self.depuracion {
                            if d.foco_consola {
                                d.entrada.push_str(t.lines().next().unwrap_or(""));
                            } else {
                                if let Some(p) = &mut d.pty {
                                    let _ = p.escribir(t.as_bytes());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                if self.buf().buf.solo_lectura {
                    self.avisar("Archivo de solo lectura.", Nivel::Aviso);
                    return;
                }
                let id = self.id_buffer(self.activo);
                self.tel(TelemetryEvent::BracketedPaste {
                    buffer_id: id,
                    length: t.chars().count(),
                    content_hash: jonesy_core::sha256_hex(t.as_bytes()),
                });
                // Pegado literal: sin autoindentado (RF-7.2).
                self.editar(|b| b.insertar(&t));
                self.foco = Foco::Editor;
            }
        }
    }

    pub(super) fn registrar_tecla(&self, k: &KeyEvent) {
        if self.telemetria.is_none() {
            return;
        }
        // Los caracteres sueltos ya quedan en TextDelta; se registran teclas de control.
        if matches!(k.code, KeyCode::Char(_))
            && !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        let nombre = match k.code {
            KeyCode::Char(c) => c.to_string(),
            KeyCode::F(n) => format!("F{n}"),
            otro => format!("{otro:?}"),
        };
        self.tel(TelemetryEvent::KeyPress {
            key: nombre,
            modifiers: k.modifiers.bits(),
        });
    }
}
