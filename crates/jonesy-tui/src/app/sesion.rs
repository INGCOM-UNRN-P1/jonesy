//! Arranque, sesión, recuperación tras un corte, cambio de proyecto y salida. (N-JONESY-02)

use super::*;

impl App {
    pub fn nueva(op: Opciones, tx: Sender<Aviso>) -> App {
        let proyecto = Proyecto::abrir(&op.raiz);
        let sim = preparar_simbolos_y_tema(&op, &proyecto);
        let dir_estado = proyecto.dir_estado();
        let examen = op.examen.then(|| estado_examen(&proyecto, &dir_estado));
        let entregado = examen.as_ref().is_some_and(|e| e.estado.entregado);
        let telemetria = abrir_telemetria(&op, &dir_estado, entregado);
        let (plugins, rechazados) = iniciar_plugins(&op, &proyecto, &dir_estado, &tx);
        let repo = Repo::abrir(&proyecto.raiz);
        let consigna = leer_consigna(&proyecto);
        let mut app = App {
            sim,
            buffers: vec![],
            activo: 0,
            consigna_visible: consigna.is_some(),
            consigna,
            foco: Foco::Editor,
            pestana: Pestana::Problemas,
            panel_inferior: false,
            paneles: proyecto.config.interfaz.paneles.acotar(),
            navegador: None,
            explorador: Explorador::default(),
            vista_proyecto: VistaProyecto::default(),
            refrescar_estructura: false,
            opciones: op.clone(),
            doc: None,
            estado_doc: jonesy_core::documentacion::EstadoDoc::Ausente,
            doc_modificado: None,
            comando_doc: None,
            preferir_lado_a_lado: true,
            recuperables: vec![],
            borrar_pendiente: None,
            clonando: None,
            proyecto_pendiente: None,
            lateral: None,
            quickdoc_visible: true,
            quickdoc_posicion: proyecto.config.interfaz.quickdoc,
            vista: Vista::Codigo,
            preview_markdown: false,
            compilar_al_guardar: false,
            compilar_tras_guardar: false,
            recompilar_al_terminar: false,
            modal: None,
            mensaje: None,
            portapapeles: String::new(),
            busqueda: String::new(),
            diag_compilador: vec![],
            diag_herramientas: HashMap::new(),
            integraciones: vec![],
            errores_integraciones: vec![],
            diag_plugins: HashMap::new(),
            sel_problema: 0,
            sel_regla: 0,
            salida: vec![],
            titulo_salida: String::new(),
            salida_desplazamiento: 0,
            integraciones_ausentes: BTreeSet::new(),
            integraciones_pendientes: BTreeSet::new(),
            integraciones_programadas: HashMap::new(),
            compilaciones: 0,
            analizado_en_vivo: HashMap::new(),
            estructura_revisada: HashMap::new(),
            en_vivo_rotas: BTreeSet::new(),
            terminal: None,
            ejecucion: None,
            vigilar_programa: false,
            ultimo_fallo: None,
            historial_nav: vec![],
            esquema_sel: 0,
            busqueda_proyecto: None,
            sel_busqueda: 0,
            esquema_cache: None,
            inicio_pruebas: None,
            ultima_compilacion: None,
            ultimo_error: None,
            resultados_pruebas: HashMap::new(),
            vigiladas: vec![],
            valor_cursor: None,
            hover: None,
            atajos_usuario: vec![],
            descartar_pendiente: None,
            deckard: None,
            pistas_vistas: HashMap::new(),
            ultimas_pruebas: None,
            hasta_linea: None,
            git_remoto: None,
            maximizado: false,
            glosario_visor: vec![],
            catalogo: None,
            cargando_catalogo: false,
            pendiente_catalogo: None,
            simulacro: None,
            ultimo_recordatorio_commit: Instant::now(),
            depuracion: None,
            breakpoints: BTreeSet::new(),
            marcadores: BTreeSet::new(),
            entradas: HashMap::new(),
            argumentos: HashMap::new(),
            medida: None,
            informe_memoria: None,
            vigia: None,
            repo,
            git_estado: None,
            huella_explorador: Vec::new(),
            git_marca: None,
            ultimo_sondeo_git: Instant::now(),
            archivos_antes: None,
            git: PanelGit::default(),
            examen,
            telemetria,
            ultimo_cursor: (String::new(), usize::MAX, usize::MAX),
            ultimo_cursor_registrado: Instant::now(),
            registro: Registro::de_fabrica(),
            plugins,
            comandos_plugins: vec![],
            procesos: HashMap::new(),
            siguiente_id: 1,
            tx,
            areas: Areas::default(),
            zonas: Zonas::default(),
            tam: (80, 24),
            arrastre: None,
            ultimo_clic: None,
            esc_pendiente: None,
            desplazado_por_mouse: false,
            primera_pestana: 0,
            funciones_usuario: None,
            salir: false,
            inicio: Instant::now(),
            proyecto,
        };
        app.arrancar(&op);
        let (atajos, errores_atajos) = crate::atajos::cargar(&app.proyecto.config.atajos);
        app.atajos_usuario = atajos;
        app.aviso_inicial(entregado, rechazados, &errores_atajos);
        app
    }

