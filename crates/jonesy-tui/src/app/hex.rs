//! Visor hexadecimal: abrir pestañas, elegir binarios y buscar. (N-JONESY-02)

use super::*;

impl App {
    /// Abre el visor hexadecimal de un archivo.
    pub fn abrir_hex(&mut self, ruta: &Path) {
        self.abrir_archivo(ruta, true);
    }

    /// Una pestaña con el visor hexadecimal: el buffer queda vacío y de solo lectura
    /// (nunca se escribe sobre el binario).
    pub(super) fn abrir_pestana_hex(&mut self, ruta: &Path, activar: bool) -> Option<usize> {
        let v = match VisorHex::abrir(ruta) {
            Ok(v) => v,
            Err(e) => {
                self.avisar(
                    format!("No se pudo abrir {}: {e}", ruta.display()),
                    Nivel::Error,
                );
                return None;
            }
        };
        let mut buf = Buffer::desde_texto("");
        buf.ruta = Some(ruta.to_path_buf());
        buf.lenguaje = Lenguaje::Texto;
        buf.solo_lectura = true;
        if self.buffers.len() == 1
            && self.buffers[0].buf.ruta.is_none()
            && !self.buffers[0].buf.modificado()
        {
            self.buffers.clear();
        }
        let mut b = BufferAbierto::nuevo(buf);
        b.hex = Some(Box::new(v));
        self.buffers.push(b);
        let i = self.buffers.len() - 1;
        if activar {
            self.cambiar_buffer(i);
        }
        Some(i)
    }

    /// Ver → Visor hexadecimal: elegir uno de los binarios del proyecto.
    pub(super) fn elegir_binario(&mut self) {
        let opciones: Vec<OpcionPaleta> = jonesy_core::hex::binarios(&self.proyecto.raiz, 500)
            .into_iter()
            .map(|r| {
                let tipo = std::fs::read(&r)
                    .map(|d| {
                        jonesy_core::hex::resumen(&r, &d[..d.len().min(4096)])
                            .split(" · ")
                            .take(2)
                            .collect::<Vec<_>>()
                            .join(" · ")
                    })
                    .unwrap_or_default();
                OpcionPaleta {
                    titulo: format!("{} — {tipo}", self.proyecto.relativa(&r)),
                    atajo: String::new(),
                    que: QuePaleta::Hex(r),
                }
            })
            .collect();
        if opciones.is_empty() {
            self.avisar(
                "No hay binarios en el proyecto todavía: F6 compila y deja el ejecutable y los .o.",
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

    pub(super) fn buscar_hex(&mut self, v: &mut VisorHex, desde: usize) {
        if v.buscado.is_empty() {
            self.avisar("/ busca texto o bytes (7f 45 4c 46).", Nivel::Info);
            return;
        }
        match jonesy_core::hex::buscar(&v.datos, &v.buscado, desde) {
            Some(p) => {
                v.ir(p);
                v.marca = v.buscado.len();
                self.avisar(
                    format!("Encontrado en 0x{p:x} (n busca el siguiente)."),
                    Nivel::Info,
                );
            }
            None => self.avisar("No aparece en el archivo.", Nivel::Aviso),
        }
    }
}
