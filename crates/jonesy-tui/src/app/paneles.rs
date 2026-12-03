//! Paneles, menús, paleta y visores de ayuda. (N-JONESY-02)

use super::*;

impl App {
    /// El panel con el foco, para sus atajos (`?`). None donde `?` se escribe (la terminal,
    /// el programa, la consola de gdb).
    pub(super) fn panel_actual(&self) -> Option<crate::ayuda::Panel> {
        use crate::ayuda::Panel;
        Some(match self.foco {
            Foco::Navegador => match self.navegador? {
                PestanaNav::Archivos => Panel::Archivos,
                PestanaNav::Proyecto => Panel::Proyecto,
                PestanaNav::Esquema => Panel::Esquema,
            },
            Foco::Lateral => match self.lateral? {
                Lateral::Git => Panel::Git,
                Lateral::Reglas => Panel::Reglas,
                _ => Panel::Editor,
            },
            Foco::Inferior => match self.pestana {
                Pestana::Problemas => Panel::Problemas,
                Pestana::Salida => Panel::Salida,
                Pestana::Busqueda => Panel::Busqueda,
                Pestana::Depurador
                    if self
                        .depuracion
                        .as_ref()
                        .is_some_and(|d| d.foco_consola || d.pty.is_some()) =>
                {
                    return None
                }
                Pestana::Depurador => Panel::Depurador,
                Pestana::Terminal | Pestana::Ejecucion => return None,
            },
            Foco::Consigna => Panel::Consigna,
            Foco::Preview => Panel::VistaPrevia,
            Foco::Editor | Foco::Doc => Panel::Editor,
        })
    }

    /// Ayuda → Atajos de este panel (o `?` en el panel).
    pub(super) fn atajos_del_panel(&mut self) {
        let p = match (self.foco, self.pestana) {
            (Foco::Inferior, Pestana::Depurador) => crate::ayuda::Panel::Depurador,
            _ => self.panel_actual().unwrap_or(crate::ayuda::Panel::Editor),
        };
        let (titulo, texto) = crate::ayuda::atajos_panel(p);
        let md = if p == crate::ayuda::Panel::Editor {
            texto.to_string()
        } else {
            format!("# {titulo}\n\n{texto}\nTodos los atajos: Ayuda → Atajos de teclado.\n")
        };
        self.glosario_visor.clear();
        let ancho = self.tam.0.saturating_sub(10).clamp(40, 90);
        self.modal = Some(Modal::Visor {
            titulo: titulo.into(),
            lineas: markdown::renderizar(&md, ancho, &self.sim).lineas,
            desplazamiento: 0,
        });
    }

    /// Abre el menú `indice`. Los comandos de los plugins se piden al worker recién la
    /// primera vez que hacen falta (como en la paleta): llegan enseguida y el menú se
    /// redibuja.
    pub fn abrir_menu(&mut self, indice: usize) {
        self.modal = Some(Modal::Menu { indice, sel: 0 });
        let es_plugins = accion::menus(self.examen.is_some())
            .get(indice)
            .is_some_and(|m| m.items.contains(&accion::Entrada::ComandosPlugins));
        if es_plugins && self.comandos_plugins.is_empty() {
            if let Some(p) = &self.plugins {
                p.pedir(PedidoPlugin::Comandos);
            }
        }
    }

    /// Los menús de la barra, con las entradas del proyecto en el lugar de
    /// `Entrada::ComandosPlugins` (menú Plugins).
    pub fn menus(&self) -> Vec<accion::Menu> {
        let mut menus = accion::menus(self.examen.is_some());
        let (entradas, _) = self.entradas_plugins();
        for m in &mut menus {
            if let Some(i) = m
                .items
                .iter()
                .position(|e| *e == accion::Entrada::ComandosPlugins)
            {
                m.items.splice(i..=i, entradas.clone());
            }
        }
        menus
    }

    /// Entradas del menú Plugins y a qué lleva cada `Externa` (por su `id`): los comandos
    /// de los plugins Python y las acciones de las herramientas para el archivo activo.
    pub fn entradas_plugins(&self) -> (Vec<accion::Entrada>, Vec<QuePaleta>) {
        use accion::Entrada;
        let mut e = vec![Entrada::Nota("Plugins Python".into())];
        let mut destinos = vec![];
        for c in &self.comandos_plugins {
            e.push(Entrada::Externa {
                titulo: format!("  {}", c.titulo()),
                atajo: String::new(),
                id: destinos.len(),
            });
            destinos.push(QuePaleta::Plugin(c.clone()));
        }
        if self.comandos_plugins.is_empty() {
            e.push(Entrada::Nota(if self.plugins.is_some() {
                "  (sus comandos todavía no llegaron)".into()
            } else {
                "  (ninguno en .jonesy/plugins)".into()
            }));
        }
        e.push(Entrada::Separador);
        e.push(Entrada::Nota("Herramientas para este archivo".into()));
        let acciones = self.acciones_disponibles();
        if acciones.is_empty() {
            e.push(Entrada::Nota(if self.activo_ruta().is_some() {
                "  (ninguna para este archivo)".into()
            } else {
                "  (abrí un archivo)".into()
            }));
        }
        for (nombre, n, titulo) in acciones {
            e.push(Entrada::Externa {
                titulo: format!("  {nombre}: {titulo}"),
                atajo: String::new(),
                id: destinos.len(),
            });
            destinos.push(QuePaleta::Herramienta(nombre, n));
        }
        (e, destinos)
    }

