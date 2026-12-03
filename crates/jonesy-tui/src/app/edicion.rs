//! Edición asistida: renombrar símbolos, crear pruebas y autocompletar. (N-JONESY-02)

use super::*;

impl App {
    /// Ctrl+R: renombra la variable o función del cursor sólo donde esa declaración vale
    /// (no toca otra variable con el mismo nombre en otra función, ni campos, cadenas o
    /// comentarios).
    pub(super) fn pedir_renombrar_simbolo(&mut self) {
        let b = &self.buf().buf;
        if b.lenguaje != Lenguaje::C {
            self.avisar(
                "Renombrar en su ámbito funciona en archivos de C.",
                Nivel::Aviso,
            );
            return;
        }
        let pos = b.seleccion().map(|(a, _)| a).unwrap_or(b.cursor);
        match jonesy_core::renombrar::planear(&b.contenido(), pos) {
            Ok(plan) => {
                self.modal = Some(Modal::RenombrarSimbolo {
                    texto: plan.nombre.clone(),
                    plan,
                    error: None,
                })
            }
            Err(e) => self.avisar(e, Nivel::Aviso),
        }
    }

    pub(super) fn renombrar_simbolo(&mut self, plan: jonesy_core::renombrar::Plan, nuevo: String) {
        let nuevo = nuevo.trim().to_string();
        let fuente = self.buf().buf.contenido();
        if let Err(e) = jonesy_core::renombrar::validar(&fuente, &plan, &nuevo) {
            self.modal = Some(Modal::RenombrarSimbolo {
                plan,
                texto: nuevo,
                error: Some(e),
            });
            return;
        }
        let texto = jonesy_core::renombrar::aplicar(&fuente, &plan, &nuevo);
        // El cursor sigue al mismo lugar del código aunque cambien los largos.
        let cursor = self.buf().buf.cursor;
        let delta = nuevo.chars().count() as isize - plan.nombre.chars().count() as isize;
        let antes = plan.rangos.iter().filter(|(_, f)| *f <= cursor).count() as isize;
        let cursor = (cursor as isize + antes * delta).max(0) as usize;
        self.editar(|b| b.reemplazar_todo(&texto));
        self.buf_mut().buf.mover_a(cursor, false);
        let n = plan.rangos.len();
        self.avisar(
            format!(
                "«{}» → «{nuevo}»: {n} {} en {} (Ctrl+Z deshace).",
                plan.nombre,
                if n == 1 { "cambio" } else { "cambios" },
                plan.alcance
            ),
            Nivel::Ok,
        );
    }

    /// Construir → Crear una prueba para esta función: el esqueleto de un `TEST` de
    /// p1_test (una variable por parámetro, la llamada y la aserción según lo que
    /// devuelve) en el archivo de pruebas del módulo, con su `RUN_TEST`. Queda sin guardar.
    pub(super) fn crear_prueba(&mut self) {
        let Some(ruta) = self.activo_ruta() else {
            return;
        };
        let b = &self.buf().buf;
        let Some(f) = jonesy_core::documentar::firma_en(&b.contenido(), b.linea_columna().0)
            .filter(|f| f.nombre != "main" && b.lenguaje == Lenguaje::C)
        else {
            self.avisar(
                "Poné el cursor en una función de C (no en main).",
                Nivel::Aviso,
            );
            return;
        };
        let Some(pruebas) = jonesy_core::esqueleto::archivo_de_pruebas(&self.proyecto, &ruta)
        else {
            self.avisar(
                "No encontré el archivo de pruebas del ejercicio (prueba.c).",
                Nivel::Aviso,
            );
            return;
        };
        if mismo_archivo(&pruebas, &ruta) {
            self.avisar(
                "Estás en el archivo de pruebas: poné el cursor en la función a probar.",
                Nivel::Aviso,
            );
            return;
        }
        if self.abrir_archivo(&pruebas, true).is_none() {
            return;
        }
        let fuente = self.buf().buf.contenido();
        let nombre = jonesy_core::esqueleto::nombre_libre(&fuente, &f.nombre);
        let test = jonesy_core::esqueleto::prueba(&f, &nombre);
        let (texto, linea) = jonesy_core::esqueleto::agregar(&fuente, &test, &nombre);
        self.editar(|b| b.reemplazar_todo(&texto));
        let b = &mut self.buf_mut().buf;
        let pos = b.linea_columna_a_pos(linea, 0);
        b.mover_a(pos, false);
        centrar(b, 4);
        self.cambiar_foco(Foco::Editor);
        self.avisar(
            format!(
                "Prueba «{nombre}» agregada (y su RUN_TEST): completá los valores y lo esperado, y guardá."
            ),
            Nivel::Ok,
        );
    }

    /// Los candidatos para la palabra del cursor (los del archivo y los de la base del
    /// quick-doc). Con `abrir`, abre la lista (o completa directo si hay uno solo); si no,
    /// la actualiza mientras se escribe.
    pub(super) fn autocompletar(&mut self, abrir: bool) {
        let b = &self.buf().buf;
        let fuente = b.contenido();
        let cursor = b.cursor;
        let chars: Vec<char> = fuente.chars().collect();
        let (inicio, prefijo) = jonesy_core::completar::prefijo(&chars, cursor);
        let base = jonesy_doc::Base::embebida();
        let biblioteca: Vec<(String, String)> = if b.lenguaje == Lenguaje::C {
            base.nombres()
                .filter_map(|n| base.funcion(n).map(|f| (n.to_string(), f.firma.clone())))
                .collect()
        } else {
            vec![]
        };
        let opciones = jonesy_core::completar::candidatos(&fuente, cursor, &biblioteca);
        if opciones.is_empty() || (prefijo.is_empty() && !abrir) {
            self.modal = None;
            if abrir {
                self.avisar(
                    if prefijo.is_empty() {
                        "Escribí el comienzo de un nombre y Ctrl+Espacio lo completa.".to_string()
                    } else {
                        format!("Nada que empiece con «{prefijo}».")
                    },
                    Nivel::Info,
                );
            }
            return;
        }
        if abrir && opciones.len() == 1 && !prefijo.is_empty() {
            let texto = opciones[0].texto.clone();
            self.editar(|b| b.reemplazar_rango(inicio, cursor, &texto));
            return;
        }
        self.modal = Some(Modal::Completar {
            inicio,
            opciones,
            sel: 0,
        });
    }
}
