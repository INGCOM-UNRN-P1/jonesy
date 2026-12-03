//! Plugins e integraciones: análisis en vivo, traducciones, acciones y formateo. (N-JONESY-02)

use super::*;

impl App {
    /// ripley, extensiones nativas y plugins Python tras guardar.
    /// Relanza el servicio de plugins Python (después de agregar o editar uno).
    pub fn recargar_plugins(&mut self) {
        let permitidos = self.proyecto.config.examen.plugins_permitidos.clone();
        let sup = Supervisor::nuevo(
            &self.proyecto.dir_estado().join("plugins"),
            self.examen.is_some().then_some(permitidos.as_slice()),
        );
        self.comandos_plugins.clear();
        let dir = self.proyecto.dir_estado().join("plugins");
        self.diag_plugins.retain(|r, _| !r.starts_with(&dir));
        // Soltar el servicio anterior cierra su canal: su hilo termina y mata al worker.
        self.plugins = sup.hay_plugins().then(|| {
            let tx = self.tx.clone();
            Servicio::iniciar(sup, move |r| {
                let _ = tx.send(Aviso::Plugins(r));
            })
        });
        if let Some(p) = &self.plugins {
            p.pedir(PedidoPlugin::Comandos);
        }
    }

    /// Carga las integraciones (de fábrica, del usuario y del proyecto) y les aplica la
    /// configuración de `.jonesy.toml` (incluida la sección `[ripley]` de antes).
    pub fn cargar_integraciones(&mut self) {
        let (mut v, errores) = jonesy_core::integraciones::cargar(
            &self.proyecto.dir_estado(),
            &self.proyecto.config.integraciones,
        );
        let r = &self.proyecto.config.ripley;
        if let Some(x) = v.iter_mut().find(|x| x.nombre == "ripley") {
            if !r.activo {
                x.activa = false;
            }
            if !r.comando.trim().is_empty() && r.comando != "ripley" {
                x.binario = r
                    .comando
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
                x.comando = x.comando.replacen("ripley", &r.comando, 1);
                x.explicar = x.explicar.replacen("ripley", &r.comando, 1);
            }
        }
        self.integraciones = v;
        self.errores_integraciones = errores;
    }

    /// Las que corren: activas, con su binario instalado y permitidas en examen.
    pub fn integraciones_activas(
        &self,
    ) -> impl Iterator<Item = &jonesy_core::integraciones::Integracion> {
        let examen = self.examen.is_some();
        self.integraciones.iter().filter(move |x| {
            x.activa
                && (!examen || x.examen)
                && !self.integraciones_ausentes.contains(&x.nombre)
                && x.disponible()
        })
    }

    /// Algunas herramientas tardan varios segundos (ripley compila y aplica todas las
    /// reglas): si ya está analizando el archivo, se encola una sola repetición.
    pub(super) fn lanzar_integracion(&mut self, nombre: &str, ruta: &Path) {
        let en_curso = self.procesos.values().any(
            |t| matches!(t, Tarea::Integracion { nombre: n, archivo } if n == nombre && archivo == ruta),
        );
        if en_curso {
            self.integraciones_pendientes
                .insert((nombre.to_string(), ruta.to_path_buf()));
            return;
        }
        let Some(x) = self.integraciones.iter().find(|x| x.nombre == nombre) else {
            return;
        };
        let modulo = self
            .proyecto
            .estructura
            .modulo_de(ruta)
            .map(|m| m.dir.clone());
        let cmd = jonesy_core::integraciones::expandir(
            &x.comando,
            &self.proyecto.raiz,
            Some(ruta),
            modulo.as_deref(),
            None,
        );
        self.lanzar(
            &cmd,
            Tarea::Integracion {
                nombre: nombre.to_string(),
                archivo: ruta.to_path_buf(),
            },
        );
    }

