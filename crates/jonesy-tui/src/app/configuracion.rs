//! Configuración y preferencias: filas del modal, aplicar cambios, exportar e importar. (N-JONESY-02)

use super::*;

impl App {
    /// Una ruta escrita por el usuario: `~` es el directorio personal y las relativas son
    /// del proyecto.
    pub(super) fn ruta_usuario_a_path(&self, texto: &str) -> PathBuf {
        let t = texto.trim();
        match (t.strip_prefix("~/"), std::env::var_os("HOME")) {
            (Some(resto), Some(h)) => PathBuf::from(h).join(resto),
            _ if Path::new(t).is_absolute() => PathBuf::from(t),
            _ => self.proyecto.raiz.join(t),
        }
    }

    /// Las preferencias que se ven ahora, con los manifiestos propios del usuario.
    pub(super) fn preferencias_actuales(&self) -> jonesy_core::preferencias::Preferencias {
        let s = Sesion {
            quickdoc_visible: self.quickdoc_visible,
            quickdoc_posicion: Some(self.quickdoc_posicion),
            preview_markdown: self.preview_markdown,
            compilar_al_guardar: self.compilar_al_guardar,
            paneles: Some(self.paneles),
            integraciones: self
                .integraciones
                .iter()
                .map(|x| (x.nombre.clone(), x.activa))
                .collect(),
            tema: Some(tema::actual().nombre().into()),
            ..Default::default()
        };
        jonesy_core::preferencias::desde_sesion(
            &s,
            jonesy_core::integraciones::dir_usuario().as_deref(),
        )
    }

    pub(super) fn exportar_preferencias(&mut self, ruta: &Path) {
        let p = self.preferencias_actuales();
        match jonesy_core::preferencias::escribir(&p, ruta) {
            Ok(()) => self.avisar(
                format!(
                    "Preferencias exportadas en {} ({}).",
                    ruta.display(),
                    p.resumen()
                ),
                Nivel::Ok,
            ),
            Err(e) => self.avisar(format!("No pude exportar: {e}"), Nivel::Error),
        }
    }

    pub(super) fn importar_preferencias(&mut self, ruta: &Path) {
        match jonesy_core::preferencias::importar(ruta) {
            Ok((p, escritos)) => {
                if !escritos.is_empty() {
                    self.aplicar_config(QueConfig::ReleerIntegraciones);
                }
                self.aplicar_preferencias(&p);
                self.guardar_sesion();
                let extra = if escritos.is_empty() {
                    String::new()
                } else {
                    format!(" Manifiestos instalados: {}.", escritos.join(", "))
                };
                self.avisar(
                    format!("Preferencias importadas: {}.{extra}", p.resumen()),
                    Nivel::Ok,
                );
            }
            Err(e) => self.avisar(format!("No pude importar: {e}"), Nivel::Error),
        }
    }

    /// Aplica preferencias importadas (o las del usuario, en un proyecto sin sesión).
    pub(super) fn aplicar_preferencias(&mut self, p: &jonesy_core::preferencias::Preferencias) {
        if let Some(t) = p.tema.as_deref().and_then(tema::Tema::de_nombre) {
            tema::usar(t);
        }
        if let Some(v) = p.quickdoc_visible {
            self.quickdoc_visible = v;
        }
        if let Some(v) = p.quickdoc_posicion {
            self.quickdoc_posicion = v;
        }
        if let Some(v) = p.preview_markdown {
            self.preview_markdown = v;
        }
        if let Some(v) = p.compilar_al_guardar {
            self.compilar_al_guardar = v;
        }
        if let Some(t) = p.paneles {
            self.paneles = t.acotar();
        }
        for (nombre, activa) in &p.integraciones {
            if let Some(x) = self.integraciones.iter_mut().find(|x| x.nombre == *nombre) {
                x.activa = *activa;
            }
        }
    }