    /// Ejecuta una entrada de menú.
    pub(super) fn elegir_entrada(&mut self, e: accion::Entrada) {
        match e {
            accion::Entrada::Accion(a) => self.accion(a),
            accion::Entrada::Externa { id, .. } => {
                if let Some(q) = self.entradas_plugins().1.get(id).cloned() {
                    self.ejecutar_opcion(q);
                }
            }
            _ => {}
        }
    }

    /// La pantalla de bienvenida, con lo que falta del entorno para lo básico (sólo mira
    /// el PATH: es instantáneo; el diagnóstico completo está a una tecla).
    pub fn mostrar_bienvenida(&mut self) {
        let esenciales = [
            (
                "gcc",
                "compilar (F6)",
                "sudo dnf install gcc / sudo apt install gcc",
            ),
            (
                "make",
                "los Makefiles de los TP",
                "sudo dnf install make / sudo apt install make",
            ),
            (
                "gdb",
                "depurar (F5)",
                "sudo dnf install gdb / sudo apt install gdb",
            ),
            (
                "valgrind",
                "revisar la memoria",
                "sudo dnf install valgrind / sudo apt install valgrind",
            ),
            (
                "git",
                "guardar versiones",
                "sudo dnf install git / sudo apt install git",
            ),
        ];
        let faltan = esenciales
            .iter()
            .filter(|(b, _, _)| jonesy_core::doctor::buscar(b).is_none())
            .map(|(b, p, s)| (b.to_string(), p.to_string(), s.to_string()))
            .collect();
        // Por omisión no se repite: la casilla empieza destildada.
        self.modal = Some(Modal::Bienvenida {
            siempre: false,
            faltan,
        });
    }

    /// Abre una explicación en Markdown; si menciona términos del glosario, lo dice al pie
    /// y la tecla g los ofrece.
    pub fn visor_explicacion(&mut self, titulo: String, texto: &str) {
        let terminos = jonesy_core::glosario::en_texto(texto);
        let mut texto = texto.to_string();
        if !terminos.is_empty() {
            let nombres: Vec<String> = terminos
                .iter()
                .map(|i| jonesy_core::glosario::terminos()[*i].termino.clone())
                .collect();
            texto.push_str(&format!("\n**Glosario** (g): {}\n", nombres.join(" · ")));
        }
        self.glosario_visor = terminos;
        let ancho = self.tam.0.saturating_sub(10).clamp(40, 100);
        self.modal = Some(Modal::Visor {
            titulo,
            lineas: markdown::renderizar(&texto, ancho, &self.sim).lineas,
            desplazamiento: 0,
        });
    }

    /// Ayuda → Glosario (o g en una explicación: primero los términos que menciona).
    pub fn abrir_glosario(&mut self) {
        let todos = jonesy_core::glosario::terminos();
        let primero: Vec<usize> = std::mem::take(&mut self.glosario_visor);
        let resto = (0..todos.len()).filter(|i| !primero.contains(i));
        let orden: Vec<usize> = primero.iter().copied().chain(resto).collect();
        let opciones = orden
            .into_iter()
            .map(|i| OpcionPaleta {
                titulo: format!(
                    "{} — {}",
                    todos[i].termino,
                    todos[i].definicion.chars().take(70).collect::<String>()
                ),
                atajo: String::new(),
                que: QuePaleta::Glosario(i),
            })
            .collect();
        self.modal = Some(Modal::Paleta {
            filtro: String::new(),
            sel: 0,
            opciones,
        });
    }

    /// Ayuda → Diagnóstico del entorno: el informe de `jonesy doctor` (con las pruebas
    /// de humo, en otro hilo).
    pub fn diagnostico_entorno(&mut self) {
        let proyecto = jonesy_core::Proyecto::abrir(&self.proyecto.raiz);
        let integraciones = self.integraciones.clone();
        let errores = self.errores_integraciones.clone();
        let tx = self.tx.clone();
        // JONESY_DOCTOR_RAPIDO saltea las pruebas de humo (máquinas lentas, pruebas).
        let humo = std::env::var_os("JONESY_DOCTOR_RAPIDO").is_none();
        std::thread::spawn(move || {
            let informe = jonesy_core::doctor::informe(
                env!("CARGO_PKG_VERSION"),
                jonesy_core::doctor::chequeos(&proyecto, &integraciones, &errores, humo),
            );
            let _ = tx.send(Aviso::Doctor(jonesy_core::doctor::markdown(&informe)));
        });
        self.avisar(
            "Revisando el entorno (compila, depura y revisa un programa de prueba)…",
            Nivel::Info,
        );
    }

