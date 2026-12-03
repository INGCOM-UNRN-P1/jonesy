//! Entrega y modo examen: vista previa, entregar y estado (N-JONESY-02).

use anyhow::{ensure, Context};

use super::*;

impl App {
    pub fn examen_entregado(&self) -> bool {
        self.examen.as_ref().is_some_and(|e| e.estado.entregado)
    }

    pub(super) fn pedir_entrega(&mut self) {
        let Some(e) = &self.examen else {
            self.avisar(
                "La entrega sólo está disponible en modo examen (jonesy --exam).",
                Nivel::Aviso,
            );
            return;
        };
        if e.estado.entregado {
            let msg = format!(
                "Ya entregado: {}",
                e.estado.sha256.clone().unwrap_or_default()
            );
            self.avisar(msg, Nivel::Info);
            return;
        }
        if e.entregando {
            self.avisar("Ya hay una entrega en curso.", Nivel::Aviso);
            return;
        }
        if self.pedir_guardar_para_entrega() {
            return;
        }
        let verificar = self
            .proyecto
            .comando_verificar()
            .unwrap_or_else(|| "(sin verificación configurada)".into());
        let mut mensaje = self.vista_previa_entrega();
        mensaje.push_str(&format!(
            "\nSe guardan todos los archivos, se corre «{verificar}», se sella la bitácora y se arma el paquete. Después ya no vas a poder editar. ¿Confirmás la entrega? (s/n)"
        ));
        self.modal = Some(Modal::Confirmar {
            titulo: "Entregar examen".into(),
            mensaje,
            que: Confirmacion::Entregar,
        });
    }

    /// Si queda texto sin ruta, pide un nombre antes de mostrar la vista previa.
    fn pedir_guardar_para_entrega(&mut self) -> bool {
        let Some(i) = self
            .buffers
            .iter()
            .position(|b| b.buf.ruta.is_none() && b.buf.modificado() && !b.buf.solo_lectura)
        else {
            return false;
        };
        self.cambiar_buffer(i);
        self.pedir_guardar_como();
        self.avisar(
            "Guardá el archivo y volvé a pedir la entrega con F12.",
            Nivel::Aviso,
        );
        true
    }

    /// Qué archivos van en el paquete y cómo quedaron la última compilación y las últimas
    /// pruebas, para revisar antes de confirmar la entrega.
    pub(super) fn vista_previa_entrega(&self) -> String {
        let archivos = entrega::archivos_de_entrega(&self.proyecto);
        let mut s = format!("Van en el paquete ({}):\n", archivos.len());
        const MAX: usize = 12;
        for a in archivos.iter().take(MAX) {
            s.push_str(&format!("  · {a}\n"));
        }
        if archivos.len() > MAX {
            s.push_str(&format!("  … y {} más\n", archivos.len() - MAX));
        }
        if archivos.is_empty() {
            s.push_str("  ⚠ ninguno: revisá [examen] archivos en .jonesy.toml\n");
        }
        // Lo que editaste y no entra en el paquete.
        for b in &self.buffers {
            let Some(ruta) = &b.buf.ruta else { continue };
            if !ruta.starts_with(&self.proyecto.raiz) || b.buf.lenguaje != Lenguaje::C {
                continue;
            }
            let rel = self.proyecto.relativa(ruta);
            if !archivos.contains(&rel) {
                s.push_str(&format!(
                    "  ⚠ «{rel}» está abierto pero NO entra en el paquete\n"
                ));
            }
        }
        let ultimo_cambio = self.buffers.iter().map(|b| b.ultimo_cambio).max();
        let despues = |t: Instant| {
            if ultimo_cambio.is_some_and(|c| c > t) {
                " (pero cambiaste el código después)"
            } else {
                ""
            }
        };
        s.push('\n');
        match self.ultima_compilacion {
            None => s.push_str("· Todavía no compilaste en esta sesión (F6).\n"),
            Some((t, 0)) => s.push_str(&format!("✓ La última compilación anduvo{}.\n", despues(t))),
            Some((t, n)) => s.push_str(&format!(
                "✗ La última compilación FALLÓ ({n} error{}){}: así no compila.\n",
                if n == 1 { "" } else { "es" },
                despues(t)
            )),
        }
        match self.ultimas_pruebas {
            None => s.push_str("· No corriste las pruebas en esta sesión (Ctrl+F6).\n"),
            Some((t, _, _, false)) => {
                s.push_str(&format!("✗ Las pruebas no compilaron{}.\n", despues(t)))
            }
            Some((t, p, 0, true)) => {
                s.push_str(&format!("✓ Pasan las {p} pruebas{}.\n", despues(t)))
            }
            Some((t, p, f, true)) => s.push_str(&format!(
                "✗ FALLAN {f} prueba{} ({p} pasan){}.\n",
                if f == 1 { "" } else { "s" },
                despues(t)
            )),
        }
        s
    }

