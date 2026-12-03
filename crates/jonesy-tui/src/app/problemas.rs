//! Problemas: catálogos de reglas, explicaciones, cascadas, saltos y arreglos rápidos. (N-JONESY-02)

use super::*;

impl App {
    /// F1: explica el código del diagnóstico elegido (en Problemas, en el panel de reglas o
    /// en la línea del cursor) con el comando `explicar` de la herramienta que lo informó.
    pub(super) fn explicar_regla(&mut self) {
        let d: Option<Diagnostico> = match self.foco {
            Foco::Inferior if self.pestana == Pestana::Problemas => self
                .diagnosticos()
                .get(self.sel_problema)
                .map(|d| (*d).clone()),
            Foco::Lateral if self.lateral == Some(Lateral::Reglas) => self
                .reglas_agrupadas()
                .into_iter()
                .flat_map(|(_, v)| v)
                .nth(self.sel_regla)
                .cloned(),
            _ => self.activo_ruta().and_then(|r| {
                let (l, _) = self.buf().buf.linea_columna();
                let en_linea = self.diagnosticos_linea(&r, l);
                // Primero los errores de gcc explicados (lo que impide compilar).
                en_linea
                    .iter()
                    .find(|d| d.resumen.is_some())
                    .or_else(|| en_linea.iter().find(|d| d.codigo.is_some()))
                    .map(|d| (*d).clone())
            }),
        };
        if let Some(e) = d
            .as_ref()
            .filter(|d| d.resumen.is_some())
            .and_then(|d| jonesy_core::errores_gcc::explicar(&d.mensaje))
        {
            let mut texto = e.texto.clone();
            if let Some((_, a)) = self.arreglo_de(d.as_ref()) {
                texto.push_str(&format!(
                    "\n**Arreglo rápido:** Alt+Enter en la línea hace esto: {}.\n",
                    a.descripcion
                ));
            }
            self.visor_explicacion("Error de compilación".into(), &texto);
            return;
        }
        // Un error de gcc que el catálogo no reconoce, explicado por daedalus.
        if let Some(t) = d
            .as_ref()
            .filter(|d| d.codigo.is_none())
            .and_then(|d| d.explicacion.clone())
        {
            self.visor_explicacion("Error de compilación".into(), &t);
            return;
        }
        let Some(d) = d.filter(|d| d.codigo.is_some()) else {
            self.abrir_paleta();
            return;
        };
        // Primero el catálogo de la herramienta (mismo formato que los errores de gcc).
        match &self.catalogo {
            Some(_) => {
                if self.explicar_desde_catalogo(&d) {
                    return;
                }
            }
            None if self.hay_catalogos() => {
                self.pendiente_catalogo = Some(PendienteCatalogo::Explicar(Box::new(d)));
                self.cargar_catalogo();
                self.avisar("Buscando la regla en el catálogo…", Nivel::Info);
                return;
            }
            None => {}
        }
        self.explicar_con_herramienta(d);
    }

    pub(super) fn resolver_pendiente_catalogo(&mut self, p: PendienteCatalogo) {
        match p {
            PendienteCatalogo::Lista => self.abrir_catalogo(),
            PendienteCatalogo::Explicar(d) => {
                let explicada = self.explicar_desde_catalogo(&d);
                if !explicada {
                    self.explicar_con_herramienta(*d);
                }
            }
        }
    }

    /// F1 desde el catálogo cargado; false si la regla no está.
    pub(super) fn explicar_desde_catalogo(&mut self, d: &Diagnostico) -> bool {
        let codigo = d.codigo.clone().unwrap_or_default();
        let Some(r) = self.catalogo.as_ref().and_then(|c| {
            jonesy_core::catalogo::buscar(c, d.herramienta.as_deref(), &codigo).cloned()
        }) else {
            return false;
        };
        let mut r = r;
        if r.sugerencia.is_empty() {
            r.sugerencia = d.sugerencia.clone().unwrap_or_default();
        }
        let texto =
            jonesy_core::catalogo::markdown_hallazgo(&r, Some(&d.mensaje), d.enlace.as_deref());
        self.visor_explicacion(format!("Regla {}", r.codigo), &texto);
        true
    }

    /// ¿Alguna integración disponible declara un catálogo?
    pub(super) fn hay_catalogos(&self) -> bool {
        self.integraciones
            .iter()
            .any(|x| !x.catalogo.is_empty() && x.disponible())
    }

