//! Memoria: mem-trace, valgrind, sanitizers y conteo de reservas. (N-JONESY-02)

use super::*;

impl App {
    /// mem-trace en segundo plano para cat-scan: un .c suelto o el main.c de un ejercicio
    /// con Makefile (con sus fuentes y los de sus bibliotecas).
    pub(super) fn lanzar_memtrace(&mut self) {
        let Some(activo) = self.activo_ruta() else {
            return;
        };
        let dir = self.proyecto.dir_estado().join("memtrace");
        let Some(cmd) = jonesy_core::catscan::comando_memtrace(&self.proyecto, &activo, &dir)
        else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        self.lanzar(
            &cmd,
            Tarea::MemTrace {
                traza: dir.join("trace.json"),
            },
        );
    }

    /// Copia el reporte HTML de la última traza de mem-trace al proyecto
    /// (`memoria-<programa>.html`) y lo abre en el navegador si hay entorno gráfico; si
    /// no (por SSH), copia la ruta al portapapeles.
    pub(super) fn exportar_memoria(&mut self) {
        let dir = self.proyecto.dir_estado().join("memtrace");
        let reporte = dir.join("reporte.html");
        if !reporte.is_file() {
            // Con bishop no se corre mem-trace: la página paso a paso la arma bishop.
            let msg = if jonesy_core::memoria_viva::script_gdb().is_some() {
                "Con bishop la memoria se ve en vivo (Alt+M); la página paso a paso: bishop trace <archivo.c> --html memoria.html"
            } else {
                "Todavía no hay una traza: depurá con F5 y esperá «cat-scan listo»."
            };
            self.avisar(msg, Nivel::Aviso);
            return;
        }
        let programa = jonesy_core::catscan::Traza::cargar(&dir.join("trace.json"))
            .ok()
            .and_then(|t| {
                Path::new(&t.meta.source)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "programa".into());
        let destino = self.proyecto.raiz.join(format!("memoria-{programa}.html"));
        if let Err(e) = std::fs::copy(&reporte, &destino) {
            self.avisar(format!("No se pudo exportar: {e}"), Nivel::Error);
            return;
        }
        let rel = self.proyecto.relativa(&destino);
        let grafico = cfg!(target_os = "macos")
            || cfg!(windows)
            || std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let abridor = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        if grafico && jonesy_core::proyecto::en_path(abridor) {
            let _ = std::process::Command::new(abridor)
                .arg(&destino)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            self.avisar(
                format!("Traza exportada a {rel} y abierta en el navegador."),
                Nivel::Ok,
            );
        } else {
            if self.proyecto.config.interfaz.osc52 {
                sistema::osc52(&destino.to_string_lossy());
            }
            self.avisar(
                format!("Traza exportada a {rel} (ruta copiada al portapapeles)."),
                Nivel::Ok,
            );
        }
        self.refrescar_git();
    }

    /// Depurar → Revisar memoria con valgrind: valgrind sobre las pruebas (`make memcheck`) o sobre
    /// el programa, con cada error y fuga explicados en su línea.
    pub fn revisar_memoria(&mut self) {
        if !jonesy_core::proyecto::en_path("valgrind") {
            self.revisar_memoria_con_asan();
            return;
        }
        let activo = self.activo_ruta();
        if self.revisar_memoria_interactiva(activo.as_deref()) {
            return;
        }
        let Some(comando) = self.proyecto.comando_memoria(activo.as_deref()) else {
            self.avisar(
                "No sé qué revisar: abrí un .c o agregá un objetivo «memcheck» al Makefile.",
                Nivel::Aviso,
            );
            return;
        };
        self.correr_en_panel_con(comando, Lectura::Memoria);
    }

    /// Sin valgrind (Windows, macOS): el programa compilado con AddressSanitizer, si el
    /// compilador lo trae; si no, cat-scan.
    pub(super) fn revisar_memoria_con_asan(&mut self) {
        let Some(cc) = jonesy_core::asan::compilador() else {
            self.avisar(
                if cfg!(windows) {
                    "En Windows no hay valgrind y el compilador no trae AddressSanitizer (clang de MSYS2 CLANG64 sí). Mientras tanto, cat-scan (F5 y Alt+M) muestra el heap paso a paso."
                } else {
                    "valgrind no está instalado (sudo dnf install valgrind / sudo apt install valgrind) y el compilador no trae AddressSanitizer. Mientras tanto, cat-scan (F5 y Alt+M) muestra el heap paso a paso."
                },
                Nivel::Aviso,
            );
            return;
        };
        let activo = self.activo_ruta();
        let salida = self.proyecto.dir_estado().join("asan");
        let _ = std::fs::create_dir_all(&salida);
        let Some(comando) = activo
            .as_deref()
            .and_then(|a| jonesy_core::asan::comando(&self.proyecto, a, cc, &salida))
        else {
            self.avisar(
                "No sé qué revisar: abrí un .c del programa (el ejercicio con su main.c).",
                Nivel::Aviso,
            );
            return;
        };
        let args: String = self
            .argumentos_de_ejercicio()
            .iter()
            .map(|x| format!(" {}", jonesy_core::proyecto::shell_quote(x)))
            .collect();
        let clave = self.clave_ejercicio().unwrap_or_default();
        let entrada = self.entradas.get(&clave).filter(|p| p.is_file()).cloned();
        let lee = activo
            .as_deref()
            .is_some_and(|a| self.proyecto.programa_lee_entrada(a));
        match entrada {
            Some(e) => {
                let redir = jonesy_core::proyecto::shell_quote(&e.to_string_lossy());
                self.correr_en_panel_con(format!("{comando}{args} < {redir}"), Lectura::Memoria);
            }
            None if lee => {
                self.correr_en_deck(format!("{comando}{args}"));
                if self.ejecucion.is_some() {
                    self.informe_memoria = Some(InformeMemoria::Asan);
                    self.avisar(
                        "El programa corre con AddressSanitizer en la terminal: escribí su entrada; el informe aparece al terminar.",
                        Nivel::Info,
                    );
                }
            }
            None => self.correr_en_panel_con(format!("{comando}{args}"), Lectura::Memoria),
        }
    }

    /// Construir → Ejecutar con sanitizers: el programa compilado con AddressSanitizer y
    /// UndefinedBehaviorSanitizer corre en la pestaña Ejecución (se le puede escribir la
    /// entrada, o va el archivo de Ejecutar con entrada…). El primer acceso inválido o
    /// comportamiento indefinido lo detiene; al terminar, el informe (explicado por tetsuo
    /// si está) queda en Problemas y el cursor en la sentencia que lo causó.
    pub fn ejecutar_con_sanitizers(&mut self) {
        let Some((cc, banderas)) = jonesy_core::asan::compilador_sanitizers() else {
            self.avisar(
                if cfg!(windows) {
                    "El compilador no trae los sanitizers: en Windows, el clang de MSYS2 CLANG64 sí (o WSL). Mientras tanto, Revisar la memoria y cat-scan."
                } else {
                    "El compilador no trae los sanitizers: instalá libasan y libubsan (sudo dnf install libasan libubsan / sudo apt install libasan8 libubsan1)."
                },
                Nivel::Aviso,
            );
            return;
        };
        let activo = self.activo_ruta();
        let salida = self.proyecto.dir_estado().join("asan");
        let _ = std::fs::create_dir_all(&salida);
        let Some(comando) = activo
            .as_deref()
            .and_then(|a| jonesy_core::asan::comando_con(&self.proyecto, a, cc, banderas, &salida))
        else {
            self.avisar(
                "No sé qué ejecutar: abrí un .c del programa (el ejercicio con su main.c).",
                Nivel::Aviso,
            );
            return;
        };
        let args: String = self
            .argumentos_de_ejercicio()
            .iter()
            .map(|x| format!(" {}", jonesy_core::proyecto::shell_quote(x)))
            .collect();
        let clave = self.clave_ejercicio().unwrap_or_default();
        let redir = self
            .entradas
            .get(&clave)
            .filter(|p| p.is_file())
            .map(|e| {
                format!(
                    " < {}",
                    jonesy_core::proyecto::shell_quote(&e.to_string_lossy())
                )
            })
            .unwrap_or_default();
        self.correr_en_deck(format!("{comando}{args}{redir}"));
        if self.ejecucion.is_some() {
            self.informe_memoria = Some(InformeMemoria::Sanitizers);
            self.avisar(
                if banderas.contains("undefined") {
                    "Corre con AddressSanitizer y UBSan: el primer error de memoria o comportamiento indefinido lo detiene y se explica en su línea."
                } else {
                    "Corre con AddressSanitizer: el primer error de memoria lo detiene y se explica en su línea (este compilador no trae UBSan)."
                },
                Nivel::Info,
            );
        }
    }

    /// tetsuo tradujo lo que imprimió el programa con sanitizers.
    pub(super) fn fin_traducir_sanitizers(
        &mut self,
        integracion: &str,
        analizado: &Path,
        texto: &str,
        salida: &str,
    ) {
        let x = self
            .integraciones
            .iter()
            .find(|x| x.nombre == integracion)
            .cloned();
        let d = x.and_then(|x| {
            jonesy_core::integraciones::traduccion(&x, salida, analizado, &self.proyecto.raiz).ok()
        });
        match d {
            Some(mut d) => {
                for x in &mut d {
                    // Lo que muestra la línea: el título; F1, el porqué y qué hacer.
                    x.resumen = Some(x.mensaje.clone());
                }
                self.fin_sanitizers(d, texto)
            }
            // tetsuo falló: lo que entiende jonesy.
            None => {
                let r = jonesy_core::asan::interpretar(texto, &self.proyecto.raiz);
                self.fin_sanitizers(r.diagnosticos, texto)
            }
        }
    }

    /// El informe de los sanitizers en Problemas, con el cursor en la sentencia que causó el
    /// primer error (la que detuvo al programa).
    pub(super) fn fin_sanitizers(&mut self, diagnosticos: Vec<Diagnostico>, salida: &str) {
        let mut d = diagnostico::parsear_gcc(salida, &self.proyecto.raiz);
        d.extend(diagnosticos);
        self.diag_compilador = d;
        let errores = self
            .diag_compilador
            .iter()
            .filter(|d| d.severidad == Severidad::Error)
            .count();
        if errores == 0 {
            let texto = "Sanitizers: sin errores de memoria ni comportamiento indefinido.";
            self.salida.push((format!("[{texto}]"), false));
            self.avisar(texto, Nivel::Ok);
            return;
        }
        let causa = self
            .diag_compilador
            .iter()
            .find(|d| d.severidad == Severidad::Error && d.archivo.is_some())
            .map(|d| {
                (
                    d.archivo.clone().unwrap(),
                    d.linea,
                    d.columna,
                    d.resumen.clone(),
                )
            });
        let texto = format!("Sanitizers: {errores} error(es) (mirá Problemas; F1 lo explica).");
        self.salida.push((format!("[{texto}]"), true));
        self.pestana = Pestana::Problemas;
        self.sel_problema = 0;
        if let Some((archivo, linea, columna, resumen)) = causa {
            self.ir_a(&archivo, linea, columna);
            self.foco = Foco::Editor;
            self.avisar(
                format!(
                    "{}:{linea}: {}",
                    self.proyecto.relativa(&archivo),
                    resumen.unwrap_or(texto)
                ),
                Nivel::Error,
            );
        } else {
            self.avisar(texto, Nivel::Error);
        }
    }

    /// valgrind sobre el programa (no `make memcheck`) con sus argumentos y su entrada:
    /// con un archivo de entrada elegido corre en el panel; si el programa lee del teclado
    /// y no hay archivo, en la pestaña Ejecución para poder escribirle (sin teclado
    /// recibiría EOF), y el informe se lee al terminar. false si no corresponde.
    pub(super) fn revisar_memoria_interactiva(&mut self, activo: Option<&Path>) -> bool {
        let Some(a) = activo else { return false };
        let clave = self.clave_ejercicio().unwrap_or_default();
        let entrada = self.entradas.get(&clave).filter(|p| p.is_file()).cloned();
        if entrada.is_none() && !self.proyecto.programa_lee_entrada(a) {
            return false;
        }
        let id = ARCHIVO_TEMP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let informe =
            std::env::temp_dir().join(format!("jonesy-valgrind-{}-{id}.txt", std::process::id()));
        let _ = std::fs::remove_file(&informe);
        let Some(comando) = self.proyecto.comando_memoria_interactiva(Some(a), &informe) else {
            return false;
        };
        let args: String = self
            .argumentos_de_ejercicio()
            .iter()
            .map(|x| format!(" {}", jonesy_core::proyecto::shell_quote(x)))
            .collect();
        match entrada {
            Some(e) => {
                let Some(comando) = self.proyecto.comando_memoria(Some(a)) else {
                    return false;
                };
                let redir = jonesy_core::proyecto::shell_quote(&e.to_string_lossy());
                self.correr_en_panel_con(format!("{comando}{args} < {redir}"), Lectura::Memoria);
            }
            None => {
                self.correr_en_deck(format!("{comando}{args}"));
                if self.ejecucion.is_some() {
                    self.informe_memoria = Some(InformeMemoria::Valgrind(informe));
                    self.avisar(
                        "El programa corre con valgrind en la terminal: escribí su entrada; el informe aparece al terminar.",
                        Nivel::Info,
                    );
                }
            }
        }
        true
    }

    /// Terminó el programa que corría con valgrind en la terminal: su informe.
    pub(super) fn fin_memoria_interactiva(&mut self) {
        let Some(informe) = self.informe_memoria.take() else {
            return;
        };
        let texto = self
            .ejecucion
            .as_ref()
            .map(|d| d.salida_completa())
            .unwrap_or_default();
        if matches!(informe, InformeMemoria::Sanitizers) {
            // tetsuo lo explica si está; si no, lo que entiende jonesy (ASan y UBSan).
            match self.traductora(true) {
                Some(x) if self.lanzar_traduccion(&x, true, &texto) => {}
                _ => {
                    let r = jonesy_core::asan::interpretar(&texto, &self.proyecto.raiz);
                    self.fin_sanitizers(r.diagnosticos, &texto);
                }
            }
            return;
        }
        let r = match informe {
            InformeMemoria::Valgrind(archivo) => {
                let log = std::fs::read_to_string(&archivo).unwrap_or_default();
                let _ = std::fs::remove_file(&archivo);
                jonesy_core::valgrind::interpretar(&log, &self.proyecto.raiz)
            }
            InformeMemoria::Sanitizers => unreachable!("se trata antes"),
            InformeMemoria::Asan => {
                let mut r = jonesy_core::asan::interpretar(&texto, &self.proyecto.raiz);
                // Sin informe pero el programa terminó bien: no hubo errores.
                r.reconocida |= texto.contains("[proceso terminado con código 0]");
                r
            }
        };
        if r.reconocida {
            self.fin_memoria(r, &texto);
        } else {
            self.diag_compilador = diagnostico::parsear_gcc(&texto, &self.proyecto.raiz);
            self.avisar(
                "valgrind no llegó a correr el programa: mirá la pestaña Ejecución.",
                Nivel::Error,
            );
        }
    }

    pub(super) fn fin_memoria(&mut self, r: jonesy_core::valgrind::Resultado, salida: &str) {
        let mut d = diagnostico::parsear_gcc(salida, &self.proyecto.raiz);
        d.extend(r.diagnosticos);
        self.diag_compilador = d;
        let (texto, nivel) = if r.errores == 0 && r.bytes_perdidos == 0 {
            ("Memoria: sin errores ni fugas.".to_string(), Nivel::Ok)
        } else {
            (
                format!(
                    "Memoria: {} error(es), {} bytes perdidos (mirá Problemas).",
                    r.errores, r.bytes_perdidos
                ),
                Nivel::Error,
            )
        };
        self.salida
            .push((format!("[{texto}]"), nivel == Nivel::Error));
        self.avisar(texto, nivel);
        if nivel == Nivel::Error && !self.diag_compilador.is_empty() {
            self.pestana = Pestana::Problemas;
            self.sel_problema = 0;
        }
    }

    /// Depurar → Contar malloc y free por función: compila con un envoltorio de malloc y
    /// free, corre el programa (con la entrada elegida para Ctrl+F5) y muestra cuánto pide
    /// y libera cada función y qué quedó sin liberar.
    pub(super) fn contar_memoria(&mut self) {
        if cfg!(not(target_os = "linux")) {
            self.avisar(
                "El conteo de malloc y free por función es para Linux.",
                Nivel::Aviso,
            );
            return;
        }
        let Some(activo) = self.activo_ruta() else {
            return;
        };
        let Some(fuentes) = jonesy_core::catscan::fuentes_del_programa(&self.proyecto, &activo)
        else {
            self.avisar(
                "Abrí un archivo del ejercicio (que tenga main.c) para contar su memoria.",
                Nivel::Aviso,
            );
            return;
        };
        self.guardar_todo();
        let entrada = self
            .clave_ejercicio()
            .and_then(|c| self.entradas.get(&c).filter(|p| p.is_file()).cloned());
        let args = self.argumentos_de_ejercicio();
        let proyecto = jonesy_core::Proyecto::abrir(&self.proyecto.raiz);
        let dir = self.proyecto.dir_estado().join("conteo");
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = jonesy_core::conteo_memoria::contar(
                &proyecto,
                &fuentes,
                entrada.as_deref(),
                &args,
                &dir,
            );
            let _ = tx.send(Aviso::ConteoMemoria(r));
        });
        self.avisar(
            "Compilando y corriendo para contar malloc y free…",
            Nivel::Info,
        );
    }
}