    /// Lo que sigue a construir la app: integraciones, sesión anterior, consigna,
    /// recuperación, simulacro, bienvenida, documentación y git.
    fn arrancar(&mut self, op: &Opciones) {
        self.cargar_integraciones();
        self.restaurar_sesion(&op.archivos);
        self.consigna_de_deckard();
        self.ofrecer_recuperacion();
        if let Some(min) = op.simulacro.filter(|_| !op.examen) {
            self.empezar_simulacro(min);
        }
        // La primera vez (fuera del examen, y si no hay que recuperar nada antes).
        if op.bienvenida
            && !op.examen
            && self.modal.is_none()
            && !jonesy_core::sesion::bienvenida::vista()
        {
            self.mostrar_bienvenida();
        }
        self.cargar_doc();
        self.refrescar_git();
    }

    /// El primer aviso de la barra: error de configuración, examen entregado o en curso,
    /// plugins rechazados o atajos con errores.
    fn aviso_inicial(&mut self, entregado: bool, rechazados: usize, errores_atajos: &[String]) {
        if let Some(e) = self.proyecto.error_config.clone() {
            self.avisar(e, Nivel::Error);
        } else if entregado {
            self.avisar(
                "El examen ya fue entregado: los archivos quedan de solo lectura.",
                Nivel::Aviso,
            );
            for b in &mut self.buffers {
                b.buf.solo_lectura = true;
            }
        } else if rechazados > 0 {
            self.avisar(
                format!(
                    "Modo examen: {rechazados} plugin(s) sin firma de la cátedra no se cargaron."
                ),
                Nivel::Aviso,
            );
        } else if self.examen.is_some() {
            self.avisar(
                "Modo examen: la sesión se registra y se guarda automáticamente.",
                Nivel::Info,
            );
        } else if !errores_atajos.is_empty() {
            self.avisar(
                format!("[atajos] de .jonesy.toml: {}", errores_atajos.join("; ")),
                Nivel::Aviso,
            );
        }
    }