    pub(super) fn entregar(&mut self) {
        if self.pedir_guardar_para_entrega() || !self.guardar_todo() {
            return;
        }
        if let Some(e) = &mut self.examen {
            e.entregando = true;
        }
        match self.proyecto.comando_verificar() {
            Some(cmd) => {
                self.salida = vec![(format!("$ {cmd}"), false)];
                self.titulo_salida = "verificación de la entrega".into();
                self.panel_inferior = true;
                self.pestana = Pestana::Salida;
                self.avisar("Verificando la entrega…", Nivel::Info);
                self.lanzar(
                    &cmd,
                    Tarea::Verificar {
                        comando: cmd.clone(),
                    },
                );
            }
            None => self.finalizar_entrega(None),
        }
    }

    pub(super) fn finalizar_entrega(&mut self, verificacion: Option<entrega::Verificacion>) {
        if let Some(v) = &verificacion {
            self.tel(TelemetryEvent::CommandExec {
                command: v.comando.clone(),
                exit_code: v.codigo,
            });
        }
        let Some(examen) = &self.examen else { return };
        let mut sello_enviado = false;
        let resultado = (|| {
            ensure!(
                !self
                    .buffers
                    .iter()
                    .any(|b| b.buf.modificado() && !b.buf.solo_lectura),
                "hay cambios sin guardar desde la verificación; volvé a entregar con F12"
            );
            let t = self
                .telemetria
                .as_ref()
                .context("la bitácora de esta sesión no está disponible")?;
            t.sincronizar().context("sincronizar la bitácora")?;
            t.registrar(TelemetryEvent::SessionEnd {
                reason: "entrega".into(),
            });
            sello_enviado = true;
            let ultimo_hash = t.sincronizar().context("sellar la bitácora")?;
            let bitacora = std::fs::read(t.ruta()).context("leer la bitácora sellada")?;
            let ultima_linea = bitacora
                .strip_suffix(b"\n")
                .unwrap_or(&bitacora)
                .rsplit(|&byte| byte == b'\n')
                .next()
                .unwrap_or_default();
            ensure!(
                jonesy_telemetry::sha256_hex(ultima_linea) == ultimo_hash,
                "la bitácora en disco no coincide con el sello de esta sesión"
            );
            entrega::registrar(
                &self.proyecto,
                &examen.estado,
                &bitacora,
                verificacion.clone(),
                jonesy_core::ahora_unix(),
            )
        })();
        let examen = self.examen.as_mut().unwrap();
        examen.entregando = false;
        match resultado {
            Ok((p, confirmado)) => {
                let rel = self.proyecto.relativa(&p.ruta);
                examen.estado = confirmado;
                // La barrera de sellado ya sincronizó todos los eventos.
                if let Some(t) = self.telemetria.take() {
                    let _ = t.cerrar();
                }
                for b in &mut self.buffers {
                    b.buf.solo_lectura = true;
                }
                let resultado = match &verificacion {
                    Some(v) if v.codigo == Some(0) => "✓ la verificación pasó".to_string(),
                    Some(v) => format!(
                        "✗ la verificación falló (código {})",
                        v.codigo.map(|c| c.to_string()).unwrap_or("?".into())
                    ),
                    None => "sin verificación configurada".to_string(),
                };
                let texto = format!(
                    "# Entrega registrada\n\n- **Resultado:** {resultado}\n- **Paquete:** `{rel}`\n- **SHA-256:** `{}`\n- **Archivos:** {}\n- **Bitácora:** {} registros, cadena íntegra\n\nGuardá el SHA-256: identifica tu entrega.\n",
                    p.sha256,
                    p.manifiesto.archivos.len(),
                    p.manifiesto.telemetria_registros,
                );
                let ancho = self.tam.0.saturating_sub(10).min(90);
                self.modal = Some(Modal::Visor {
                    titulo: "Entrega".into(),
                    lineas: markdown::renderizar(&texto, ancho, &self.sim).lineas,
                    desplazamiento: 0,
                });
            }
            Err(e) => {
                if sello_enviado {
                    self.tel(TelemetryEvent::SessionStart {
                        user: jonesy_core::usuario(),
                        exam_mode: true,
                    });
                }
                self.avisar(
                    format!("No se pudo registrar la entrega: {e:#}"),
                    Nivel::Error,
                );
            }
        }
    }