    /// Carga en otro hilo los catálogos de las integraciones disponibles.
    pub(super) fn cargar_catalogo(&mut self) {
        if self.cargando_catalogo || self.catalogo.is_some() {
            return;
        }
        self.cargando_catalogo = true;
        let comandos: Vec<(String, String)> = self
            .integraciones
            .iter()
            .filter(|x| !x.catalogo.is_empty() && x.disponible())
            .map(|x| (x.nombre.clone(), x.catalogo.clone()))
            .collect();
        let raiz = self.proyecto.raiz.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut reglas = vec![];
            for (nombre, cmd) in comandos {
                let (prog, op) = proceso::interprete();
                if let Ok(o) = std::process::Command::new(prog)
                    .arg(op)
                    .arg(&cmd)
                    .current_dir(&raiz)
                    .env("NO_COLOR", "1")
                    .stdin(std::process::Stdio::null())
                    .output()
                {
                    reglas.extend(jonesy_core::catalogo::desde_json(
                        &nombre,
                        &String::from_utf8_lossy(&o.stdout),
                    ));
                }
            }
            let _ = tx.send(Aviso::Catalogo(reglas));
        });
    }

    /// Ayuda → Reglas de la cátedra: el catálogo navegable.
    pub fn abrir_catalogo(&mut self) {
        let Some(c) = &self.catalogo else {
            if !self.hay_catalogos() {
                self.avisar(
                    "No hay herramientas con catálogo instaladas (gaff, kaneda, spunkmeyer).",
                    Nivel::Aviso,
                );
                return;
            }
            self.pendiente_catalogo = Some(PendienteCatalogo::Lista);
            self.cargar_catalogo();
            self.avisar("Cargando el catálogo de reglas…", Nivel::Info);
            return;
        };
        if c.is_empty() {
            self.avisar("Las herramientas no devolvieron su catálogo.", Nivel::Aviso);
            return;
        }
        let opciones = c
            .iter()
            .enumerate()
            .map(|(i, r)| OpcionPaleta {
                titulo: format!("{} · {}", r.codigo, r.titulo),
                atajo: r.herramienta.clone(),
                que: QuePaleta::Regla(i),
            })
            .collect();
        self.modal = Some(Modal::Paleta {
            filtro: String::new(),
            sel: 0,
            opciones,
        });
    }

    /// F1 con el comando `explain` de la herramienta (o lo que trae el hallazgo).
    pub(super) fn explicar_con_herramienta(&mut self, d: Diagnostico) {
        let codigo = d.codigo.clone().unwrap_or_default();
        let herramienta = d.herramienta.clone().unwrap_or_else(|| "ripley".into());
        let plantilla = self
            .integraciones
            .iter()
            .find(|x| x.nombre == herramienta)
            .map(|x| x.explicar.clone())
            .unwrap_or_default();
        if plantilla.is_empty() {
            // Sin comando para explicar: lo que trae el hallazgo, con el mismo formato.
            let r = jonesy_core::catalogo::Regla {
                herramienta: herramienta.clone(),
                codigo: codigo.clone(),
                titulo: d.mensaje.clone(),
                descripcion: d.explicacion.clone().unwrap_or_default(),
                sugerencia: d.sugerencia.clone().unwrap_or_default(),
                categoria: d.categoria.clone().unwrap_or_default(),
                ..Default::default()
            };
            if let Some(e) = &d.enlace {
                if self.proyecto.config.interfaz.osc52 {
                    sistema::osc52(e);
                }
            }
            let texto = jonesy_core::catalogo::markdown_hallazgo(&r, None, d.enlace.as_deref());
            self.visor_explicacion(format!("Regla {codigo}"), &texto);
            return;
        }
        let cmd = jonesy_core::integraciones::expandir(
            &plantilla,
            &self.proyecto.raiz,
            None,
            None,
            Some(&codigo),
        );
        // Sin colores y sin cortar renglones, para entender la salida.
        self.lanzar_con(
            &cmd,
            Tarea::Explicar {
                codigo,
                enlace: d.enlace.clone(),
                herramienta,
                hallazgo: d.mensaje.clone(),
            },
            &[("NO_COLOR", "1"), ("COLUMNS", "200")],
        );
    }

    /// Hallazgos de las herramientas agrupados por la categoría común del ecosistema
    /// (memoria, punteros, estilo…; panel de reglas, RF-3.4).
    pub fn reglas_agrupadas(&self) -> Vec<(String, Vec<&Diagnostico>)> {
        let mut grupos: BTreeMap<String, Vec<&Diagnostico>> = BTreeMap::new();
        for d in self.diagnosticos() {
            if d.origen == Origen::Compilador {
                continue;
            }
            let cat = match (&d.categoria, &d.codigo) {
                (Some(c), _) => jonesy_core::integraciones::titulo_categoria(c).to_string(),
                (None, Some(c)) => diagnostico::categoria_regla(c).to_string(),
                _ => "Extensiones".to_string(),
            };
            grupos.entry(cat).or_default().push(d);
        }
        grupos.into_iter().collect()
    }

    /// Cascada de errores de gcc: el primero de la compilación (archivo y línea) y si hay
    /// más errores en ese archivo después de él (que suelen ser su consecuencia).
    pub fn primer_error(&self) -> Option<(PathBuf, usize, bool)> {
        let errores: Vec<&Diagnostico> = self
            .diag_compilador
            .iter()
            .filter(|d| d.severidad == Severidad::Error && d.archivo.is_some())
            .collect();
        let p = errores.first()?;
        let a = p.archivo.clone()?;
        let mas = errores[1..]
            .iter()
            .any(|d| d.archivo.as_ref() == Some(&a) && d.linea >= p.linea);
        Some((a, p.linea, mas))
    }

    /// Papel de un diagnóstico en una cascada de errores de gcc: `Some(false)` es el
    /// primero («empezá por acá»), `Some(true)` uno posterior en el mismo archivo (puede
    /// ser consecuencia del primero), `None` si no aplica (un solo error, otra fuente…).
    pub fn papel_en_cascada(&self, d: &Diagnostico) -> Option<bool> {
        let (a, l, mas) = self.primer_error()?;
        if !mas
            || d.origen != jonesy_core::Origen::Compilador
            || d.severidad != Severidad::Error
            || d.archivo.as_ref() != Some(&a)
        {
            return None;
        }
        let primero = self
            .diag_compilador
            .iter()
            .find(|x| x.severidad == Severidad::Error && x.archivo.is_some())?;
        if d == primero {
            Some(false)
        } else if d.linea >= l {
            Some(true)
        } else {
            None
        }
    }

    /// Alt+N / Alt+Shift+N: el problema siguiente o anterior al cursor, sin abrir el panel.
    pub(super) fn problema_cercano(&mut self, adelante: bool) {
        let mut v: Vec<(PathBuf, usize, usize, String)> = self
            .diagnosticos()
            .into_iter()
            .filter_map(|d| {
                Some((
                    d.archivo.clone()?,
                    d.linea.max(1),
                    d.columna.max(1),
                    d.resumen.clone().unwrap_or_else(|| d.mensaje.clone()),
                ))
            })
            .collect();
        v.sort_by(|a, b| (&a.0, a.1, a.2).cmp(&(&b.0, b.1, b.2)));
        v.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        if v.is_empty() {
            self.avisar("No hay problemas.", Nivel::Ok);
            return;
        }
        let (fila, col) = self.buf().buf.linea_columna();
        let aqui = (self.activo_ruta().unwrap_or_default(), fila + 1, col + 1);
        let clave = |x: &(PathBuf, usize, usize, String)| (x.0.clone(), x.1, 0usize);
        let elegido = if adelante {
            v.iter()
                .find(|x| clave(x) > (aqui.0.clone(), aqui.1, 0))
                .or(v.first())
        } else {
            v.iter()
                .rev()
                .find(|x| clave(x) < (aqui.0.clone(), aqui.1, 0))
                .or(v.last())
        }
        .cloned()
        .unwrap();
        let n = v.iter().position(|x| x == &elegido).unwrap_or(0) + 1;
        self.ir_a(&elegido.0, elegido.1, elegido.2);
        self.cambiar_foco(Foco::Editor);
        self.avisar(format!("{n}/{}: {}", v.len(), elegido.3), Nivel::Aviso);
    }

    pub(super) fn saltar_a_problema(&mut self, i: usize) {
        let d = self.diagnosticos().get(i).map(|d| (*d).clone());
        if let Some(Diagnostico {
            archivo: Some(a),
            linea,
            columna,
            ..
        }) = d
        {
            self.ir_a(&a, linea, columna);
        }
    }

    /// El arreglo rápido de un diagnóstico de gcc del archivo activo (o del primero de la
    /// línea del cursor que tenga uno).
    pub(super) fn arreglo_de(
        &self,
        d: Option<&Diagnostico>,
    ) -> Option<(Diagnostico, jonesy_core::arreglos::Arreglo)> {
        let ruta = self.activo_ruta()?;
        let fuente = self.buf().buf.contenido();
        let candidatos: Vec<Diagnostico> = match d {
            Some(d) => vec![d.clone()],
            None => self
                .diagnosticos_linea(&ruta, self.buf().buf.linea_columna().0)
                .into_iter()
                .cloned()
                .collect(),
        };
        candidatos
            .into_iter()
            .filter(|d| d.origen == jonesy_core::Origen::Compilador)
            .find_map(|d| {
                jonesy_core::arreglos::proponer(&fuente, &d.mensaje, d.linea, d.columna)
                    .map(|a| (d, a))
            })
    }

    /// Alt+Enter: aplica el arreglo del error de la línea (falta «;» o un #include, «=» por
    /// «==»). Se deshace con Ctrl+Z; F6 vuelve a compilar para confirmarlo.
    pub(super) fn arreglo_rapido(&mut self) {
        let Some((d, a)) = self.arreglo_de(None) else {
            let hay = self.activo_ruta().is_some_and(|r| {
                !self
                    .diagnosticos_linea(&r, self.buf().buf.linea_columna().0)
                    .is_empty()
            });
            self.avisar(
                if hay {
                    "Este error no tiene un arreglo automático: F1 lo explica."
                } else {
                    "No hay un error en esta línea (Alt+N va al siguiente)."
                },
                Nivel::Info,
            );
            return;
        };
        self.editar(|b| b.reemplazar_rango(a.inicio, a.fin, &a.texto));
        // El diagnóstico arreglado sale de la lista hasta la próxima compilación.
        self.diag_compilador
            .retain(|x| !(x.mensaje == d.mensaje && x.linea == d.linea && x.archivo == d.archivo));
        self.avisar(
            format!(
                "{} (Ctrl+Z lo deshace; F6 compila de nuevo).",
                a.descripcion
            ),
            Nivel::Ok,
        );
    }
}