    pub(super) fn fin_integracion(
        &mut self,
        nombre: String,
        archivo: PathBuf,
        codigo: Option<i32>,
        salida: String,
    ) {
        if codigo == Some(127) {
            // No está instalada (o el comando configurado no existe): no se insiste.
            self.integraciones_ausentes.insert(nombre);
            return;
        }
        if self
            .integraciones_pendientes
            .remove(&(nombre.clone(), archivo.clone()))
        {
            // Se guardó de nuevo mientras analizaba: este resultado ya es viejo.
            self.lanzar_integracion(&nombre, &archivo);
            return;
        }
        let Some(x) = self
            .integraciones
            .iter()
            .find(|x| x.nombre == nombre)
            .cloned()
        else {
            return;
        };
        match jonesy_core::integraciones::interpretar(&x, &salida, &archivo, &self.proyecto.raiz) {
            Ok(d) => {
                self.diag_herramientas.insert((nombre, archivo), d);
            }
            Err(e) => {
                self.diag_herramientas.remove(&(nombre.clone(), archivo));
                self.avisar(
                    format!("{nombre}: no se pudo leer su salida ({e})."),
                    Nivel::Aviso,
                );
            }
        }
    }

    /// Mientras se escribe: tras una pausa, el buffer sin guardar va por la entrada estándar
    /// a las integraciones con `en_vivo` (gaff), que no marcan la línea del cursor ni lo que
    /// todavía no está cerrado. Sus hallazgos reemplazan a los del último guardado.
    pub(super) fn analizar_en_vivo(&mut self) {
        if self.proyecto.config.integraciones.en_vivo == Some(false) || self.examen_en_pausa() {
            return;
        }
        let Some(ruta) = self.activo_ruta() else {
            return;
        };
        let b = self.buf();
        if !b.buf.modificado() || b.hex.is_some() || b.ultimo_cambio.elapsed() < DEBOUNCE_VIVO {
            return;
        }
        let version = b.buf.version;
        if self.analizado_en_vivo.get(&ruta) == Some(&version)
            || self
                .procesos
                .values()
                .any(|t| matches!(t, Tarea::EnVivo { archivo, .. } if *archivo == ruta))
        {
            return;
        }
        let integraciones: Vec<(String, String)> = self
            .integraciones_activas()
            .filter(|x| {
                !x.en_vivo.is_empty()
                    && x.aplica_a(&ruta)
                    && !self.en_vivo_rotas.contains(&x.nombre)
            })
            .map(|x| (x.nombre.clone(), x.en_vivo.clone()))
            .collect();
        if integraciones.is_empty() {
            return;
        }
        let linea = b.buf.linea_columna().0 + 1;
        let texto = b.buf.contenido();
        self.analizado_en_vivo.insert(ruta.clone(), version);
        let modulo = self
            .proyecto
            .estructura
            .modulo_de(&ruta)
            .map(|m| m.dir.clone());
        for (nombre, plantilla) in integraciones {
            let cmd = jonesy_core::integraciones::expandir(
                &plantilla.replace("{linea}", &linea.to_string()),
                &self.proyecto.raiz,
                Some(&ruta),
                modulo.as_deref(),
                None,
            );
            self.lanzar_con_entrada(
                &cmd,
                Tarea::EnVivo {
                    nombre,
                    archivo: ruta.clone(),
                    version,
                },
                &[],
                Some(texto.clone()),
            );
        }
    }

    /// Estructura del C del buffer activo sin compilar (llaves, paréntesis y corchetes que no
    /// cierran o sobran, cadenas y comentarios abiertos): al abrirlo y tras la misma pausa que
    /// el análisis en vivo, sin marcar la línea que se está escribiendo. Va a Problemas como
    /// `jonesy`, así que Alt+N la recorre.
    pub(super) fn revisar_estructura(&mut self) {
        if self.proyecto.config.integraciones.en_vivo == Some(false) || self.examen_en_pausa() {
            return;
        }
        let Some(ruta) = self.activo_ruta() else {
            return;
        };
        let b = self.buf();
        if b.buf.lenguaje != Lenguaje::C || b.hex.is_some() {
            return;
        }
        let version = b.buf.version;
        if self.estructura_revisada.get(&ruta) == Some(&version)
            || (b.buf.modificado() && b.ultimo_cambio.elapsed() < DEBOUNCE_VIVO)
        {
            return;
        }
        let cursor = b.buf.modificado().then(|| b.buf.linea_columna().0 + 1);
        let diags = jonesy_core::sintaxis::revisar_archivo(&b.buf.contenido(), &ruta, cursor);
        self.estructura_revisada.insert(ruta.clone(), version);
        let clave = (jonesy_core::sintaxis::HERRAMIENTA.to_string(), ruta);
        if diags.is_empty() {
            self.diag_herramientas.remove(&clave);
        } else {
            self.diag_herramientas.insert(clave, diags);
        }
    }

