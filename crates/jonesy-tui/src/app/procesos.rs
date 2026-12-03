//! Fin de los procesos lanzados: despacho de cada `Tarea` según su resultado. (N-JONESY-02)

use super::*;

impl App {
    pub(super) fn al_proceso(&mut self, s: Salida) {
        match s {
            Salida::Linea { id, texto, error } => {
                if matches!(
                    self.procesos.get(&id),
                    Some(Tarea::Compilar { .. } | Tarea::Verificar { .. } | Tarea::Objetivo { .. })
                ) {
                    self.salida.push((texto, error));
                }
            }
            Salida::Fin { id, codigo, salida } => {
                let Some(t) = self.procesos.remove(&id) else {
                    return;
                };
                self.fin_proceso(t, codigo, salida);
                self.revisar_archivos_nuevos();
            }
        }
    }

    pub(super) fn fin_proceso(&mut self, t: Tarea, codigo: Option<i32>, salida: String) {
        match t {
            Tarea::Compilar { luego } => {
                let comando = self
                    .salida
                    .first()
                    .map(|l| l.0.trim_start_matches("$ ").to_string())
                    .unwrap_or_default();
                self.tel(TelemetryEvent::CommandExec {
                    command: comando,
                    exit_code: codigo,
                });
                self.diag_compilador = diagnostico::parsear_gcc(&salida, &self.proyecto.raiz);
                self.compilaciones += 1;
                let errores = self
                    .diag_compilador
                    .iter()
                    .filter(|d| d.severidad == Severidad::Error)
                    .count();
                if codigo != Some(0) && errores > 0 {
                    self.traducir_compilacion(&salida);
                }
                let advertencias = self.diag_compilador.len() - errores;
                self.ultima_compilacion = Some((
                    Instant::now(),
                    if codigo == Some(0) { 0 } else { errores.max(1) },
                ));
                let guardado = luego == Luego::Guardado;
                if std::mem::take(&mut self.recompilar_al_terminar) {
                    self.compilar_tras_guardar = true;
                }
                if let Some(s) = self.simulacro.as_mut().filter(|_| !guardado) {
                    s.compilaciones += 1;
                    if codigo != Some(0) {
                        s.con_errores += 1;
                    }
                }
                if codigo == Some(0) {
                    self.salida.push((
                        format!("[compilación correcta, {advertencias} advertencia(s)]"),
                        false,
                    ));
                    self.avisar(
                        if guardado {
                            format!("Guardado y compila ({advertencias} advertencias).")
                        } else if luego == Luego::Revisar {
                            format!("Sin errores en este archivo ({advertencias} advertencias). F6 compila el programa entero.")
                        } else {
                            format!("Compilación correcta ({advertencias} advertencias).")
                        },
                        Nivel::Ok,
                    );
                    if advertencias > 0 && matches!(luego, Luego::Nada | Luego::Revisar) {
                        self.pestana = Pestana::Problemas;
                    }
                    match luego {
                        Luego::Ejecutar => self.ejecutar_en_deck(),
                        Luego::Casos => self.correr_casos(),
                        Luego::Depurar => self.iniciar_depuracion(),
                        Luego::Nada | Luego::Guardado | Luego::Revisar => {}
                    }
                } else {
                    self.salida.push((
                        format!("[la compilación falló: código {}]", codigo.unwrap_or(-1)),
                        true,
                    ));
                    if errores > 0 {
                        let primero = self
                            .primer_error()
                            .map(|(a, l, _)| {
                                format!(
                                    " Empezá por el primero: {}:{l}.",
                                    self.proyecto.relativa(&a)
                                )
                            })
                            .unwrap_or_default();
                        if guardado {
                            // Sin mover el foco: los errores se ven en el margen y Alt+N
                            // va al siguiente.
                            self.avisar(format!("Guardado, pero no compila: {errores} error(es).{primero} Alt+N va al error."), Nivel::Error);
                        } else {
                            self.avisar(format!("La compilación falló: {errores} error(es).{primero} Enter en Problemas salta."), Nivel::Error);
                            self.pestana = Pestana::Problemas;
                            self.sel_problema = 0;
                        }
                    } else if guardado {
                        self.avisar(
                            "Guardado, pero no compila: mirá la pestaña Salida.",
                            Nivel::Error,
                        );
                    } else {
                        // Sin errores reconocibles (make, un comando que no existe...): la salida explica.
                        self.avisar(
                            "La compilación falló: mirá la pestaña Salida.",
                            Nivel::Error,
                        );
                        self.pestana = Pestana::Salida;
                    }
                }
            }
            Tarea::Integracion { nombre, archivo } => {
                self.fin_integracion(nombre, archivo, codigo, salida)
            }
            Tarea::Traducir {
                integracion,
                sanitizers,
                analizado,
                compilacion,
                texto,
            } => {
                if sanitizers {
                    self.fin_traducir_sanitizers(&integracion, &analizado, &texto, &salida);
                } else if compilacion == self.compilaciones {
                    self.fin_traducir_compilacion(&integracion, &analizado, &salida);
                }
            }
            Tarea::EnVivo {
                nombre,
                archivo,
                version,
            } => self.fin_en_vivo(nombre, archivo, version, codigo, salida),
            Tarea::AccionHerramienta {
                integracion,
                titulo,
                archivo,
                modo,
            } => self.fin_accion_herramienta(integracion, titulo, archivo, modo, codigo, salida),
            Tarea::Verificar { comando } => {
                self.salida.push((
                    format!("[verificación terminada: código {}]", codigo.unwrap_or(-1)),
                    codigo != Some(0),
                ));
                let v = entrega::Verificacion {
                    comando,
                    codigo,
                    salida: entrega::cola(&salida, 40),
                };
                self.finalizar_entrega(Some(v));
            }
            Tarea::Explicar {
                codigo: regla,
                enlace,
                herramienta,
                hallazgo,
            } => {
                // Con el formato de los errores de gcc si se entiende la salida; si no,
                // tal cual.
                if let Some(r) = (codigo == Some(0))
                    .then(|| jonesy_core::explicacion::desde_salida(&herramienta, &regla, &salida))
                    .flatten()
                {
                    let texto = jonesy_core::catalogo::markdown_hallazgo(
                        &r,
                        Some(&hallazgo),
                        enlace.as_deref(),
                    );
                    self.visor_explicacion(format!("Regla {regla}"), &texto);
                    return;
                }
                let ancho = self.tam.0.saturating_sub(8).clamp(40, 100);
                let mut lineas = if codigo == Some(0) && !salida.trim().is_empty() {
                    crate::vt::ansi_a_lineas(&salida, ancho)
                } else {
                    vec![Line::from(format!("No hay una explicación para {regla}."))]
                };
                if let Some(e) = enlace {
                    lineas.insert(0, Line::raw(""));
                    lineas.insert(
                        0,
                        Line::styled(
                            format!("Apunte: {e}"),
                            ratatui::style::Style::default().fg(tema::nota()),
                        ),
                    );
                }
                self.modal = Some(Modal::Visor {
                    titulo: format!("Regla {regla}"),
                    lineas,
                    desplazamiento: 0,
                });
            }
            Tarea::Formatear {
                archivo,
                temporal,
                version,
            } => {
                self.fin_formateo(archivo, temporal, version, codigo, salida);
            }
            Tarea::Objetivo { comando, lectura } => {
                self.cargar_doc();
                self.tel(TelemetryEvent::CommandExec {
                    command: comando.clone(),
                    exit_code: codigo,
                });
                if lectura == Lectura::Pruebas {
                    let raiz = self.proyecto.raiz.clone();
                    let r = jonesy_core::pruebas::interpretar(&salida, &raiz);
                    // Sin p1_test: SARIF (otros frameworks), en la salida o en el archivo
                    // de [pruebas] sarif.
                    let archivo = self.proyecto.config.pruebas.sarif.trim().to_string();
                    let r = if r.reconocida {
                        Some(r)
                    } else {
                        jonesy_core::pruebas::desde_sarif(
                            &salida,
                            (!archivo.is_empty()).then(|| Path::new(&archivo)),
                            self.inicio_pruebas,
                            &raiz,
                        )
                    };
                    if let Some(r) = r {
                        self.fin_pruebas(r, codigo);
                        return;
                    }
                }
                if lectura == Lectura::Memoria {
                    let mut r = jonesy_core::valgrind::interpretar(&salida, &self.proyecto.raiz);
                    if !r.reconocida {
                        // Sin valgrind: el programa compilado con AddressSanitizer (o un
                        // `make memcheck` con sanitizers). Sin informe y terminado bien,
                        // no hubo errores.
                        r = jonesy_core::asan::interpretar(&salida, &self.proyecto.raiz);
                        r.reconocida |=
                            codigo == Some(0) && !jonesy_core::proyecto::en_path("valgrind");
                    }
                    if r.reconocida {
                        self.fin_memoria(r, &salida);
                        return;
                    }
                }
                self.diag_compilador = diagnostico::parsear_gcc(&salida, &self.proyecto.raiz);
                if codigo == Some(0) {
                    self.salida
                        .push((format!("[«{comando}» terminó bien]"), false));
                    self.avisar(format!("«{comando}» terminó bien."), Nivel::Ok);
                } else {
                    let c = codigo.map(|c| c.to_string()).unwrap_or_else(|| "?".into());
                    self.salida
                        .push((format!("[«{comando}» falló: código {c}]"), true));
                    self.avisar(format!("«{comando}» falló (código {c})."), Nivel::Error);
                    if self
                        .diag_compilador
                        .iter()
                        .any(|d| d.severidad == Severidad::Error)
                    {
                        self.pestana = Pestana::Problemas;
                        self.sel_problema = 0;
                    }
                }
            }
            Tarea::MemTrace { traza } => {
                if codigo == Some(0) {
                    if let (Some(d), Ok(t)) = (&mut self.depuracion, Traza::cargar(&traza)) {
                        if let Some(m0) = d.marcos.first() {
                            if let Some(l) = m0.linea {
                                d.paso_traza = t.alinear(&m0.funcion, l, d.marcos.len(), 0);
                            }
                        }
                        d.traza = Some(t);
                        self.avisar("cat-scan listo: Alt+M muestra la memoria.", Nivel::Ok);
                    }
                }
            }
        }
    }
}