    /// Examen → Verificar estado de entrega.
    pub fn estado_entrega(&mut self) {
        let Some(e) = &self.examen else {
            self.avisar("No estás en modo examen.", Nivel::Aviso);
            return;
        };
        let ahora = jonesy_core::ahora_unix();
        let mut t = String::from("# Estado del examen\n\n");
        let empezo = ahora.saturating_sub(e.estado.inicio_unix) / 60;
        t.push_str(&format!("- **Empezó** hace {empezo} min.\n"));
        match e.estado.restante_s(ahora) {
            Some(r) if r > 0 => t.push_str(&format!(
                "- **Tiempo:** quedan {}:{:02} de {} min.\n",
                r / 3600,
                (r % 3600) / 60,
                e.estado.duracion_min
            )),
            Some(_) => t.push_str("- **Tiempo:** terminado. Entregá con F12.\n"),
            None => t.push_str("- **Tiempo:** sin límite.\n"),
        }
        let sin_guardar: Vec<String> = self
            .buffers
            .iter()
            .filter(|b| b.buf.modificado())
            .map(|b| b.buf.nombre())
            .collect();
        t.push_str(&format!(
            "- **Autoguardado:** cada {} s; hace {} s el último. Sin guardar ahora: {}.\n",
            AUTOGUARDADO.as_secs(),
            e.ultimo_autoguardado.elapsed().as_secs(),
            if sin_guardar.is_empty() {
                "nada".to_string()
            } else {
                sin_guardar.join(", ")
            }
        ));
        let log = self.proyecto.dir_estado().join("telemetry.log");
        match jonesy_telemetry::verificar(&log) {
            Ok(v) if v.integra() => t.push_str(&format!(
                "- **Bitácora:** íntegra, {} registros.\n",
                v.registros
            )),
            Ok(v) => t.push_str(&format!(
                "- **Bitácora:** ⚠ rota ({}).\n",
                v.error
                    .map(|(l, m)| format!("línea {l}: {m}"))
                    .unwrap_or_default()
            )),
            Err(_) => t.push_str("- **Bitácora:** todavía sin registros.\n"),
        }
        if e.estado.entregado {
            t.push_str(&format!(
                "- **Entrega:** hecha. Paquete `{}`, SHA-256 `{}`.\n\n\
                 Quien corrige lo comprueba con `jonesy verificar {}`.\n",
                e.estado.paquete.as_deref().unwrap_or("?"),
                e.estado.sha256.as_deref().unwrap_or("?"),
                e.estado.paquete.as_deref().unwrap_or("<paquete>")
            ));
        } else {
            t.push_str("- **Entrega:** todavía no. Cuando termines, Examen → Entregar (F12).\n");
        }
        let ancho = self.tam.0.saturating_sub(10).clamp(40, 90);
        self.modal = Some(Modal::Visor {
            titulo: "Estado de la entrega".into(),
            lineas: markdown::renderizar(&t, ancho, &self.sim).lineas,
            desplazamiento: 0,
        });
    }
}

impl App {
    /// Examen → Pausar: el docente pausa el cronómetro con su código (el SHA-256 está en
    /// `[examen] pausa_sha256`). Reanudar no pide código: sólo le devuelve tiempo a correr.
    pub(super) fn pedir_pausa_examen(&mut self) {
        let Some(e) = &self.examen else {
            self.avisar("La pausa sólo existe en modo examen.", Nivel::Aviso);
            return;
        };
        if e.estado.entregado {
            self.avisar("El examen ya se entregó.", Nivel::Info);
        } else if e.estado.pausado_desde.is_some() {
            self.alternar_pausa_examen();
        } else if self.proyecto.config.examen.pausa_sha256.trim().is_empty() {
            self.avisar(
                "Este examen no admite pausas (falta [examen] pausa_sha256 en .jonesy.toml).",
                Nivel::Aviso,
            );
        } else {
            self.modal = Some(Modal::CodigoPausa {
                texto: String::new(),
            });
        }
    }

    pub(super) fn pausar_examen(&mut self, codigo: &str) {
        let esperado = self
            .proyecto
            .config
            .examen
            .pausa_sha256
            .trim()
            .to_lowercase();
        if jonesy_core::sha256_hex(codigo.trim().as_bytes()) != esperado {
            self.tel(TelemetryEvent::CommandExec {
                command: "jonesy: pausa del examen rechazada (código incorrecto)".into(),
                exit_code: Some(1),
            });
            self.avisar(
                "Código incorrecto: la pausa la autoriza el docente.",
                Nivel::Error,
            );
            return;
        }
        self.alternar_pausa_examen();
    }