    /// Cuánto falta para la próxima revisión de estructura del buffer activo.
    pub(super) fn espera_estructura(&self) -> Option<Duration> {
        let ruta = self.activo_ruta()?;
        let b = self.buf();
        let pendiente = b.buf.lenguaje == Lenguaje::C
            && self.estructura_revisada.get(&ruta) != Some(&b.buf.version)
            && self.proyecto.config.integraciones.en_vivo != Some(false);
        pendiente.then(|| DEBOUNCE_VIVO.saturating_sub(b.ultimo_cambio.elapsed()))
    }

    /// Cuánto falta para el próximo análisis en vivo del buffer activo (None si no hay uno
    /// pendiente).
    pub(super) fn espera_en_vivo(&self) -> Option<Duration> {
        let ruta = self.activo_ruta()?;
        let b = self.buf();
        let pendiente = b.buf.modificado()
            && self.analizado_en_vivo.get(&ruta) != Some(&b.buf.version)
            && self.proyecto.config.integraciones.en_vivo != Some(false)
            && self.integraciones_activas().any(|x| {
                !x.en_vivo.is_empty()
                    && x.aplica_a(&ruta)
                    && !self.en_vivo_rotas.contains(&x.nombre)
            });
        pendiente.then(|| DEBOUNCE_VIVO.saturating_sub(b.ultimo_cambio.elapsed()))
    }

    pub(super) fn fin_en_vivo(
        &mut self,
        nombre: String,
        archivo: PathBuf,
        version: u64,
        codigo: Option<i32>,
        salida: String,
    ) {
        if codigo == Some(127) {
            self.integraciones_ausentes.insert(nombre);
            return;
        }
        // Si siguió escribiendo, el próximo análisis trae lo vigente.
        let vigente = self
            .buffers
            .iter()
            .any(|b| b.buf.ruta.as_deref() == Some(archivo.as_path()) && b.buf.version == version);
        let Some(x) = self
            .integraciones
            .iter()
            .find(|x| x.nombre == nombre)
            .cloned()
        else {
            return;
        };
        match jonesy_core::integraciones::interpretar(&x, &salida, &archivo, &self.proyecto.raiz) {
            Ok(d) if vigente => {
                self.diag_herramientas.insert((nombre, archivo), d);
            }
            Ok(_) => {}
            Err(_) => {
                self.en_vivo_rotas.insert(nombre.clone());
                self.avisar(
                    format!("{nombre} no puede analizar mientras escribís (¿una versión anterior a --stdin?): sigue al guardar."),
                    Nivel::Aviso,
                );
            }
        }
    }

    /// La integración activa que traduce la salida del compilador (daedalus) o la de un
    /// programa con sanitizers (tetsuo).
    pub(super) fn traductora(
        &self,
        sanitizers: bool,
    ) -> Option<jonesy_core::integraciones::Integracion> {
        self.integraciones_activas()
            .find(|x| {
                if sanitizers {
                    !x.traducir_sanitizers.is_empty()
                } else {
                    !x.traducir_compilacion.is_empty()
                }
            })
            .cloned()
    }

    /// Escribe `texto` en el estado del proyecto y lanza el `traducir_*` de `x` sobre él.
    pub(super) fn lanzar_traduccion(
        &mut self,
        x: &jonesy_core::integraciones::Integracion,
        sanitizers: bool,
        texto: &str,
    ) -> bool {
        let dir = self.proyecto.dir_estado();
        let _ = std::fs::create_dir_all(&dir);
        let archivo = dir.join(if sanitizers {
            "salida-sanitizers.txt"
        } else {
            "salida-compilacion.txt"
        });
        if std::fs::write(&archivo, texto).is_err() {
            return false;
        }
        let plantilla = if sanitizers {
            &x.traducir_sanitizers
        } else {
            &x.traducir_compilacion
        };
        let activo = self.activo_ruta();
        let cmd = jonesy_core::integraciones::expandir(
            &plantilla.replace(
                "{salida}",
                &jonesy_core::proyecto::shell_quote(&archivo.to_string_lossy()),
            ),
            &self.proyecto.raiz,
            activo.as_deref(),
            None,
            None,
        );
        let analizado = activo.unwrap_or_else(|| self.proyecto.raiz.clone());
        self.lanzar(
            &cmd,
            Tarea::Traducir {
                integracion: x.nombre.clone(),
                sanitizers,
                analizado,
                compilacion: self.compilaciones,
                texto: if sanitizers {
                    texto.to_string()
                } else {
                    String::new()
                },
            },
        );
        true
    }