    /// Filas de una solapa de Archivo → Configuración del entorno.
    pub fn filas_configuracion(&self, pestana: usize) -> Vec<FilaConfig> {
        let fila = |titulo: &str, valor: String, detalle: String, que| FilaConfig {
            titulo: titulo.to_string(),
            valor,
            detalle,
            que,
        };
        let examen = self.examen.is_some();
        match pestana {
            0 => {
                let mut v: Vec<FilaConfig> = self
                    .integraciones
                    .iter()
                    .enumerate()
                    .map(|(k, x)| {
                        let estado = if !x.disponible() {
                            "no instalada"
                        } else if examen && !x.examen {
                            "no en examen"
                        } else if x.activa {
                            "activa"
                        } else {
                            "apagada"
                        };
                        let cuando = match x.cuando {
                            jonesy_core::integraciones::Cuando::Guardar => "al guardar",
                            jonesy_core::integraciones::Cuando::Manual => "a mano",
                        };
                        fila(
                            &x.nombre,
                            estado.into(),
                            format!("{cuando} · {}", x.descripcion),
                            QueConfig::Integracion(k),
                        )
                    })
                    .collect();
                v.push(fila(
                    "Acciones de las herramientas para este archivo…",
                    "Alt+H".into(),
                    "gaff fix, tetsuo, motoko, hal…".into(),
                    QueConfig::Accion(Accion::Herramientas),
                ));
                v.push(fila(
                    "Releer los manifiestos",
                    String::new(),
                    "después de editar .jonesy/integraciones/*.toml".into(),
                    QueConfig::ReleerIntegraciones,
                ));
                v
            }
            1 => {
                let dir = self.proyecto.dir_estado().join("plugins");
                let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
                    .map(|it| {
                        it.filter_map(|e| e.ok().map(|e| e.path()))
                            .filter(|p| p.extension().is_some_and(|e| e == "py"))
                            .collect()
                    })
                    .unwrap_or_default();
                scripts.sort();
                let mut v: Vec<FilaConfig> = scripts
                    .into_iter()
                    .map(|p| {
                        let nombre = p
                            .file_stem()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let comandos = self
                            .comandos_plugins
                            .iter()
                            .filter(|c| c.plugin == nombre)
                            .count();
                        let errores = self.diag_plugins.get(&p).is_some_and(|d| !d.is_empty());
                        fila(
                            &format!("{nombre}.py"),
                            if errores {
                                "con errores".into()
                            } else {
                                "activo".into()
                            },
                            format!("{comandos} comando(s) en la paleta · Enter lo abre"),
                            QueConfig::Abrir(p),
                        )
                    })
                    .collect();
                if v.is_empty() {
                    v.push(fila(
                        "No hay plugins en .jonesy/plugins",
                        String::new(),
                        String::new(),
                        QueConfig::Nada,
                    ));
                }
                v.push(fila(
                    "Nuevo plugin…",
                    String::new(),
                    "desde una plantilla; guardarlo lo recarga".into(),
                    QueConfig::Accion(Accion::NuevoPlugin),
                ));
                v.push(fila(
                    "Recargar los plugins",
                    String::new(),
                    if examen {
                        "en examen sólo corren los firmados por la cátedra".into()
                    } else {
                        String::new()
                    },
                    QueConfig::Accion(Accion::RecargarPlugins),
                ));
                v
            }
            2 => {
                let activo = self.activo_ruta();
                let rel = activo
                    .as_deref()
                    .map(|a| self.proyecto.relativa(a))
                    .unwrap_or_else(|| "archivo.c".into());
                let compilar = self
                    .proyecto
                    .comando_compilar(activo.as_deref())
                    .unwrap_or_else(|| "(abrí un .c)".into());
                let formato = self
                    .proyecto
                    .comando_formato(&rel)
                    .unwrap_or_else(|| "ni gaff ni clang-format instalados".into());
                let origen = |configurado: bool| {
                    if configurado {
                        "de .jonesy.toml".to_string()
                    } else {
                        "predeterminado según el proyecto".to_string()
                    }
                };
                vec![
                    fila(
                        "Compilar (F6)",
                        compilar,
                        origen(!self.proyecto.config.compilar.comando.trim().is_empty()),
                        QueConfig::EditarConfig,
                    ),
                    fila(
                        "Autoformato",
                        formato,
                        origen(!self.proyecto.config.formato.comando.trim().is_empty()),
                        QueConfig::EditarConfig,
                    ),
                    fila(
                        "Editar .jonesy.toml…",
                        String::new(),
                        "banderas de gcc ([compilar] comando), formateador ([formato] comando)…"
                            .into(),
                        QueConfig::EditarConfig,
                    ),
                    fila(
                        "Editar .clang-format…",
                        String::new(),
                        "estilo de clang-format (si no usás gaff)".into(),
                        QueConfig::EditarClangFormat,
                    ),
                ]
            }
            _ => vec![
                fila(
                    "Tema",
                    tema::actual().nombre().into(),
                    "oscuro · claro · contraste · turbo (Turbo C++) · solarizado · fósforo · daltónico".into(),
                    QueConfig::Tema,
                ),
                fila(
                    "Quick-doc",
                    match self.quickdoc_posicion {
                        jonesy_core::PosicionDoc::Derecha => "a la derecha".into(),
                        jonesy_core::PosicionDoc::Inferior => "abajo".into(),
                    },
                    "Shift+F4".into(),
                    QueConfig::OrientacionDoc,
                ),
                fila(
                    "Tamaños de paneles…",
                    String::new(),
                    "también se arrastran con el mouse".into(),
                    QueConfig::Accion(Accion::TamanosPaneles),
                ),
                fila(
                    "Restablecer disposición de paneles",
                    String::new(),
                    "los tamaños de .jonesy.toml o los predeterminados".into(),
                    QueConfig::Accion(Accion::RestablecerPaneles),
                ),
                fila(
                    "Exportar mis preferencias…",
                    String::new(),
                    "tema, quick-doc, paneles, integraciones y manifiestos propios, a un .toml"
                        .into(),
                    QueConfig::Accion(Accion::ExportarPreferencias),
                ),
                fila(
                    "Importar preferencias…",
                    String::new(),
                    "las de otra máquina; también quedan para los proyectos nuevos".into(),
                    QueConfig::Accion(Accion::ImportarPreferencias),
                ),
            ],
        }
    }