    pub(super) fn alternar_pausa_examen(&mut self) {
        self.guardar_todo();
        let dir = self.proyecto.dir_estado();
        let Some(e) = &mut self.examen else { return };
        e.estado.alternar_pausa(jonesy_core::ahora_unix());
        let _ = e.estado.guardar(&dir);
        let (pausa, total) = (e.estado.pausado_desde.is_some(), e.estado.pausado_s);
        self.tel(TelemetryEvent::CommandExec {
            command: if pausa {
                "jonesy: examen en pausa (autorizada por el docente)".into()
            } else {
                format!("jonesy: examen reanudado ({total} s en pausa en total)")
            },
            exit_code: Some(0),
        });
        if pausa {
            self.avisar(
                "Examen en pausa: el cronómetro no corre y no se puede editar. Examen → Reanudar sigue.",
                Nivel::Aviso,
            );
        } else {
            self.avisar(
                "Examen reanudado: el cronómetro sigue corriendo.",
                Nivel::Ok,
            );
        }
    }

    /// Temporizadores del examen: autoguardado y avisos de tiempo.
    pub(super) fn tic_examen(&mut self) {
        let Some(e) = &mut self.examen else { return };
        if e.estado.entregado {
            return;
        }
        let autoguardar = e.ultimo_autoguardado.elapsed() >= AUTOGUARDADO;
        let restante = e.estado.restante_s(jonesy_core::ahora_unix());
        let mut aviso = None;
        if let Some(r) = restante {
            for m in AVISOS_MIN {
                if r <= (m * 60) as i64 && r > 0 && e.avisos_dados.insert(m) {
                    aviso = Some((format!("Quedan {m} minutos de examen."), Nivel::Aviso));
                }
            }
            if r <= 0 && e.avisos_dados.insert(0) {
                aviso = Some((
                    "Se terminó el tiempo del examen: entregá con F12.".into(),
                    Nivel::Error,
                ));
            }
        }
        if autoguardar {
            e.ultimo_autoguardado = Instant::now();
            self.guardar_todo();
        }
        if let Some((m, n)) = aviso {
            self.avisar(m, n);
        }
    }

    /// Empieza un simulacro de `min` minutos.
    pub fn empezar_simulacro(&mut self, min: u64) {
        let min = min.clamp(1, 600);
        self.simulacro = Some(Simulacro {
            inicio: Instant::now(),
            duracion: Duration::from_secs(min * 60),
            avisos: BTreeSet::new(),
            compilaciones: 0,
            con_errores: 0,
            ejecuciones: 0,
            pruebas: None,
        });
        self.avisar(
            format!(
                "Simulacro de {min} min: como en el examen, pero sin entregar. F12 lo termina."
            ),
            Nivel::Info,
        );
    }

    /// Termina el simulacro y muestra el resumen.
    pub fn terminar_simulacro(&mut self) {
        let Some(s) = self.simulacro.take() else {
            self.avisar(
                "No hay un simulacro en curso (Archivo → Simulacro de examen…).",
                Nivel::Aviso,
            );
            return;
        };
        let usado = s
            .inicio
            .elapsed()
            .as_secs()
            .div_ceil(60)
            .min(s.duracion.as_secs() / 60);
        let mut t = format!(
            "# Fin del simulacro\n\n- **Tiempo:** usaste {usado} de {} min.\n- **Compilaciones:** {} ({} con errores).\n- **Ejecuciones:** {}.\n",
            s.duracion.as_secs() / 60,
            s.compilaciones,
            s.con_errores,
            s.ejecuciones
        );
        match s.pruebas {
            Some((p, 0)) => {
                t.push_str(&format!("- **Pruebas:** pasan las {p} (última corrida).\n"))
            }
            Some((p, f)) => t.push_str(&format!(
                "- **Pruebas:** {p} pasan, {f} fallan (última corrida).\n"
            )),
            None => t.push_str("- **Pruebas:** no las corriste (Ctrl+F6).\n"),
        }
        t.push_str(
            "\nEn el examen real (jonesy --exam) los archivos se guardan solos, cada edición queda en la \
             bitácora y **F12 entrega**: el paquete se sella y ya no se puede modificar.\n",
        );
        let ancho = self.tam.0.saturating_sub(10).clamp(40, 90);
        self.modal = Some(Modal::Visor {
            titulo: "Simulacro".into(),
            lineas: markdown::renderizar(&t, ancho, &self.sim).lineas,
            desplazamiento: 0,
        });
    }

    /// Avisos del simulacro (15, 5 y 1 minuto) y fin del tiempo.
    pub(super) fn tic_simulacro(&mut self) {
        let Some(s) = &mut self.simulacro else { return };
        let resta = s.duracion.saturating_sub(s.inicio.elapsed()).as_secs();
        let mut aviso = None;
        for m in [15u64, 5, 1] {
            if resta <= m * 60 && resta > 0 && s.avisos.insert(m) {
                aviso = Some(format!("Simulacro: quedan {m} minuto(s)."));
            }
        }
        if resta == 0 {
            self.avisar("Se terminó el tiempo del simulacro.", Nivel::Aviso);
            self.terminar_simulacro();
            return;
        }
        if let Some(a) = aviso {
            self.avisar(a, Nivel::Aviso);
        }
    }
}