    /// La compilación falló: su salida va a `traducir_compilacion` (daedalus translate
    /// --primer-error), sin compilar de nuevo, para explicar el error que causa los demás.
    pub(super) fn traducir_compilacion(&mut self, salida: &str) {
        if let Some(x) = self.traductora(false) {
            self.lanzar_traduccion(&x, false, salida);
        }
    }

    /// Suma la explicación traducida a los errores de gcc de la misma línea: el resumen
    /// (al final de la línea y en Problemas) si el catálogo de jonesy no lo reconoció, y el
    /// porqué para F1.
    pub(super) fn fin_traducir_compilacion(
        &mut self,
        integracion: &str,
        analizado: &Path,
        salida: &str,
    ) {
        let Some(x) = self
            .integraciones
            .iter()
            .find(|x| x.nombre == integracion)
            .cloned()
        else {
            return;
        };
        // Sin traducción (la herramienta falló) quedan los errores de gcc como estaban.
        let Ok(traducidos) =
            jonesy_core::integraciones::traduccion(&x, salida, analizado, &self.proyecto.raiz)
        else {
            return;
        };
        for t in traducidos {
            let Some(d) = self.diag_compilador.iter_mut().find(|d| {
                d.origen == jonesy_core::Origen::Compilador
                    && d.linea == t.linea
                    && d.archivo.as_deref().map(jonesy_core::canonica) == t.archivo
            }) else {
                continue;
            };
            d.explicacion = Some(markdown_traduccion(&t, &d.mensaje));
            if d.resumen.is_none() {
                d.resumen = Some(t.mensaje.clone());
            }
            d.categoria = d.categoria.take().or(t.categoria);
            d.enlace = d.enlace.take().or(t.enlace);
            d.sugerencia = d.sugerencia.take().or(t.sugerencia);
        }
    }