    /// Ayuda → Reportar un problema: arma el informe (como `jonesy reporte`), lo guarda en
    /// `.jonesy/` y lo copia.
    pub fn reportar_problema(&mut self) {
        let proyecto = jonesy_core::Proyecto::abrir(&self.proyecto.raiz);
        let integraciones = self.integraciones.clone();
        let errores = self.errores_integraciones.clone();
        let ctx = jonesy_core::reporte::Contexto {
            tamano: Some(self.tam),
            ultimo_error: self.ultimo_error.clone(),
            examen: self.examen.is_some(),
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = jonesy_core::reporte::generar(
                env!("CARGO_PKG_VERSION"),
                &proyecto,
                &integraciones,
                &errores,
                &ctx,
            );
            let _ = tx.send(Aviso::Reporte(r));
        });
        self.avisar("Armando el reporte…", Nivel::Info);
    }

    pub(super) fn mostrar_reporte(&mut self, texto: String) {
        let dir = self.proyecto.dir_estado();
        let ruta = dir.join(format!("reporte-{}.md", jonesy_core::ahora_unix()));
        let guardado = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&ruta, &texto))
            .is_ok();
        self.copiar_texto(texto.clone());
        let donde = if guardado {
            format!("Guardado en `{}` y copiado", self.proyecto.relativa(&ruta))
        } else {
            "Copiado".to_string()
        };
        let md = format!(
            "{donde}: pegalo en el aviso del problema (o mandalo a la cátedra).\n\n{texto}"
        );
        let ancho = self.tam.0.saturating_sub(10).clamp(40, 110);
        self.glosario_visor.clear();
        self.modal = Some(Modal::Visor {
            titulo: "Reporte de un problema".into(),
            lineas: markdown::renderizar(&md, ancho, &self.sim).lineas,
            desplazamiento: 0,
        });
    }

    pub(super) fn abrir_paleta(&mut self) {
        let mut opciones: Vec<OpcionPaleta> = Accion::todas()
            .iter()
            .filter(|a| {
                self.examen.is_some() || !matches!(a, Accion::Entregar | Accion::PausarExamen)
            })
            .map(|a| {
                let i = a.info();
                OpcionPaleta {
                    titulo: i.titulo.into(),
                    atajo: i.atajo.into(),
                    que: QuePaleta::Accion(*a),
                }
            })
            .collect();
        for c in &self.comandos_plugins {
            opciones.push(OpcionPaleta {
                titulo: c.titulo(),
                atajo: "plugin".into(),
                que: QuePaleta::Plugin(c.clone()),
            });
        }
        opciones.extend(self.opciones_make("make: "));
        for (nombre, n, titulo) in self.acciones_disponibles() {
            opciones.push(OpcionPaleta {
                titulo: format!("{nombre}: {titulo}"),
                atajo: "herramienta".into(),
                que: QuePaleta::Herramienta(nombre, n),
            });
        }
        for (i, c) in self.proyecto.estructura.tp_sh.iter().enumerate() {
            opciones.push(OpcionPaleta {
                titulo: format!("tp.sh: {} — {}", c.uso, c.descripcion),
                atajo: "tp.sh".into(),
                que: QuePaleta::Tp(i),
            });
        }
        if self.comandos_plugins.is_empty() {
            if let Some(p) = &self.plugins {
                p.pedir(PedidoPlugin::Comandos);
            }
        }
        self.modal = Some(Modal::Paleta {
            filtro: String::new(),
            sel: 0,
            opciones,
        });
    }

    pub(super) fn abrir_selector(&mut self) {
        let archivos: Vec<String> = self
            .proyecto
            .archivos(2000)
            .iter()
            .map(|p| self.proyecto.relativa(p))
            .collect();
        self.modal = Some(Modal::Abrir {
            filtro: String::new(),
            sel: 0,
            archivos,
            marcados: BTreeSet::new(),
        });
    }

    pub(super) fn mostrar_pestana(&mut self, p: Pestana) {
        if self.panel_inferior && self.pestana == p && self.foco == Foco::Inferior {
            self.panel_inferior = false;
            self.cambiar_foco(Foco::Editor);
            return;
        }
        self.panel_inferior = true;
        self.pestana = p;
        self.cambiar_foco(Foco::Inferior);
        if self.modo() == Modo::Compacto {
            self.vista = Vista::Terminal;
        }
    }

    pub(super) fn alternar_lateral(&mut self, l: Lateral) {
        if self.lateral == Some(l) {
            self.lateral = None;
            self.cambiar_foco(Foco::Editor);
        } else {
            self.lateral = Some(l);
            self.cambiar_foco(Foco::Lateral);
            if l == Lateral::Git {
                self.refrescar_git();
            }
        }
    }
}
