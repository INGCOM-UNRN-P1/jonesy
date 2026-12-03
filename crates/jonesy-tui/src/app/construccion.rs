//! Construcción y ejecución: compilar, correr en el deck, casos, pruebas y objetivos de make. (N-JONESY-02)

use super::*;

impl App {
    pub fn compilar(&mut self, luego: Luego) {
        let guardado = luego == Luego::Guardado;
        if self
            .procesos
            .values()
            .any(|t| matches!(t, Tarea::Compilar { .. }))
        {
            if guardado {
                self.recompilar_al_terminar = true;
            } else {
                self.avisar("Ya hay una compilación en curso.", Nivel::Aviso);
            }
            return;
        }
        if !guardado {
            if !self.guardar_todo() {
                return;
            }
            // La compilación manual ya incluye los archivos que se acaban de guardar.
            self.compilar_tras_guardar = false;
        }
        let activo = self.activo_ruta();
        let comando = if luego == Luego::Depurar
            && !self.proyecto.config.depurar.compilar.trim().is_empty()
        {
            Some(self.proyecto.config.depurar.compilar.clone())
        } else {
            self.proyecto.comando_compilar(activo.as_deref())
        };
        let Some(comando) = comando else {
            self.avisar(
                "No hay qué compilar: abrí un .c o configurá [compilar] en .jonesy.toml.",
                Nivel::Aviso,
            );
            return;
        };
        self.salida = vec![(format!("$ {comando}"), false)];
        self.titulo_salida = "compilación".into();
        self.salida_desplazamiento = 0;
        // Al guardar no se mueve nada: los errores anteriores quedan hasta el resultado
        // y la barra muestra «compilando…».
        if !guardado {
            self.diag_compilador.clear();
            self.panel_inferior = true;
            self.pestana = Pestana::Salida;
            self.avisar(format!("Compilando: {comando}"), Nivel::Info);
        }
        self.lanzar(&comando, Tarea::Compilar { luego });
    }

    /// Revisión rápida (Alt+K): sólo el archivo activo con `gcc -fsyntax-only` y los headers de
    /// su módulo y bibliotecas, sin make ni enlazar. Los errores van a Problemas como los de
    /// F6 (explicados, Alt+N y Enter saltan).
    pub fn revisar_archivo(&mut self) {
        if self
            .procesos
            .values()
            .any(|t| matches!(t, Tarea::Compilar { .. }))
        {
            self.avisar("Ya hay una compilación en curso.", Nivel::Aviso);
            return;
        }
        let Some(activo) = self.activo_ruta() else {
            self.avisar("Abrí un .c o un .h para revisarlo.", Nivel::Aviso);
            return;
        };
        let Some(comando) = self.proyecto.comando_revisar(&activo) else {
            self.avisar("Alt+K revisa archivos .c y .h.", Nivel::Aviso);
            return;
        };
        if !self.buf().buf.solo_lectura && !self.guardar(self.activo) {
            return;
        }
        self.salida = vec![(format!("$ {comando}"), false)];
        self.titulo_salida = "revisión del archivo".into();
        self.salida_desplazamiento = 0;
        self.diag_compilador.clear();
        self.panel_inferior = true;
        self.pestana = Pestana::Salida;
        self.avisar(
            format!("Revisando {}…", self.proyecto.relativa(&activo)),
            Nivel::Info,
        );
        self.lanzar(
            &comando,
            Tarea::Compilar {
                luego: Luego::Revisar,
            },
        );
    }

    /// Clave del ejercicio activo (su módulo o, si es un archivo suelto, el archivo) para
    /// recordar su entrada y sus argumentos.
    pub fn clave_ejercicio(&self) -> Option<String> {
        let activo = self.activo_ruta()?;
        Some(match self.proyecto.modulo_activo(Some(&activo)) {
            Some(m) => m.rel.clone(),
            None => self.proyecto.relativa(&activo),
        })
    }