    /// Acciones de las integraciones activas que aplican al archivo activo:
    /// (integración, índice de la acción, título).
    pub fn acciones_disponibles(&self) -> Vec<(String, usize, String)> {
        let Some(ruta) = self.activo_ruta() else {
            return vec![];
        };
        let examen = self.examen.is_some();
        self.integraciones_activas()
            .flat_map(|x| {
                x.acciones
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.aplica_a(x, &ruta) && (!examen || a.permitida_en_examen()))
                    .map(|(n, a)| (x.nombre.clone(), n, a.titulo.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Corre una acción de una herramienta (Alt+H) sobre el archivo activo.
    pub fn correr_accion_herramienta(&mut self, integracion: &str, n: usize) {
        use jonesy_core::integraciones::Modo;
        let Some(ruta) = self.activo_ruta() else {
            self.avisar("Abrí un archivo para usar las herramientas.", Nivel::Aviso);
            return;
        };
        let Some(x) = self
            .integraciones
            .iter()
            .find(|x| x.nombre == integracion)
            .cloned()
        else {
            return;
        };
        let Some(a) = x.acciones.get(n).cloned() else {
            return;
        };
        if self.examen.is_some() && !a.permitida_en_examen() {
            self.avisar(
                format!("«{}» no está permitida en modo examen.", a.titulo),
                Nivel::Aviso,
            );
            return;
        }
        if a.modo == Modo::Recargar && self.buf().buf.solo_lectura {
            self.avisar("Archivo de solo lectura.", Nivel::Aviso);
            return;
        }
        // Las herramientas leen el archivo del disco.
        self.guardar_todo();
        // Lo que haya creado se avisa al terminar, corra donde corra (panel, terminal, visor).
        self.archivos_antes = Some((
            integracion.to_string(),
            crate::navegador::archivos_del_proyecto(&self.proyecto.raiz),
        ));
        let modulo = self
            .proyecto
            .estructura
            .modulo_de(&ruta)
            .map(|m| m.dir.clone());
        let cmd = jonesy_core::integraciones::expandir(
            &a.comando,
            &self.proyecto.raiz,
            Some(&ruta),
            modulo.as_deref(),
            None,
        );
        self.tel(TelemetryEvent::CommandExec {
            command: format!("{integracion}: {}", a.titulo),
            exit_code: None,
        });
        match a.modo {
            Modo::Terminal => self.correr_en_deck(cmd),
            Modo::Panel => self.correr_en_panel(cmd),
            Modo::Visor | Modo::Recargar | Modo::Diagnosticos => {
                self.avisar(format!("{}…", a.titulo), Nivel::Info);
                self.lanzar(
                    &cmd,
                    Tarea::AccionHerramienta {
                        integracion: integracion.to_string(),
                        titulo: a.titulo,
                        archivo: ruta,
                        modo: a.modo,
                    },
                );
            }
        }
    }

    pub(super) fn fin_accion_herramienta(
        &mut self,
        integracion: String,
        titulo: String,
        archivo: PathBuf,
        modo: jonesy_core::integraciones::Modo,
        codigo: Option<i32>,
        salida: String,
    ) {
        use jonesy_core::integraciones::Modo;
        match modo {
            Modo::Recargar => {
                if codigo != Some(0) {
                    let detalle = salida
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("")
                        .to_string();
                    self.avisar(format!("{titulo}: falló ({detalle})"), Nivel::Error);
                    return;
                }
                self.recargar_desde_disco(&archivo, &titulo);
            }
            Modo::Diagnosticos => {
                let Some(x) = self
                    .integraciones
                    .iter()
                    .find(|x| x.nombre == integracion)
                    .cloned()
                else {
                    return;
                };
                match jonesy_core::integraciones::interpretar(
                    &x,
                    &salida,
                    &archivo,
                    &self.proyecto.raiz,
                ) {
                    Ok(d) => {
                        let n = d.len();
                        self.diag_herramientas.insert((integracion, archivo), d);
                        self.panel_inferior = true;
                        self.pestana = Pestana::Problemas;
                        self.avisar(
                            format!("{titulo}: {n} hallazgo(s)."),
                            if n == 0 { Nivel::Ok } else { Nivel::Aviso },
                        );
                    }
                    Err(e) => self.avisar(format!("{titulo}: {e}"), Nivel::Error),
                }
            }
            _ => {
                let ancho = self.tam.0.saturating_sub(8).clamp(40, 120);
                let mut lineas = crate::vt::ansi_a_lineas(&salida, ancho);
                if lineas.is_empty() {
                    lineas.push(Line::from(format!(
                        "(sin salida; código {})",
                        codigo.map(|c| c.to_string()).unwrap_or("?".into())
                    )));
                }
                self.modal = Some(Modal::Visor {
                    titulo,
                    lineas,
                    desplazamiento: 0,
                });
            }
        }
    }

    /// Autoformato del buffer activo: se escribe una copia junto al archivo (para que el
    /// formateador encuentre su .clang-format), se formatea en segundo plano y el resultado
    /// se aplica como una edición (se puede deshacer con Ctrl+Z).
    pub(super) fn formatear(&mut self) {
        let b = &self.buf().buf;
        let Some(ruta) = b.ruta.clone() else {
            self.avisar("Guardá el archivo antes de formatearlo.", Nivel::Aviso);
            return;
        };
        if b.solo_lectura {
            self.avisar("Archivo de solo lectura.", Nivel::Aviso);
            return;
        }
        let configurado = !self.proyecto.config.formato.comando.trim().is_empty();
        if b.lenguaje != Lenguaje::C && !configurado {
            self.avisar(
                "El autoformato es para archivos .c y .h (o configurá [formato] comando).",
                Nivel::Aviso,
            );
            return;
        }
        if self
            .procesos
            .values()
            .any(|t| matches!(t, Tarea::Formatear { .. }))
        {
            return;
        }
        let nombre = ruta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let temporal = ruta.with_file_name(format!(".jonesy-fmt-{nombre}"));
        if let Err(e) = std::fs::write(&temporal, b.contenido()) {
            self.avisar(
                format!("No se pudo preparar el formateo: {e}"),
                Nivel::Error,
            );
            return;
        }
        let version = b.version;
        let Some(cmd) = self
            .proyecto
            .comando_formato(&self.proyecto.relativa(&temporal))
        else {
            let _ = std::fs::remove_file(&temporal);
            self.avisar(
                "No encontré gaff ni clang-format: instalalos o configurá [formato] comando.",
                Nivel::Aviso,
            );
            return;
        };
        self.lanzar(
            &cmd,
            Tarea::Formatear {
                archivo: ruta,
                temporal,
                version,
            },
        );
    }

    pub(super) fn fin_formateo(
        &mut self,
        archivo: PathBuf,
        temporal: PathBuf,
        version: u64,
        codigo: Option<i32>,
        salida: String,
    ) {
        let formateado = std::fs::read_to_string(&temporal);
        let _ = std::fs::remove_file(&temporal);
        if codigo != Some(0) {
            let detalle = salida
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .to_string();
            self.avisar(format!("El formateador falló: {detalle}"), Nivel::Error);
            return;
        }
        let Ok(nuevo) = formateado else { return };
        let Some(i) = self
            .buffers
            .iter()
            .position(|b| b.buf.ruta.as_deref() == Some(archivo.as_path()))
        else {
            return;
        };
        if self.buffers[i].buf.version != version {
            self.avisar(
                "El archivo cambió mientras se formateaba: probá de nuevo.",
                Nivel::Aviso,
            );
            return;
        }
        if self.buffers[i].buf.contenido() == nuevo {
            self.avisar("El archivo ya estaba formateado.", Nivel::Info);
            return;
        }
        let anterior = self.activo;
        self.activo = i;
        let (l, c) = self.buf().buf.linea_columna();
        self.tel(TelemetryEvent::CommandExec {
            command: "autoformato".into(),
            exit_code: Some(0),
        });
        self.editar(|b| {
            let d = b.reemplazar_todo(&nuevo);
            let pos = b.linea_columna_a_pos(l, c);
            b.mover_a(pos, false);
            d
        });
        self.activo = anterior;
        self.avisar("Archivo formateado (Ctrl+Z lo deshace).", Nivel::Ok);
    }

    pub(super) fn al_plugin(&mut self, r: Respuesta) {
        match r {
            Respuesta::Diagnosticos { archivo, resultado } => match resultado {
                Ok(d) => {
                    let nativos = self.registro.diagnosticar(
                        &archivo,
                        &std::fs::read_to_string(&archivo).unwrap_or_default(),
                    );
                    self.diag_plugins
                        .insert(archivo, nativos.into_iter().chain(d).collect());
                }
                Err(jonesy_plugins::ErrorPlugin::SinPlugins) => {}
                Err(e) => self.avisar(format!("Plugins: {e}"), Nivel::Aviso),
            },
            Respuesta::ErroresPropios(d) => {
                let dir = self.proyecto.dir_estado().join("plugins");
                self.diag_plugins.retain(|r, _| !r.starts_with(&dir));
                if let Some(primero) = d.first() {
                    self.avisar(format!("{} (ver Problemas)", primero.mensaje), Nivel::Error);
                }
                for x in d {
                    if let Some(r) = x.archivo.clone() {
                        self.diag_plugins.entry(r).or_default().push(x);
                    }
                }
            }
            Respuesta::Comandos(Ok(c)) => self.comandos_plugins = c,
            Respuesta::Comandos(Err(_)) => {}
            Respuesta::Ejecutado { comando, resultado } => match resultado {
                Ok(t) => {
                    let ancho = self.tam.0.saturating_sub(8).clamp(40, 100);
                    self.modal = Some(Modal::Visor {
                        titulo: comando.titulo(),
                        lineas: markdown::renderizar(&t, ancho, &self.sim).lineas,
                        desplazamiento: 0,
                    });
                }
                Err(e) => self.avisar(format!("{}: {e}", comando.titulo()), Nivel::Error),
            },
        }
    }
}