    pub(super) fn restaurar_sesion(&mut self, archivos: &[PathBuf]) {
        let dir = self.proyecto.dir_estado();
        if let Some(s) = Sesion::cargar(&dir) {
            for a in &s.archivos {
                let ruta = self.proyecto.raiz.join(&a.ruta);
                if ruta.is_file() && self.abrir_archivo(&ruta, false).is_some() {
                    let b = &mut self.buffers.last_mut().unwrap().buf;
                    b.cursor = a.cursor.min(b.largo());
                    b.desplazamiento = a.desplazamiento;
                }
            }
            self.activo = s.activo.min(self.buffers.len().saturating_sub(1));
            self.quickdoc_visible = s.quickdoc_visible;
            if let Some(p) = s.quickdoc_posicion {
                self.quickdoc_posicion = p;
            }
            self.vista = Vista::de_nombre(&s.vista_compacta);
            if let Some(p) = s.paneles {
                self.paneles = p.acotar();
            }
            self.navegador = s.izquierdo.as_deref().and_then(PestanaNav::de_nombre);
            if let Some(t) = s.tema.as_deref().and_then(tema::Tema::de_nombre) {
                tema::usar(t);
            }
            for rel in &s.expandidos {
                self.explorador
                    .expandidos
                    .insert(self.proyecto.raiz.join(rel));
            }
            self.pistas_vistas = s.pistas.iter().cloned().collect();
            for (nombre, activa) in &s.integraciones {
                if let Some(x) = self.integraciones.iter_mut().find(|x| x.nombre == *nombre) {
                    x.activa = *activa;
                }
            }
            self.preview_markdown = s.preview_markdown;
            self.compilar_al_guardar = s.compilar_al_guardar;
            for (rel, linea) in s.breakpoints {
                self.breakpoints
                    .insert((self.proyecto.raiz.join(rel), linea));
            }
            for (rel, linea) in s.marcadores {
                self.marcadores
                    .insert((self.proyecto.raiz.join(rel), linea));
            }
            for (clave, rel) in s.entradas {
                self.entradas.insert(clave, self.proyecto.raiz.join(rel));
            }
            self.argumentos.extend(s.argumentos);
        } else if let Some(p) = jonesy_core::preferencias::cargar_usuario() {
            self.aplicar_preferencias(&p);
        }
        for a in archivos {
            let ruta = if a.is_absolute() {
                a.clone()
            } else {
                std::env::current_dir().unwrap_or_default().join(a)
            };
            if let Some(i) = self.abrir_archivo(&ruta, true) {
                self.activo = i;
            }
        }
        if self.buffers.is_empty() {
            let raiz = self.proyecto.raiz.clone();
            // La solución modelo de deckard es del docente: nunca se abre por su cuenta.
            let candidatos: Vec<PathBuf> = self
                .proyecto
                .archivos(5000)
                .into_iter()
                .filter(|p| p.file_name().is_none_or(|n| n != "solucion.c"))
                .collect();
            let consigna = self.consigna.as_ref().map(|c| c.ruta.clone());
            let elegido = jonesy_core::deckard::leer(&raiz)
                .and_then(|e| jonesy_core::deckard::archivo_inicial(&e))
                .or_else(|| {
                    [raiz.join("main.c"), raiz.join("src/main.c")]
                        .into_iter()
                        .find(|p| p.is_file())
                })
                .or_else(|| {
                    candidatos
                        .iter()
                        .find(|p| p.file_name().is_some_and(|n| n == "main.c"))
                        .cloned()
                })
                .or_else(|| {
                    candidatos
                        .iter()
                        .find(|p| p.extension().is_some_and(|e| e == "c"))
                        .cloned()
                })
                .or_else(|| {
                    candidatos
                        .iter()
                        .find(|p| Some(*p) != consigna.as_ref())
                        .cloned()
                });
            if let Some(p) = elegido {
                self.abrir_archivo(&p, false);
            } else {
                self.buffers
                    .push(BufferAbierto::nuevo(Buffer::desde_texto("")));
            }
        }
    }

    pub fn guardar_sesion(&self) {
        let dir = self.proyecto.dir_estado();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let s = Sesion {
            archivos: self
                .buffers
                .iter()
                .filter_map(|b| {
                    let ruta = b.buf.ruta.as_ref()?;
                    Some(ArchivoAbierto {
                        ruta: self.proyecto.relativa(ruta),
                        cursor: b.buf.cursor,
                        desplazamiento: b.buf.desplazamiento,
                    })
                })
                .collect(),
            activo: self.activo,
            quickdoc_visible: self.quickdoc_visible,
            quickdoc_posicion: Some(self.quickdoc_posicion),
            vista_compacta: self.vista.nombre().into(),
            preview_markdown: self.preview_markdown,
            compilar_al_guardar: self.compilar_al_guardar,
            breakpoints: self
                .breakpoints
                .iter()
                .map(|(p, l)| (self.proyecto.relativa(p), *l))
                .collect(),
            marcadores: self
                .marcadores
                .iter()
                .map(|(p, l)| (self.proyecto.relativa(p), *l))
                .collect(),
            entradas: self
                .entradas
                .iter()
                .map(|(k, p)| (k.clone(), self.proyecto.relativa(p)))
                .collect(),
            argumentos: self
                .argumentos
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            paneles: Some(self.paneles),
            izquierdo: self.navegador.map(|p| p.nombre().to_string()),
            expandidos: self
                .explorador
                .expandidos
                .iter()
                .map(|p| self.proyecto.relativa(p))
                .collect(),
            integraciones: self
                .integraciones
                .iter()
                .map(|x| (x.nombre.clone(), x.activa))
                .collect(),
            tema: Some(tema::actual().nombre().into()),
            pistas: self
                .pistas_vistas
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
        };
        let _ = s.guardar(&dir);
    }

    /// Si quedaron copias de un corte (SIGHUP fuera del examen) distintas de los archivos,
    /// pregunta si restaurarlas (RF-6.3).
    pub(super) fn ofrecer_recuperacion(&mut self) {
        if self.examen.is_some() {
            return;
        }
        self.recuperables = jonesy_core::sesion::copias_recuperacion(
            &self.proyecto.dir_estado(),
            &self.proyecto.raiz,
        );
        if self.recuperables.is_empty() {
            return;
        }
        let nombres: Vec<String> = self
            .recuperables
            .iter()
            .map(|(a, _)| self.proyecto.relativa(a))
            .collect();
        self.modal = Some(Modal::Confirmar {
            titulo: "Recuperar cambios".into(),
            mensaje: format!(
                "La sesión anterior se cortó con cambios sin guardar en {}. ¿Recuperarlos? (s: se abren con esos cambios, sin guardar · n: se descartan)",
                nombres.join(", ")
            ),
            que: Confirmacion::Recuperar,
        });
    }