    /// Aplica una fila de la configuración. Devuelve si la pantalla sigue abierta.
    pub(super) fn aplicar_config(&mut self, que: QueConfig) -> bool {
        match que {
            QueConfig::Integracion(k) => {
                if let Some(x) = self.integraciones.get_mut(k) {
                    x.activa = !x.activa;
                    if !x.activa {
                        let nombre = x.nombre.clone();
                        self.diag_herramientas.retain(|(h, _), _| *h != nombre);
                    }
                }
                true
            }
            QueConfig::ReleerIntegraciones => {
                let estado: Vec<(String, bool)> = self
                    .integraciones
                    .iter()
                    .map(|x| (x.nombre.clone(), x.activa))
                    .collect();
                self.cargar_integraciones();
                for (nombre, activa) in estado {
                    if let Some(x) = self.integraciones.iter_mut().find(|x| x.nombre == nombre) {
                        x.activa = activa;
                    }
                }
                self.integraciones_ausentes.clear();
                true
            }
            QueConfig::Tema => {
                tema::usar(tema::actual().siguiente());
                true
            }
            QueConfig::OrientacionDoc => {
                self.modal = None;
                self.accion(Accion::OrientacionQuickDoc);
                true
            }
            // Acciones que no abren otra pantalla: la configuración sigue abierta.
            QueConfig::Accion(a @ (Accion::RecargarPlugins | Accion::RestablecerPaneles)) => {
                self.accion(a);
                true
            }
            QueConfig::Accion(a) => {
                self.modal = None;
                self.accion(a);
                false
            }
            QueConfig::Abrir(p) => {
                self.modal = None;
                self.abrir_archivo(&p, true);
                false
            }
            QueConfig::EditarConfig => {
                if self.examen.is_some() {
                    self.avisar(
                        "En modo examen no se cambia la configuración del proyecto.",
                        Nivel::Aviso,
                    );
                    return true;
                }
                let ruta = self.proyecto.raiz.join(".jonesy.toml");
                if !ruta.exists() {
                    let _ =
                        std::fs::write(&ruta, include_str!("../../../../docs/ejemplo.jonesy.toml"));
                }
                self.modal = None;
                self.abrir_archivo(&ruta, true);
                self.avisar(
                    "Los cambios en .jonesy.toml se aplican al volver a abrir el proyecto.",
                    Nivel::Info,
                );
                false
            }
            QueConfig::EditarClangFormat => {
                let ruta = self.proyecto.raiz.join(".clang-format");
                if !ruta.exists() {
                    let _ = std::fs::write(
                        &ruta,
                        "# Estilo de clang-format (Editar → Autoformatear si no está gaff).\n\
                         BasedOnStyle: LLVM\n\
                         IndentWidth: 4\n\
                         BreakBeforeBraces: Linux\n\
                         AllowShortIfStatementsOnASingleLine: false\n\
                         ColumnLimit: 100\n",
                    );
                }
                self.modal = None;
                self.abrir_archivo(&ruta, true);
                false
            }
            QueConfig::Nada => true,
        }
    }
}