    /// Directorio del ejercicio activo (donde están sus casos).
    pub fn dir_ejercicio(&self) -> PathBuf {
        let activo = self.activo_ruta();
        match activo
            .as_deref()
            .and_then(|a| self.proyecto.modulo_activo(Some(a)))
        {
            Some(m) => self.proyecto.raiz.join(&m.rel),
            None => activo
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.proyecto.raiz.clone()),
        }
    }

    /// El ejecutable del ejercicio y dónde correrlo.
    pub(super) fn programa_y_dir(&self) -> Option<(PathBuf, PathBuf)> {
        let activo = self.activo_ruta();
        let prog = self.proyecto.programa_a_depurar(activo.as_deref())?;
        let dir = match activo
            .as_deref()
            .and_then(|a| self.proyecto.modulo_activo(Some(a)))
        {
            Some(m) => self.proyecto.raiz.join(&m.rel),
            None => self.proyecto.raiz.clone(),
        };
        Some((prog, dir))
    }

    pub(super) fn argumentos_de_ejercicio(&self) -> Vec<String> {
        self.clave_ejercicio()
            .and_then(|k| self.argumentos.get(&k))
            .map(|a| jonesy_core::casos::partir_argumentos(a))
            .unwrap_or_default()
    }

    pub(super) fn ejecutar_en_deck(&mut self) {
        let activo = self.activo_ruta();
        let clave = self.clave_ejercicio().unwrap_or_default();
        let entrada = self.entradas.get(&clave).filter(|p| p.is_file()).cloned();
        let redir = entrada
            .as_ref()
            .map(|e| {
                format!(
                    " < {}",
                    jonesy_core::proyecto::shell_quote(&e.to_string_lossy())
                )
            })
            .unwrap_or_default();
        let args: String = self
            .argumentos_de_ejercicio()
            .iter()
            .map(|a| format!(" {}", jonesy_core::proyecto::shell_quote(a)))
            .collect();
        let propio = !self.proyecto.config.ejecutar.comando.trim().is_empty();
        // Ya compiló (Luego::Ejecutar): se corre sólo el programa, medido con
        // /usr/bin/time si está (tiempo y memoria máxima).
        let directo = (!propio)
            .then(|| self.programa_y_dir())
            .flatten()
            .filter(|(p, _)| p.is_file());
        let cmd = match directo {
            Some((prog, dir)) => {
                let medir = jonesy_core::casos::time_gnu()
                    .map(|t| {
                        let id = ARCHIVO_TEMP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let f = std::env::temp_dir()
                            .join(format!("jonesy-medida-{}-{id}.txt", std::process::id()));
                        let _ = std::fs::remove_file(&f);
                        let m = format!(
                            "{t} -f '%e %M' -o {} ",
                            jonesy_core::proyecto::shell_quote(&f.to_string_lossy())
                        );
                        self.medida = Some(f);
                        m
                    })
                    .unwrap_or_default();
                format!(
                    "cd {} && {medir}{}{args}{redir}",
                    jonesy_core::proyecto::shell_quote(&dir.to_string_lossy()),
                    jonesy_core::proyecto::shell_quote(&prog.to_string_lossy())
                )
            }
            None => {
                let Some(cmd) = self.proyecto.comando_ejecutar(activo.as_deref()) else {
                    self.avisar(
                        "No hay qué ejecutar: abrí un .c o configurá [ejecutar] en .jonesy.toml.",
                        Nivel::Aviso,
                    );
                    return;
                };
                format!("{cmd}{redir}")
            }
        };
        self.correr_en_deck(cmd);
        if let Some(s) = &mut self.simulacro {
            s.ejecuciones += 1;
        }
        self.vigilar_programa = self.ejecucion.is_some();
        self.vigia = None;
        self.ultimo_fallo = None;
        if let Some(e) = entrada {
            self.avisar(
                format!(
                    "Entrada desde {} (Construir → Ejecutar con entrada… la cambia).",
                    self.proyecto.relativa(&e)
                ),
                Nivel::Info,
            );
        }
    }

    /// Construir → Comparar con las salidas esperadas (después de compilar).
    pub(super) fn correr_casos(&mut self) {
        let dir = self.dir_ejercicio();
        let mut casos = jonesy_core::casos::buscar(&dir);
        if casos.is_empty() && dir != self.proyecto.raiz {
            casos = jonesy_core::casos::buscar(&self.proyecto.raiz);
        }
        if casos.is_empty() {
            self.avisar(
                "No hay casos: creá entrada1.txt con su salida1.txt (o x.in y x.out) junto al ejercicio.",
                Nivel::Aviso,
            );
            return;
        }
        let Some((prog, cwd)) = self.programa_y_dir().filter(|(p, _)| p.is_file()) else {
            self.avisar("No encontré el ejecutable del ejercicio.", Nivel::Error);
            return;
        };
        let args = self.argumentos_de_ejercicio();
        let tx = self.tx.clone();
        let config = self.proyecto.config.casos.clone();
        self.avisar(format!("Corriendo {} caso(s)…", casos.len()), Nivel::Info);
        std::thread::spawn(move || {
            let limites = |c: &jonesy_core::casos::Caso| {
                jonesy_core::casos::Limites::de_config(&config, &c.nombre)
            };
            let r = jonesy_core::casos::correr_todos(&prog, &args, &cwd, &casos, &limites);
            let _ = tx.send(Aviso::Casos(r));
        });
    }

    /// Construir → Ejecutar con entrada…: elegir el archivo de entrada de Ctrl+F5.
    pub(super) fn elegir_archivo_de_entrada(&mut self) {
        let dir = self.dir_ejercicio();
        let mut casos = jonesy_core::casos::buscar(&dir);
        if casos.is_empty() && dir != self.proyecto.raiz {
            casos = jonesy_core::casos::buscar(&self.proyecto.raiz);
        }
        let mut opciones = vec![OpcionPaleta {
            titulo: "Sin archivo: escribo yo en la terminal".into(),
            atajo: String::new(),
            que: QuePaleta::Entrada(None),
        }];
        for c in casos {
            let primera = std::fs::read_to_string(&c.entrada)
                .ok()
                .and_then(|t| t.lines().next().map(str::to_string))
                .unwrap_or_default();
            opciones.push(OpcionPaleta {
                titulo: format!("{}  ({primera}…)", self.proyecto.relativa(&c.entrada)),
                atajo: String::new(),
                que: QuePaleta::Entrada(Some(c.entrada)),
            });
        }
        self.modal = Some(Modal::Paleta {
            filtro: String::new(),
            sel: 0,
            opciones,
        });
    }

    /// Tras correr el programa: la medida de /usr/bin/time (tiempo y memoria máxima).
    pub(super) fn medida_de_la_ejecucion(&mut self) -> Option<String> {
        let f = self.medida.take()?;
        let texto = std::fs::read_to_string(&f).ok()?;
        let _ = std::fs::remove_file(&f);
        let (seg, kib) = jonesy_core::casos::leer_medida(&texto)?;
        let mem = if kib >= 1024 {
            format!("{:.1} MiB", kib as f64 / 1024.0)
        } else {
            format!("{kib} KiB")
        };
        Some(format!("Terminó en {seg:.2} s · memoria máxima {mem}."))
    }

    /// Un programa que usa la CPU sin mostrar nada desde hace un rato: ¿ciclo infinito?
    pub(super) fn vigilar_cuelgue(&mut self) {
        #[cfg(target_os = "linux")]
        {
            let Some(d) = &self.ejecucion else { return };
            let Some(pid) = d.pid() else { return };
            let texto = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                d.texto().hash(&mut h);
                h.finish()
            };
            let cpu = jonesy_core::proceso::cpu_de_descendientes(pid);
            let ahora = Instant::now();
            let v = self.vigia.get_or_insert(Vigia {
                texto,
                cpu,
                desde: ahora,
                avisado: false,
            });
            if v.texto != texto {
                *v = Vigia {
                    texto,
                    cpu,
                    desde: ahora,
                    avisado: false,
                };
                return;
            }
            let pasado = ahora.duration_since(v.desde).as_secs_f64();
            let usado = cpu.saturating_sub(v.cpu) as f64 / 100.0;
            if !v.avisado && pasado >= 5.0 && usado >= 0.8 * pasado {
                v.avisado = true;
                self.avisar(
                    "El programa usa la CPU sin mostrar nada desde hace 5 s: ¿un ciclo infinito? Shift+F5 lo corta.",
                    Nivel::Aviso,
                );
            }
        }
    }

    /// Corre un comando de shell en la pestaña Ejecución (con E/S interactiva) y deja la
    /// salida visible al terminar.
    pub fn correr_en_deck(&mut self, cmd: String) {
        self.guardar_todo();
        let (interprete, opcion) = proceso::interprete();
        // Con sh se agrega el código de salida al final; cmd sólo corre el comando.
        // Si se cortó por una señal, se explica en español (y el código se conserva para
        // que jonesy lo vea).
        let envoltorio = if interprete == "sh" {
            format!(
                "{cmd}\nc=$?\nprintf '\\n\\033[2m[proceso terminado con código %d]\\033[0m\\n' \"$c\"\n{}exit \"$c\"\n",
                jonesy_core::fallos::explicacion_sh()
            )
        } else {
            cmd.clone()
        };
        let (filas, cols) = self.tam_panel_inferior();
        let tx = self.tx.clone();
        match Deck::iniciar(
            Some(interprete),
            &[opcion.into(), envoltorio],
            &self.proyecto.raiz,
            filas,
            cols,
            move || {
                let _ = tx.send(Aviso::Despertar);
            },
        ) {
            Ok(mut d) => {
                d.titulo = cmd.clone();
                self.ejecucion = Some(d);
                self.panel_inferior = true;
                self.pestana = Pestana::Ejecucion;
                self.foco = Foco::Inferior;
                if self.modo() == Modo::Compacto {
                    self.vista = Vista::Terminal;
                }
                self.tel(TelemetryEvent::CommandExec {
                    command: cmd,
                    exit_code: None,
                });
            }
            Err(e) => self.avisar(format!("No se pudo crear la terminal: {e}"), Nivel::Error),
        }
    }

    pub fn tam_panel_inferior(&self) -> (u16, u16) {
        match self.areas.inferior {
            Some(r) => (r.height.saturating_sub(2).max(4), r.width.max(20)),
            None => (
                self.paneles.inferior.saturating_sub(2).max(4),
                self.tam.0.max(20),
            ),
        }
    }

    pub(super) fn abrir_terminal(&mut self) {
        let vivo = self.terminal.as_mut().is_some_and(|d| d.vivo());
        if !vivo {
            let shell =
                Some(self.proyecto.config.interfaz.shell.clone()).filter(|s| !s.trim().is_empty());
            let (filas, cols) = self.tam_panel_inferior();
            let tx = self.tx.clone();
            match Deck::iniciar(
                shell.as_deref(),
                &[],
                &self.proyecto.raiz,
                filas,
                cols,
                move || {
                    let _ = tx.send(Aviso::Despertar);
                },
            ) {
                Ok(d) => self.terminal = Some(d),
                Err(e) => {
                    self.avisar(format!("No se pudo abrir la terminal: {e}"), Nivel::Error);
                    return;
                }
            }
        }
        self.panel_inferior = true;
        self.pestana = Pestana::Terminal;
        self.cambiar_foco(Foco::Inferior);
        if self.modo() == Modo::Compacto {
            self.vista = Vista::Terminal;
        }
    }

    /// Corre un objetivo de make: los interactivos (run) en el deck, el resto con la
    /// salida en el panel y los errores de gcc en Problemas.
    pub fn correr_objetivo(&mut self, modulo: usize, objetivo: &str) {
        let Some(m) = self.proyecto.estructura.modulos.get(modulo).cloned() else {
            return;
        };
        let comando = m.comando(objetivo);
        let interactivo = m
            .objetivos
            .iter()
            .find(|o| o.nombre == objetivo)
            .is_some_and(|o| o.interactivo());
        if interactivo {
            self.correr_en_deck(comando);
            return;
        }
        self.correr_en_panel(comando);
    }

    /// Corre un comando no interactivo con la salida en vivo en el panel y los errores de
    /// gcc y del enlazador en Problemas.
    pub fn correr_en_panel(&mut self, comando: String) {
        self.correr_en_panel_con(comando, Lectura::Make);
    }

    pub(super) fn correr_en_panel_con(&mut self, comando: String, lectura: Lectura) {
        if self
            .procesos
            .values()
            .any(|t| matches!(t, Tarea::Objetivo { .. } | Tarea::Compilar { .. }))
        {
            self.avisar("Ya hay un make en curso.", Nivel::Aviso);
            return;
        }
        self.guardar_todo();
        self.salida = vec![(format!("$ {comando}"), false)];
        self.titulo_salida = comando.clone();
        self.salida_desplazamiento = 0;
        self.panel_inferior = true;
        self.pestana = Pestana::Salida;
        self.avisar(format!("Corriendo {comando}"), Nivel::Info);
        self.lanzar(
            &comando,
            Tarea::Objetivo {
                comando: comando.clone(),
                lectura,
            },
        );
    }

    /// Construir → Limpiar compilación: `make clean` del módulo (o borrar el ejecutable).
    pub fn limpiar_compilacion(&mut self) {
        let activo = self.activo_ruta();
        match self.proyecto.comando_limpiar(activo.as_deref()) {
            Some(c) => self.correr_en_panel(c),
            None => self.avisar(
                "No hay qué limpiar: el Makefile no tiene un objetivo «clean».",
                Nivel::Aviso,
            ),
        }
    }

    /// Construir → Probar (Ctrl+F6): `make test` del módulo activo, con los fallos de
    /// cada prueba en Problemas.
    pub fn probar(&mut self) {
        let activo = self.activo_ruta();
        let Some(comando) = self.proyecto.comando_probar(activo.as_deref()) else {
            self.avisar(
                "No hay pruebas: el Makefile de este ejercicio (o el de la raíz) no tiene un objetivo «test».",
                Nivel::Aviso,
            );
            return;
        };
        // Un poco antes, por la resolución de las fechas del sistema de archivos.
        self.inicio_pruebas = Some(std::time::SystemTime::now() - Duration::from_secs(2));
        self.correr_en_panel_con(comando, Lectura::Pruebas);
    }

    /// Construir → Correr la prueba del cursor (Shift+F6): compila el ejecutable de
    /// pruebas del ejercicio y lo corre con `-k nombre` (filtro de p1_test).
    pub fn probar_aqui(&mut self) {
        let b = &self.buf().buf;
        let Some(nombre) = jonesy_core::pruebas::prueba_en(&b.contenido(), b.linea_columna().0)
        else {
            self.avisar(
                "Poné el cursor dentro de una prueba (TEST(nombre) { … }).",
                Nivel::Aviso,
            );
            return;
        };
        let activo = self.activo_ruta();
        let Some(m) = activo
            .as_deref()
            .and_then(|a| self.proyecto.estructura.modulo_de(a))
            .cloned()
        else {
            self.avisar(
                "Para correr una sola prueba hace falta el Makefile del ejercicio.",
                Nivel::Aviso,
            );
            return;
        };
        let dir = self.proyecto.raiz.join(&m.rel);
        let bin = std::fs::read_to_string(dir.join("Makefile"))
            .map(|t| jonesy_core::pruebas::binario_de_pruebas(&t))
            .unwrap_or_else(|_| "test_bin".into());
        let q = |s: &str| jonesy_core::proyecto::shell_quote(s);
        let comando = format!(
            "make -C {d} {b} && cd {d} && ./{b} -k {n}",
            d = q(&dir.to_string_lossy()),
            b = q(&bin),
            n = q(&nombre)
        );
        self.inicio_pruebas = Some(std::time::SystemTime::now() - Duration::from_secs(2));
        self.correr_en_panel_con(comando, Lectura::Pruebas);
        self.avisar(format!("Corriendo sólo «{nombre}»…"), Nivel::Info);
    }

    /// Comando de tp.sh: si pide argumentos se preguntan antes; corre en el deck.
    pub fn correr_tp(&mut self, i: usize) {
        let Some(c) = self.proyecto.estructura.tp_sh.get(i).cloned() else {
            return;
        };
        let base = format!("./tp.sh {}", c.comando);
        if c.pide_argumentos() {
            self.modal = Some(Modal::Argumentos {
                titulo: format!("tp.sh {} — {}", c.uso, c.descripcion),
                comando: base,
                texto: String::new(),
            });
        } else {
            self.refrescar_estructura = true;
            self.correr_en_deck(base);
        }
    }

    /// Los objetivos de todos los Makefile del proyecto: primero los del ejercicio (o la
    /// biblioteca) del archivo activo, después el Makefile general, las bibliotecas y
    /// los demás ejercicios.
    pub(super) fn opciones_make(&self, prefijo: &str) -> Vec<OpcionPaleta> {
        use jonesy_core::estructura::TipoModulo;
        let activo = self.activo_ruta();
        let actual = activo
            .as_deref()
            .and_then(|r| self.proyecto.modulo_activo(Some(r)))
            .map(|m| m.dir.clone());
        let mut modulos: Vec<(usize, &jonesy_core::estructura::Modulo)> = self
            .proyecto
            .estructura
            .modulos
            .iter()
            .enumerate()
            .collect();
        modulos.sort_by_key(|(i, m)| {
            let grupo = if Some(&m.dir) == actual.as_ref() {
                0
            } else {
                match m.tipo {
                    TipoModulo::Raiz => 1,
                    TipoModulo::Libreria => 2,
                    TipoModulo::Ejercicio => 3,
                    TipoModulo::Otro => 4,
                }
            };
            (grupo, *i)
        });
        let mut v = vec![];
        for (i, m) in modulos {
            let mut nombre = match m.tipo {
                TipoModulo::Raiz => "general".to_string(),
                TipoModulo::Libreria => format!("biblioteca {}", m.nombre),
                _ => m.nombre.clone(),
            };
            if Some(&m.dir) == actual.as_ref() {
                nombre.push_str(" (actual)");
            }
            for o in &m.objetivos {
                let descripcion = if o.descripcion.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", o.descripcion)
                };
                v.push(OpcionPaleta {
                    titulo: format!("{prefijo}{nombre} › {}{descripcion}", o.nombre),
                    atajo: m.comando(&o.nombre),
                    que: QuePaleta::Objetivo(i, o.nombre.clone()),
                });
            }
        }
        v
    }

    /// Construir → Correr un objetivo de make (Shift+F9): la lista de objetivos sola,
    /// para elegir con el teclado.
    pub(super) fn elegir_objetivo_make(&mut self) {
        let opciones = self.opciones_make("");
        if opciones.is_empty() {
            self.avisar(
                "Este proyecto no tiene Makefile: F6 compila el archivo activo con gcc.",
                Nivel::Aviso,
            );
            return;
        }
        self.modal = Some(Modal::Paleta {
            filtro: String::new(),
            sel: 0,
            opciones,
        });
    }

    pub(super) fn fin_pruebas(&mut self, r: jonesy_core::pruebas::Resultado, codigo: Option<i32>) {
        if let Some(s) = &mut self.simulacro {
            s.pruebas = Some((r.pasan, r.fallan));
        }
        for (nombre, paso) in &r.por_prueba {
            self.resultados_pruebas.insert(nombre.clone(), *paso);
        }
        self.diag_compilador = r.diagnosticos;
        let compila = !self.diag_compilador.iter().any(|d| {
            d.origen == jonesy_core::Origen::Compilador && d.severidad == Severidad::Error
        });
        self.ultimas_pruebas = Some((
            Instant::now(),
            r.pasan,
            if codigo == Some(0) || r.fallan > 0 {
                r.fallan
            } else {
                r.fallan.max(1)
            },
            compila,
        ));
        let (texto, nivel) = if !compila {
            (
                "Las pruebas no compilan: mirá Problemas.".to_string(),
                Nivel::Error,
            )
        } else if r.fallan == 0 && codigo == Some(0) {
            (format!("Pruebas: pasan las {}.", r.pasan), Nivel::Ok)
        } else {
            (
                format!("Pruebas: {} pasan, {} fallan.", r.pasan, r.fallan),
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
}