    /// Restaura (o descarta) las copias de recuperación y las borra.
    pub fn recuperar(&mut self, restaurar: bool) {
        let sesion = if restaurar {
            Sesion::cargar(&self.proyecto.dir_estado())
        } else {
            None
        };
        let activo = self.activo;
        for (archivo, copia) in std::mem::take(&mut self.recuperables) {
            if restaurar {
                if let (Ok(texto), Some(i)) = (
                    std::fs::read_to_string(&copia),
                    self.abrir_archivo(&archivo, true),
                ) {
                    self.activo = i;
                    let ruta = self.proyecto.relativa(&archivo);
                    let guardado = sesion
                        .as_ref()
                        .and_then(|s| s.archivos.iter().find(|a| a.ruta == ruta));
                    self.editar(|b| {
                        let delta = b.reemplazar_todo(&texto);
                        if let Some(a) = guardado {
                            // Al abrir el archivo de disco, el cursor pudo quedar recortado
                            // porque todavía faltaba restaurar el texto sin guardar.
                            b.cursor = a.cursor.min(b.largo());
                            b.desplazamiento = a.desplazamiento;
                        }
                        delta
                    });
                }
            }
            let _ = std::fs::remove_file(&copia);
        }
        if restaurar {
            if sesion.is_some() {
                self.cambiar_buffer(activo);
            }
            self.avisar(
                "Cambios recuperados: revisalos y guardá con Ctrl+S.",
                Nivel::Ok,
            );
        }
    }

    /// Cierra el proyecto actual (guarda sesión, sella la telemetría, termina procesos) y
    /// abre `raiz` con las mismas opciones de arranque.
    pub fn cambiar_proyecto(&mut self, raiz: PathBuf) {
        if self.examen.is_some() {
            self.avisar(
                "En modo examen no se puede cambiar de proyecto.",
                Nivel::Aviso,
            );
            return;
        }
        let raiz = jonesy_core::canonica(&raiz);
        if !raiz.is_dir() {
            self.avisar(
                format!("No existe el directorio {}", raiz.display()),
                Nivel::Error,
            );
            return;
        }
        let sin_guardar = self.buffers.iter().filter(|b| b.buf.modificado()).count();
        self.finalizar("cambio de proyecto");
        let op = Opciones {
            raiz: raiz.clone(),
            archivos: vec![],
            bienvenida: false,
            ..self.opciones.clone()
        };
        let tam = self.tam;
        *self = App::nueva(op, self.tx.clone());
        self.tam = tam;
        jonesy_core::sesion::recientes::registrar(&raiz);
        let aviso = if sin_guardar > 0 {
            format!("Proyecto {} abierto. Los cambios sin guardar quedaron en .jonesy/recuperacion del anterior.", raiz.display())
        } else {
            format!("Proyecto {} abierto.", raiz.display())
        };
        self.avisar(aviso, Nivel::Ok);
    }

    /// `git clone` en el deck (para que funcionen credenciales y SSH); al terminar se
    /// ofrece abrir el repositorio.
    pub(super) fn clonar(&mut self, url: &str, destino: &str) {
        let url = url.trim();
        if url.is_empty() {
            self.avisar("Falta la URL del repositorio.", Nivel::Aviso);
            return;
        }
        let Some(base) = expandir_ruta(destino, &self.proyecto.raiz) else {
            self.avisar("Falta la carpeta de destino.", Nivel::Aviso);
            return;
        };
        let carpeta = base.join(nombre_de_repo(url));
        if carpeta.exists() {
            self.avisar(format!("Ya existe {}", carpeta.display()), Nivel::Aviso);
            return;
        }
        let q = jonesy_core::proyecto::shell_quote;
        let cmd = format!("git clone {} {}", q(url), q(&carpeta.to_string_lossy()));
        self.clonando = Some(carpeta);
        self.correr_en_deck(cmd);
    }

    /// Guarda (examen) o deja copias de recuperación, sella la telemetría y la sesión.
    pub fn finalizar(&mut self, razon: &str) {
        if self.examen.is_some() && !self.examen_entregado() {
            self.guardar_todo();
        } else {
            let dir = self.proyecto.dir_estado();
            for b in &self.buffers {
                if let (true, Some(ruta)) = (b.buf.modificado(), &b.buf.ruta) {
                    let destino =
                        jonesy_core::sesion::ruta_recuperacion(&dir, &self.proyecto.relativa(ruta));
                    if let Some(p) = destino.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    let _ = jonesy_core::buffer::guardar_atomico(
                        &destino,
                        b.buf.contenido().as_bytes(),
                    );
                }
            }
        }
        self.guardar_sesion();
        if let Some(d) = &mut self.depuracion {
            d.gdb.terminar();
        }
        if let Some(t) = self.telemetria.take() {
            t.registrar(TelemetryEvent::SessionEnd {
                reason: razon.into(),
            });
            if let Err(e) = t.cerrar() {
                eprintln!("No se pudo cerrar la bitácora: {e}");
            }
        }
    }

    pub(super) fn pedir_salida(&mut self) {
        let sin_guardar: Vec<String> = self
            .buffers
            .iter()
            .filter(|b| b.buf.modificado())
            .map(|b| b.buf.nombre())
            .collect();
        if sin_guardar.is_empty() || self.examen.is_some() {
            self.salir = true;
        } else {
            self.modal = Some(Modal::Confirmar {
                titulo: "Salir".into(),
                mensaje: format!(
                    "Hay cambios sin guardar en {}. ¿Salir sin guardar? (s/n)",
                    sin_guardar.join(", ")
                ),
                que: Confirmacion::Salir,
            });
        }
    }
}

/// Elige los símbolos (Unicode o ASCII) y aplica el tema y la profundidad de color.
fn preparar_simbolos_y_tema(op: &Opciones, proyecto: &Proyecto) -> Simbolos {
    let ascii = op.ascii || proyecto.config.interfaz.ascii || !tema::locale_utf8();
    let sim = if ascii {
        Simbolos::ascii()
    } else {
        Simbolos::unicode()
    };
    tema::usar(tema::Tema::de_nombre(&proyecto.config.interfaz.tema).unwrap_or(tema::Tema::Oscuro));
    tema::usar_profundidad(jonesy_core::colores::detectar_entorno(
        &proyecto.config.interfaz.colores,
    ));
    sim
}

/// El estado del examen guardado, o uno nuevo que empieza ahora.
fn estado_examen(proyecto: &Proyecto, dir_estado: &Path) -> EstadoExamenUi {
    let estado = EstadoExamen::cargar(dir_estado).unwrap_or_else(|| {
        let estado = EstadoExamen {
            inicio_unix: jonesy_core::ahora_unix(),
            duracion_min: proyecto.config.examen.duracion_min,
            ..Default::default()
        };
        let _ = estado.guardar(dir_estado);
        estado
    });
    EstadoExamenUi {
        estado,
        avisos_dados: BTreeSet::new(),
        ultimo_autoguardado: Instant::now(),
        entregando: false,
    }
}

/// La bitácora (examen o `--telemetria`), salvo con el examen ya entregado.
fn abrir_telemetria(op: &Opciones, dir_estado: &Path, entregado: bool) -> Option<Telemetria> {
    let telemetria = if (op.examen || op.telemetria) && !entregado {
        Telemetria::abrir_reintentable(dir_estado.join("telemetry.log")).ok()
    } else {
        None
    };
    if let Some(t) = &telemetria {
        t.registrar(TelemetryEvent::SessionStart {
            user: jonesy_core::usuario(),
            exam_mode: op.examen,
        });
    }
    telemetria
}

/// Lanza el servicio de plugins (en examen, sólo los firmados). Devuelve también cuántos
/// se rechazaron.
fn iniciar_plugins(
    op: &Opciones,
    proyecto: &Proyecto,
    dir_estado: &Path,
    tx: &Sender<Aviso>,
) -> (Option<Servicio>, usize) {
    let permitidos = proyecto.config.examen.plugins_permitidos.clone();
    let sup = Supervisor::nuevo(
        &dir_estado.join("plugins"),
        op.examen.then_some(permitidos.as_slice()),
    );
    let rechazados = sup.rechazados.len();
    let plugins = sup.hay_plugins().then(|| {
        let tx = tx.clone();
        Servicio::iniciar(sup, move |r| {
            let _ = tx.send(Aviso::Plugins(r));
        })
    });
    (plugins, rechazados)
}

/// La consigna del proyecto, si hay y se puede leer.
fn leer_consigna(proyecto: &Proyecto) -> Option<Consigna> {
    proyecto.consigna().and_then(|ruta| {
        let fuente = std::fs::read_to_string(&ruta).ok()?;
        Some(Consigna {
            ruta,
            fuente,
            doc: None,
            desplazamiento: 0,
            enlace: None,
        })
    })
}
