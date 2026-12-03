//! Estado de la aplicación y despacho de eventos.
//!
//! Un único canal de [`Aviso`] despierta el bucle: eventos de la terminal (hilo de
//! entrada), salida de procesos (compilación, ripley, verificación, mem-trace), respuestas
//! de plugins, despertares del deck y de GDB, y señales. Tras procesar todo lo pendiente
//! se redibuja una sola vez; sin eventos, el bucle duerme hasta el próximo temporizador.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use jonesy_core::catscan::Traza;
use jonesy_core::gdb::{EventoGdb, Gdb, Marco, Parada, Variable};
use jonesy_core::proceso::{self, Salida};
use jonesy_core::sesion::{ArchivoAbierto, EstadoExamen, Sesion};
use jonesy_core::{
    diagnostico, entrega, Buffer, Delta, Diagnostico, Lenguaje, Origen, PosicionDoc, Proyecto,
    Severidad, TamPaneles,
};
use jonesy_git::{Commit, Repo};
use jonesy_plugins::{
    ComandoPlugin, Contexto, Pedido as PedidoPlugin, Registro, Respuesta, Servicio, Supervisor,
};
use jonesy_telemetry::{Telemetria, TelemetryEvent};
use jonesy_terminal::{bytes_de_tecla, Deck, PtyInferior, Tecla};
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::text::Line;

use crate::accion::{self, Accion};
use crate::layout::{Areas, Modo, Vista};
use crate::markdown::{self, Documento};
use crate::navegador::{Explorador, FilaProyecto, PestanaNav, VistaProyecto};
use crate::paleta;
use crate::resaltado;
use crate::sistema::{self, Aviso};
use crate::tema::{self, Simbolos};

mod acciones;
mod archivos;
mod ayudas;
mod bucle;
mod configuracion;
mod construccion;
mod depurador;
mod documentacion;
mod edicion;
mod examen;
mod git;
mod herramientas;
mod hex;
mod memoria;
mod mouse;
mod navegacion;
mod paneles;
mod problemas;
mod procesos;
mod sesion;
mod teclas;
mod teclas_modal;

pub use ayudas::*;

pub const AUTOGUARDADO: Duration = Duration::from_secs(30);
pub const DEBOUNCE_PREVIEW: Duration = Duration::from_millis(120);
/// Pausa al escribir antes de analizar el buffer con las integraciones en vivo (gaff).
pub const DEBOUNCE_VIVO: Duration = Duration::from_millis(600);
pub const SONDEO_GIT: Duration = Duration::from_secs(2);
pub const AVISOS_MIN: [u64; 3] = [30, 15, 5];
/// Las herramientas lentas (ripley tarda ~10 s) corren este tiempo después del último
/// guardado: guardar seguido no las relanza cada vez.
pub const DEMORA_LENTAS: Duration = Duration::from_millis(1500);
static ARCHIVO_TEMP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct Opciones {
    pub raiz: PathBuf,
    pub archivos: Vec<PathBuf>,
    pub examen: bool,
    pub ascii: bool,
    /// Telemetría fuera del modo examen (en examen siempre está activa).
    pub telemetria: bool,
    /// Mostrar la bienvenida si es la primera vez (el binario; no las pruebas ni el
    /// examen).
    pub bienvenida: bool,
    /// Empezar un simulacro de examen de estos minutos (`jonesy --simulacro [min]`).
    pub simulacro: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foco {
    Editor,
    Consigna,
    Inferior,
    Lateral,
    Doc,
    Navegador,
    /// La vista previa de Markdown (para recorrer sus enlaces con el teclado).
    Preview,
}

impl Foco {
    fn nombre(self) -> &'static str {
        match self {
            Foco::Editor => "editor",
            Foco::Consigna => "consigna",
            Foco::Inferior => "inferior",
            Foco::Lateral => "lateral",
            Foco::Doc => "quickdoc",
            Foco::Navegador => "navegador",
            Foco::Preview => "vista previa",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pestana {
    Problemas,
    Salida,
    Terminal,
    Ejecucion,
    Depurador,
    /// Resultados de Editar → Buscar en el proyecto.
    Busqueda,
}

impl Pestana {
    pub const TODAS: [Pestana; 6] = [
        Pestana::Problemas,
        Pestana::Salida,
        Pestana::Terminal,
        Pestana::Ejecucion,
        Pestana::Depurador,
        Pestana::Busqueda,
    ];

    pub fn titulo(self) -> &'static str {
        match self {
            Pestana::Problemas => "Problemas",
            Pestana::Salida => "Salida",
            Pestana::Terminal => "Terminal",
            Pestana::Ejecucion => "Ejecución",
            Pestana::Depurador => "Depurador",
            Pestana::Busqueda => "Búsqueda",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lateral {
    Git,
    Reglas,
    Variables,
    CatScan,
}

#[derive(Debug, Clone)]
pub enum QuePaleta {
    Accion(Accion),
    Plugin(ComandoPlugin),
    /// Objetivo de make: (índice del módulo, objetivo).
    Objetivo(usize, String),
    /// Comando de tp.sh por índice.
    Tp(usize),
    /// Abrir un binario en el visor hexadecimal.
    Hex(PathBuf),
    /// Acción de una integración: (nombre, índice de la acción).
    Herramienta(String, usize),
    /// Ir a una línea (1-based) de un archivo: marcadores.
    Linea(PathBuf, usize),
    /// Entrada para Ctrl+F5 en este ejercicio (None: desde el teclado).
    Entrada(Option<PathBuf>),
    /// Un término del glosario (índice).
    Glosario(usize),
    /// Una regla del catálogo de las herramientas (índice).
    Regla(usize),
}

#[derive(Debug, Clone)]
pub struct OpcionPaleta {
    pub titulo: String,
    pub atajo: String,
    pub que: QuePaleta,
}

/// Fila del diálogo Abrir proyecto.
#[derive(Debug, Clone, PartialEq)]
pub struct EntradaDir {
    pub etiqueta: String,
    pub destino: PathBuf,
    /// true: abre `destino` como proyecto; false: entra a navegarlo.
    pub abrir: bool,
    /// Tiene Makefile, .git o .jonesy.toml.
    pub es_proyecto: bool,
}

/// Directorio con pinta de proyecto.
pub fn parece_proyecto(d: &Path) -> bool {
    [
        "Makefile",
        "makefile",
        ".git",
        jonesy_core::proyecto::ARCHIVO_CONFIG,
        "tp.sh",
    ]
    .iter()
    .any(|n| d.join(n).exists())
}

/// Entradas del diálogo para `dir`: abrir aquí, recientes (sólo al empezar), subir y subcarpetas.
pub fn entradas_dir(dir: &Path, con_recientes: bool) -> Vec<EntradaDir> {
    let mut v = vec![EntradaDir {
        etiqueta: format!("Abrir {}", dir.display()),
        destino: dir.to_path_buf(),
        abrir: true,
        es_proyecto: parece_proyecto(dir),
    }];
    if con_recientes {
        for r in jonesy_core::sesion::recientes::cargar() {
            v.push(EntradaDir {
                etiqueta: format!("reciente: {}", r.display()),
                destino: r.clone(),
                abrir: true,
                es_proyecto: true,
            });
        }
    }
    if let Some(p) = dir.parent() {
        v.push(EntradaDir {
            etiqueta: "../".into(),
            destino: p.to_path_buf(),
            abrir: false,
            es_proyecto: false,
        });
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && !p
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                })
                .collect()
        })
        .unwrap_or_default();
    subs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    for d in subs {
        let nombre = d
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        v.push(EntradaDir {
            etiqueta: format!("{nombre}/"),
            es_proyecto: parece_proyecto(&d),
            destino: d,
            abrir: false,
        });
    }
    v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmacion {
    Salir,
    CerrarBuffer,
    Entregar,
    /// Abrir el repositorio recién clonado (`App::proyecto_pendiente`).
    AbrirClonado,
    /// Restaurar las copias de recuperación de un corte anterior (`App::recuperables`).
    Recuperar,
    /// Borrar el archivo o la carpeta de `App::borrar_pendiente`.
    Borrar,
    /// git reset --soft HEAD~1.
    DeshacerCommit,
    /// Volver el archivo de `App::descartar_pendiente` al último commit.
    Descartar,
}

pub enum Modal {
    Paleta {
        filtro: String,
        sel: usize,
        opciones: Vec<OpcionPaleta>,
    },
    Abrir {
        filtro: String,
        sel: usize,
        archivos: Vec<String>,
        /// Índices (en `archivos`) marcados con Tab para abrir varios a la vez.
        marcados: BTreeSet<usize>,
    },
    Buscar {
        texto: String,
    },
    IrALinea {
        texto: String,
    },
    Confirmar {
        titulo: String,
        mensaje: String,
        que: Confirmacion,
    },
    Commit {
        mensaje: String,
    },
    Visor {
        titulo: String,
        lineas: Vec<Line<'static>>,
        desplazamiento: usize,
    },
    Menu {
        indice: usize,
        sel: usize,
    },
    /// Argumentos para un comando (tp.sh add-lib …) que corre en el deck.
    Argumentos {
        titulo: String,
        comando: String,
        texto: String,
    },
    /// Nuevo nombre (ruta relativa a la raíz) para un archivo o carpeta.
    Renombrar {
        origen: PathBuf,
        texto: String,
    },
    /// Editar → Renombrar en su ámbito: el nombre nuevo de la variable o función.
    RenombrarSimbolo {
        plan: jonesy_core::renombrar::Plan,
        texto: String,
        error: Option<String>,
    },
    /// Ctrl+Espacio: los nombres que completan la palabra del cursor, que empieza en
    /// `inicio` (posición en caracteres).
    Completar {
        inicio: usize,
        opciones: Vec<jonesy_core::completar::Candidato>,
        sel: usize,
    },
    /// Depurar → Vigilar: la expresión a agregar (o a quitar, si ya está).
    Vigilar {
        texto: String,
    },
    /// Exportar o importar las preferencias: la ruta del archivo.
    RutaPreferencias {
        importar: bool,
        texto: String,
    },
    /// Examen → Pausar: el código del docente (se muestra con asteriscos).
    CodigoPausa {
        texto: String,
    },
    /// Archivo → Guardar como: dónde guardar el buffer activo, relativo a la raíz.
    GuardarComo {
        texto: String,
    },
    /// Nombre del archivo (o carpeta) nuevo, relativo a la raíz.
    NuevoArchivo {
        texto: String,
        carpeta: bool,
    },
    /// Git → Clonar: URL y carpeta donde crear el clon; `campo` 0 = URL, 1 = destino.
    Clonar {
        url: String,
        destino: String,
        campo: usize,
    },
    /// Archivo → Abrir proyecto: navegador de directorios.
    AbrirProyecto {
        dir: PathBuf,
        filtro: String,
        sel: usize,
        entradas: Vec<EntradaDir>,
    },
    /// Diferencias entre dos versiones, lado a lado o unificadas (s alterna).
    Diff {
        titulo: String,
        filas: Vec<jonesy_core::diff::FilaDiff>,
        desplazamiento: usize,
        lado_a_lado: bool,
        /// Columnas desplazadas con ←/→ para leer líneas largas.
        desplazamiento_h: usize,
        /// Lenguaje para el resaltado (en diffs de varios archivos, el de cada uno).
        lenguaje: Lenguaje,
    },
    /// Ayuda → Bienvenida (y al primer inicio): si se muestra en cada inicio y qué falta
    /// del entorno (nombre, para qué, cómo instalarlo).
    Bienvenida {
        siempre: bool,
        faltan: Vec<(String, String, String)>,
    },
    /// Ayuda → Recorrido guiado: paso actual (ver `ayuda::RECORRIDO`).
    Recorrido {
        paso: usize,
    },
    /// Archivo → Simulacro de examen: minutos.
    Simulacro {
        texto: String,
    },
    /// Construir → Comparar con las salidas esperadas: un caso por fila.
    Casos {
        resultados: Vec<jonesy_core::casos::ResultadoCaso>,
        sel: usize,
    },
    /// Construir → Argumentos del programa.
    ArgsPrograma {
        texto: String,
    },
    /// Editar → Buscar en el proyecto (Ctrl+Shift+F).
    BuscarProyecto {
        texto: String,
        mayusculas: bool,
        palabra: bool,
    },
    /// Editar → Buscar y reemplazar (Ctrl+H).
    Reemplazar {
        buscar: String,
        reemplazo: String,
        /// 0: buscar; 1: reemplazar.
        campo: u8,
        mayusculas: bool,
        palabra: bool,
    },
    /// Archivo → Configuración del entorno: solapa (ver `PESTANAS_CONFIG`) y fila.
    Configuracion {
        pestana: usize,
        sel: usize,
    },
    /// Configuración del entorno → Apariencia → Tamaños de paneles: fila elegida.
    Paneles {
        sel: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nivel {
    Info,
    Ok,
    Aviso,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Luego {
    Nada,
    /// Compilar al guardar: sin abrir el panel ni cambiar de pestaña.
    Guardado,
    Ejecutar,
    Depurar,
    /// Correr los casos de entrada y salida esperada.
    Casos,
    /// La revisión rápida de un archivo (Alt+K): no hay programa que correr después.
    Revisar,
}

/// Cómo interpretar la salida de un objetivo de make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lectura {
    /// Sólo errores de gcc y del enlazador.
    Make,
    /// Construir → Probar: la salida de p1_test.
    Pruebas,
    /// Depurar → Revisar memoria con valgrind: la salida de valgrind.
    Memoria,
}

/// Dónde queda el informe de memoria de un programa que corre en la terminal.
#[derive(Debug, Clone)]
enum InformeMemoria {
    /// valgrind lo escribe en este archivo (`--log-file`).
    Valgrind(PathBuf),
    /// AddressSanitizer lo escribe en la terminal, con la salida del programa.
    Asan,
    /// Construir → Ejecutar con sanitizers (ASan y UBSan): el informe en la terminal, que
    /// tetsuo explica si está; si no, `asan::interpretar`.
    Sanitizers,
}

#[derive(Debug, Clone)]
enum Tarea {
    Compilar {
        luego: Luego,
    },
    /// Integración que corre al guardar (ripley, gaff, kaneda…).
    Integracion {
        nombre: String,
        archivo: PathBuf,
    },
    /// Acción de una herramienta (Alt+H) que termina en un visor, en diagnósticos o recargando
    /// el archivo.
    AccionHerramienta {
        integracion: String,
        titulo: String,
        archivo: PathBuf,
        modo: jonesy_core::integraciones::Modo,
    },
    Verificar {
        comando: String,
    },
    Explicar {
        codigo: String,
        enlace: Option<String>,
        herramienta: String,
        /// Lo que dijo la herramienta en la línea del alumno.
        hallazgo: String,
    },
    MemTrace {
        traza: PathBuf,
    },
    /// Objetivo de make lanzado desde la vista de proyecto o la paleta.
    Objetivo {
        comando: String,
        /// Cómo leer la salida además de los errores de gcc.
        lectura: Lectura,
    },
    /// Autoformato sobre una copia temporal del buffer.
    Formatear {
        archivo: PathBuf,
        temporal: PathBuf,
        version: u64,
    },
    /// Traducción de lo que imprimió el compilador (`traducir_compilacion`, daedalus) o un
    /// programa con sanitizers (`traducir_sanitizers`, tetsuo).
    Traducir {
        integracion: String,
        sanitizers: bool,
        /// El archivo activo (para los hallazgos sin archivo).
        analizado: PathBuf,
        /// La compilación que se traduce: si hubo otra, el resultado ya es viejo.
        compilacion: u64,
        /// Lo que imprimió el programa (para mostrarlo con el informe).
        texto: String,
    },
    /// Análisis del buffer sin guardar mientras se escribe (`en_vivo`, gaff).
    EnVivo {
        nombre: String,
        archivo: PathBuf,
        version: u64,
    },
}

pub struct BufferAbierto {
    pub buf: Buffer,
    pub cache: resaltado::Cache,
    /// Vista previa de Markdown: (versión renderizada, ancho, documento).
    pub preview: Option<(u64, u16, Documento)>,
    pub preview_desplazamiento: usize,
    /// Enlace elegido con Tab en la vista previa.
    pub preview_enlace: Option<usize>,
    pub ultimo_cambio: Instant,
    /// Un binario: la pestaña muestra el visor hexadecimal en lugar del texto.
    pub hex: Option<Box<VisorHex>>,
}

impl BufferAbierto {
    fn nuevo(buf: Buffer) -> BufferAbierto {
        BufferAbierto {
            buf,
            cache: Default::default(),
            preview: None,
            preview_desplazamiento: 0,
            preview_enlace: None,
            ultimo_cambio: Instant::now(),
            hex: None,
        }
    }
}

pub struct Consigna {
    pub ruta: PathBuf,
    pub fuente: String,
    pub doc: Option<(u16, Documento)>,
    pub desplazamiento: usize,
    /// Enlace elegido con Tab (RF-8.3).
    pub enlace: Option<usize>,
}

/// Solapas de Archivo → Configuración del entorno.
pub const PESTANAS_CONFIG: [&str; 4] = [
    "Integraciones y linters",
    "Plugins",
    "Compilador y formato",
    "Apariencia",
];

/// Una fila de la configuración: qué dice y qué hace Enter (o Espacio) sobre ella.
pub struct FilaConfig {
    pub titulo: String,
    pub valor: String,
    pub detalle: String,
    pub que: QueConfig,
}

#[derive(Debug, Clone, PartialEq)]
pub enum QueConfig {
    /// Activar o apagar la integración (índice en `App::integraciones`).
    Integracion(usize),
    Accion(Accion),
    /// Abrir un archivo en el editor.
    Abrir(PathBuf),
    /// Abrir `.jonesy.toml` (creándolo desde el ejemplo si no existe).
    EditarConfig,
    /// Abrir `.clang-format` (creándolo con el estilo de la cátedra si no existe).
    EditarClangFormat,
    Tema,
    OrientacionDoc,
    ReleerIntegraciones,
    /// Sólo informa.
    Nada,
}

/// Un simulacro de examen: cronómetro y avisos como en el examen, sin restricciones ni
/// sellado, y un resumen al terminar.
#[derive(Debug, Clone)]
pub struct Simulacro {
    pub inicio: Instant,
    pub duracion: Duration,
    avisos: BTreeSet<u64>,
    compilaciones: u32,
    con_errores: u32,
    ejecuciones: u32,
    pruebas: Option<(usize, usize)>,
}

/// El visor hexadecimal de un archivo binario (Ver → Visor hexadecimal, o abrir un
/// ejecutable, un `.o` o un `.a`).
#[derive(Debug, Clone)]
pub struct VisorHex {
    pub ruta: PathBuf,
    pub datos: Vec<u8>,
    pub resumen: String,
    /// Offset de la primera fila visible.
    pub inicio: usize,
    /// Byte bajo el cursor.
    pub cursor: usize,
    /// Largo de la coincidencia de la última búsqueda (resaltada desde el cursor).
    pub marca: usize,
    /// Información o símbolos en lugar de los bytes: (título, líneas, desplazamiento).
    pub detalle: Option<(String, Vec<String>, usize)>,
    /// Campo abierto: (es «ir a», texto); si no, buscar.
    pub entrada: Option<(bool, String)>,
    pub buscado: Vec<u8>,
    /// Bytes por fila y filas visibles del último dibujo.
    pub ancho: usize,
    pub alto: usize,
}

impl VisorHex {
    fn abrir(ruta: &Path) -> std::io::Result<VisorHex> {
        use std::io::Read;
        let mut datos = vec![];
        std::fs::File::open(ruta)?
            .take(jonesy_core::hex::LIMITE as u64)
            .read_to_end(&mut datos)?;
        Ok(VisorHex {
            resumen: jonesy_core::hex::resumen(ruta, &datos),
            ruta: ruta.to_path_buf(),
            datos,
            inicio: 0,
            cursor: 0,
            marca: 0,
            detalle: None,
            entrada: None,
            buscado: vec![],
            ancho: 16,
            alto: 20,
        })
    }

    /// Mueve el cursor y desplaza para que se vea.
    pub fn ir(&mut self, pos: usize) {
        let ancho = self.ancho.max(1);
        self.cursor = pos.min(self.datos.len().saturating_sub(1));
        let fila = self.cursor / ancho * ancho;
        if fila < self.inicio {
            self.inicio = fila;
        } else if fila >= self.inicio + ancho * self.alto.max(1) {
            self.inicio = fila + ancho - ancho * self.alto.max(1);
        }
    }

    fn mover(&mut self, delta: isize) {
        let p = (self.cursor as isize + delta).max(0) as usize;
        self.marca = 0;
        self.ir(p);
    }
}

/// Lo que espera a que se cargue el catálogo de reglas.
#[derive(Debug, Clone)]
enum PendienteCatalogo {
    Explicar(Box<Diagnostico>),
    Lista,
}

/// Operación con el repositorio remoto (corre en la terminal, por la autenticación).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpRemota {
    Subir,
    Traer,
}

/// Estado de la vigilancia de cuelgues (ver `App::vigilar_cuelgue`).
#[allow(dead_code)]
struct Vigia {
    texto: u64,
    cpu: u64,
    desde: Instant,
    avisado: bool,
}

pub struct Depuracion {
    pub gdb: Gdb,
    /// PTY propio del programa depurado (None en Windows: comparte la consola de GDB).
    pub pty: Option<PtyInferior>,
    pub marcos: Vec<Marco>,
    pub variables: Vec<Variable>,
    pub ubicacion: Option<(PathBuf, usize)>,
    pub consola: Vec<String>,
    pub entrada: String,
    /// true: el teclado va a la consola de GDB; false: al programa.
    pub foco_consola: bool,
    pub estado: String,
    pub traza: Option<Traza>,
    pub paso_traza: Option<usize>,
    pub tam_pty: (u16, u16),
    /// Se detuvo por una señal dentro de código sin fuente (libc): al llegar los marcos se
    /// salta al primero del proyecto.
    pub buscar_fuente: bool,
    /// Archivo donde bishop deja la memoria de cada parada; None si bishop no está (queda la
    /// traza de mem-trace).
    pub bishop: Option<PathBuf>,
    /// La memoria de la última parada según bishop, o por qué no se pudo tomar.
    pub memoria: Option<Result<jonesy_core::catscan::Paso, String>>,
    /// Se editó el código después de compilar lo que se depura: las líneas ya no coinciden y
    /// hay que reiniciar (recompilar) para depurar la versión nueva.
    pub codigo_cambiado: bool,
}

/// En qué está el depurador, para decírselo al alumno con qué puede hacer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaseDepuracion {
    Iniciando,
    Corriendo,
    Detenido,
    Fallo,
    Termino,
}

impl Depuracion {
    pub fn fase(&self) -> FaseDepuracion {
        if self.gdb.corriendo {
            FaseDepuracion::Corriendo
        } else if self.estado.starts_with("terminó") {
            FaseDepuracion::Termino
        } else if self.estado.starts_with("señal") {
            FaseDepuracion::Fallo
        } else if self.ubicacion.is_some() {
            FaseDepuracion::Detenido
        } else {
            FaseDepuracion::Iniciando
        }
    }
}

pub struct EstadoExamenUi {
    pub estado: EstadoExamen,
    pub avisos_dados: BTreeSet<u64>,
    pub ultimo_autoguardado: Instant,
    pub entregando: bool,
}

#[derive(Default)]
pub struct PanelGit {
    pub sel: usize,
    pub log: Option<Vec<Commit>>,
    pub sel_log: usize,
    /// Commit marcado con m en el log: Enter sobre otro muestra el diff entre ambos.
    pub marcado: Option<String>,
}

/// Zonas clicables registradas en el último dibujo.
#[derive(Default)]
pub struct Zonas {
    pub menu: Vec<(Rect, usize)>,
    pub botones: Vec<(Rect, Accion)>,
    pub pestanas_buffers: Vec<(Rect, usize)>,
    /// Pestañas Archivos / Proyecto de la barra izquierda.
    pub pestanas_nav: Vec<(Rect, PestanaNav)>,
    /// Lista de la barra izquierda: (área, primera fila visible).
    pub lista_nav: Option<(Rect, usize)>,
    /// Botón × de cada pestaña.
    pub cierres_buffers: Vec<(Rect, usize)>,
    /// Flechas ‹ › de desborde de la barra de pestañas (desplazamiento −1 / +1).
    pub desborde_pestanas: Vec<(Rect, isize)>,
    pub pestanas_inferior: Vec<(Rect, Pestana)>,
    pub editor: Option<ZonaEditor>,
    pub preview: Option<Rect>,
    pub lista_inferior: Option<(Rect, usize)>,
    pub lista_lateral: Option<(Rect, usize)>,
    pub deck: Option<Rect>,
    /// Entradas elegibles del menú abierto: (zona, índice en `items`).
    pub items_menu: Vec<(Rect, usize)>,
    pub modal_items: Option<(Rect, usize)>,
    pub botones_depurador: Vec<(Rect, Accion)>,
    /// Botón [×] de cada panel que se puede cerrar.
    pub cierres_paneles: Vec<(Rect, PanelCerrable)>,
}

/// Los paneles con botón de cierre. El editor no: siempre hay uno.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelCerrable {
    Navegador,
    Consigna,
    QuickDoc,
    Inferior,
    Lateral,
    Preview,
}

#[derive(Clone, Copy)]
pub struct ZonaEditor {
    pub texto: Rect,
    pub gutter: Rect,
}

pub struct App {
    pub proyecto: Proyecto,
    pub sim: Simbolos,
    pub buffers: Vec<BufferAbierto>,
    pub activo: usize,
    pub consigna: Option<Consigna>,
    pub consigna_visible: bool,
    pub foco: Foco,
    pub pestana: Pestana,
    pub panel_inferior: bool,
    /// Tamaños de los paneles (mouse, Configuración del entorno → Apariencia → Tamaños de paneles, `.jonesy.toml`).
    pub paneles: TamPaneles,
    /// Barra izquierda visible y su pestaña.
    pub navegador: Option<PestanaNav>,
    pub explorador: Explorador,
    pub vista_proyecto: VistaProyecto,
    /// Releer la estructura cuando termine el comando del deck (tp.sh add-lib …).
    refrescar_estructura: bool,
    /// Opciones de arranque (para reabrir otro proyecto con las mismas).
    pub opciones: Opciones,
    /// Documentación del proyecto (`doc/api.json` de corbel) y su vigencia.
    pub doc: Option<jonesy_core::documentacion::DocProyecto>,
    pub estado_doc: jonesy_core::documentacion::EstadoDoc,
    doc_modificado: Option<std::time::SystemTime>,
    /// Cómo generar la documentación (se recalcula al cargarla y al releer la estructura).
    comando_doc: Option<String>,
    /// Última vista elegida en los diffs (lado a lado o unificada).
    pub preferir_lado_a_lado: bool,
    /// Archivo o carpeta a borrar si se confirma.
    borrar_pendiente: Option<PathBuf>,
    /// Copias de recuperación pendientes de restaurar o descartar: (archivo, copia).
    pub recuperables: Vec<(PathBuf, PathBuf)>,
    /// Destino de un `git clone` en curso en el deck.
    clonando: Option<PathBuf>,
    /// Proyecto a abrir si se confirma (después de clonar).
    proyecto_pendiente: Option<PathBuf>,
    pub lateral: Option<Lateral>,
    pub quickdoc_visible: bool,
    pub quickdoc_posicion: PosicionDoc,
    pub vista: Vista,
    pub preview_markdown: bool,
    /// Compilar cada vez que se guarda un .c o .h (Alt+B o el botón de la barra).
    pub compilar_al_guardar: bool,
    /// Se guardó un .c o .h con compilar al guardar: se compila en el próximo tic (así
    /// F6, que también guarda, no compila dos veces).
    compilar_tras_guardar: bool,
    /// Se guardó mientras compilaba: otra vez al terminar.
    recompilar_al_terminar: bool,
    pub modal: Option<Modal>,
    pub mensaje: Option<(String, Nivel, Instant)>,
    pub portapapeles: String,
    pub busqueda: String,

    pub diag_compilador: Vec<Diagnostico>,
    /// Hallazgos de las integraciones: (herramienta, archivo) → diagnósticos.
    pub diag_herramientas: HashMap<(String, PathBuf), Vec<Diagnostico>>,
    /// Herramientas del ecosistema integradas como plugins (de fábrica, usuario, proyecto).
    pub integraciones: Vec<jonesy_core::integraciones::Integracion>,
    pub errores_integraciones: Vec<String>,
    pub diag_plugins: HashMap<PathBuf, Vec<Diagnostico>>,
    pub sel_problema: usize,
    pub sel_regla: usize,
    pub salida: Vec<(String, bool)>,
    pub titulo_salida: String,
    pub salida_desplazamiento: usize,
    /// Integraciones que no se pudieron lanzar (código 127): no se reintentan.
    integraciones_ausentes: BTreeSet<String>,
    /// Archivos guardados mientras una integración ya los analizaba: se repite una vez.
    integraciones_pendientes: BTreeSet<(String, PathBuf)>,
    /// Integraciones lentas programadas para después del último guardado.
    integraciones_programadas: HashMap<(String, PathBuf), Instant>,
    /// Compilaciones terminadas: la traducción de una vieja se descarta.
    compilaciones: u64,
    /// Versión de cada buffer analizada (o en análisis) en vivo.
    analizado_en_vivo: HashMap<PathBuf, u64>,
    /// Versión de cada buffer C cuya estructura (llaves, cadenas, comentarios) ya se revisó.
    estructura_revisada: HashMap<PathBuf, u64>,
    /// Integraciones cuyo análisis en vivo falló (una versión sin `--stdin`): quedan sólo
    /// al guardar.
    en_vivo_rotas: BTreeSet<String>,

    pub terminal: Option<Deck>,
    pub ejecucion: Option<Deck>,
    /// La pestaña Ejecución corre el programa del alumno (Ctrl+F5): al terminar se mira
    /// si se cortó por una señal.
    pub vigilar_programa: bool,
    /// El último programa se cortó por un error (violación de segmento, abort…): F5 lo
    /// depura sin detenerse en main, hasta la línea del fallo.
    pub ultimo_fallo: Option<&'static jonesy_core::fallos::Fallo>,
    /// Posiciones desde donde se saltó a una definición (Alt+← vuelve).
    pub historial_nav: Vec<(PathBuf, usize)>,
    /// Pestaña Esquema: fila elegida y símbolos del buffer activo (por ruta y versión).
    pub esquema_sel: usize,
    /// Última búsqueda en el proyecto: patrón, resultado y fila elegida.
    pub busqueda_proyecto: Option<(String, jonesy_core::busqueda::Resultado)>,
    pub sel_busqueda: usize,
    esquema_cache: Option<(Option<PathBuf>, u64, Vec<jonesy_core::simbolos::Simbolo>)>,
    /// Cuándo se lanzaron las últimas pruebas (para el SARIF de `[pruebas] sarif`).
    inicio_pruebas: Option<std::time::SystemTime>,
    /// El último aviso de error (para Ayuda → Reportar un problema).
    ultimo_error: Option<String>,
    /// Cómo terminó cada prueba en la última corrida (✓/✗ junto a su `TEST`).
    pub resultados_pruebas: HashMap<String, bool>,
    /// Expresiones vigiladas del depurador y su valor en la última parada.
    pub vigiladas: Vec<(String, Option<Result<String, String>>)>,
    /// El nombre bajo el cursor (o el mouse) mientras se depura y su valor.
    pub valor_cursor: Option<(String, Option<Result<String, String>>)>,
    /// Palabra bajo el mouse en el editor (gana a la del cursor hasta la próxima tecla).
    hover: Option<String>,
    /// El ejercicio de deckard de la consigna (si es uno).
    pub deckard: Option<jonesy_core::deckard::Ejercicio>,
    /// Pistas vistas de cada ejercicio de deckard (id → cuántas).
    pub pistas_vistas: HashMap<String, usize>,
    /// Archivo (relativo al repositorio) cuyos cambios se van a descartar.
    descartar_pendiente: Option<String>,
    /// Los atajos de `[atajos]` del proyecto: (tecla, acción, cómo se escribió).
    pub atajos_usuario: Vec<(crate::atajos::Atajo, Accion, String)>,
    /// Última compilación: cuándo terminó y cuántos errores dio (para avisar al entregar).
    ultima_compilacion: Option<(Instant, usize)>,
    /// Últimas pruebas: cuándo, cuántas pasan, cuántas fallan y si compilaron.
    ultimas_pruebas: Option<(Instant, usize, usize, bool)>,
    /// Correr hasta el cursor sin depuración en curso: dónde detenerse al arrancar.
    hasta_linea: Option<(PathBuf, usize)>,
    /// Push o pull corriendo en la terminal (al terminar se interpreta el resultado).
    git_remoto: Option<OpRemota>,
    /// Ver → Maximizar el panel (Alt+Z): el del foco ocupa todo el cuerpo.
    pub maximizado: bool,
    /// Términos del glosario que menciona la explicación abierta (g los ofrece).
    glosario_visor: Vec<usize>,
    /// Catálogo de reglas de las herramientas (se carga la primera vez que hace falta).
    pub catalogo: Option<Vec<jonesy_core::catalogo::Regla>>,
    cargando_catalogo: bool,
    /// Qué hacer cuando llegue el catálogo.
    pendiente_catalogo: Option<PendienteCatalogo>,
    /// Simulacro de examen en curso.
    pub simulacro: Option<Simulacro>,
    /// Último recordatorio de hacer commit.
    ultimo_recordatorio_commit: Instant,
    pub depuracion: Option<Depuracion>,
    pub breakpoints: BTreeSet<(PathBuf, usize)>,
    /// Marcadores de línea (1-based), como los breakpoints.
    pub marcadores: BTreeSet<(PathBuf, usize)>,
    /// Por ejercicio: archivo de entrada para Ctrl+F5 y argumentos del programa.
    pub entradas: HashMap<String, PathBuf>,
    pub argumentos: HashMap<String, String>,
    /// Archivo donde /usr/bin/time deja la medida de la última ejecución.
    medida: Option<PathBuf>,
    /// Revisar la memoria de un programa que lee del teclado: corre en la pestaña
    /// Ejecución y el informe se lee al terminar.
    informe_memoria: Option<InformeMemoria>,
    /// Vigilancia de un programa que usa la CPU sin mostrar nada (¿ciclo infinito?).
    vigia: Option<Vigia>,

    pub repo: Option<Repo>,
    pub git_estado: Option<jonesy_git::Estado>,
    /// Una acción de herramienta en curso y los archivos que había antes (ver
    /// `revisar_archivos_nuevos`).
    archivos_antes: Option<(String, BTreeSet<PathBuf>)>,
    /// Fechas de las carpetas que muestra el explorador (ver `Explorador::huella`).
    huella_explorador: Vec<(PathBuf, Option<std::time::SystemTime>)>,
    git_marca: Option<(std::time::SystemTime, std::time::SystemTime)>,
    ultimo_sondeo_git: Instant,
    pub git: PanelGit,

    pub examen: Option<EstadoExamenUi>,
    pub telemetria: Option<Telemetria>,
    ultimo_cursor: (String, usize, usize),
    ultimo_cursor_registrado: Instant,

    pub registro: Registro,
    plugins: Option<Servicio>,
    pub comandos_plugins: Vec<ComandoPlugin>,

    procesos: HashMap<u64, Tarea>,
    siguiente_id: u64,
    tx: Sender<Aviso>,

    pub areas: Areas,
    pub zonas: Zonas,
    pub tam: (u16, u16),
    arrastre: Option<Arrastre>,
    ultimo_clic: Option<(Instant, u16, u16)>,
    esc_pendiente: Option<Instant>,
    /// La rueda del mouse movió la vista: no forzar el cursor a la vista hasta la próxima tecla.
    pub desplazado_por_mouse: bool,
    /// Primera pestaña visible cuando no entran todas.
    pub primera_pestana: usize,
    /// Funciones declaradas en el buffer activo (quick-doc): (buffer, versión, funciones).
    pub funciones_usuario: Option<(usize, u64, Vec<jonesy_doc::Funcion>)>,
    pub salir: bool,
    pub inicio: Instant,
}

#[derive(Clone, Copy)]
enum Arrastre {
    Seleccion,
    Separador(crate::layout::Separador),
}

impl App {
    pub fn avisar(&mut self, texto: impl Into<String>, nivel: Nivel) {
        let texto = texto.into();
        if nivel == Nivel::Error {
            self.ultimo_error = Some(texto.clone());
        }
        self.mensaje = Some((texto, nivel, Instant::now()));
    }

    fn tel(&self, e: TelemetryEvent) {
        if let Some(t) = &self.telemetria {
            t.registrar(e);
        }
    }

    pub fn modo(&self) -> Modo {
        Modo::de_tamano(self.tam.0, self.tam.1)
    }

    pub fn buf(&self) -> &BufferAbierto {
        &self.buffers[self.activo]
    }

    pub fn buf_mut(&mut self) -> &mut BufferAbierto {
        &mut self.buffers[self.activo]
    }

    fn id_buffer(&self, i: usize) -> String {
        self.buffers[i].buf.id(&self.proyecto.raiz)
    }

    fn proximo_id(&mut self) -> u64 {
        let id = self.siguiente_id;
        self.siguiente_id += 1;
        id
    }

    fn lanzar(&mut self, comando: &str, tarea: Tarea) -> u64 {
        self.lanzar_con(comando, tarea, &[])
    }

    fn lanzar_con(&mut self, comando: &str, tarea: Tarea, entorno: &[(&str, &str)]) -> u64 {
        self.lanzar_con_entrada(comando, tarea, entorno, None)
    }

    fn lanzar_con_entrada(
        &mut self,
        comando: &str,
        tarea: Tarea,
        entorno: &[(&str, &str)],
        entrada: Option<String>,
    ) -> u64 {
        let id = self.proximo_id();
        self.procesos.insert(id, tarea);
        let tx = self.tx.clone();
        let (txp, rxp) = std::sync::mpsc::channel::<Salida>();
        std::thread::spawn(move || {
            for s in rxp {
                if tx.send(Aviso::Proceso(s)).is_err() {
                    break;
                }
            }
        });
        proceso::lanzar_con_entrada(id, comando, &self.proyecto.raiz, entorno, entrada, txp);
        id
    }

    pub fn examen_en_pausa(&self) -> bool {
        self.examen
            .as_ref()
            .is_some_and(|e| e.estado.pausado_desde.is_some())
    }

    /// Todos los diagnósticos, por archivo y línea.
    pub fn diagnosticos(&self) -> Vec<&Diagnostico> {
        let mut v: Vec<&Diagnostico> = self
            .diag_compilador
            .iter()
            .chain(self.diag_herramientas.values().flatten())
            .chain(self.diag_plugins.values().flatten())
            .collect();
        // Varias herramientas informan lo mismo (ripley incluye las reglas de gaff y de
        // kaneda): la misma regla en la misma línea se muestra una vez, prefiriendo la
        // versión con categoría y enlace al apunte.
        let clave = |d: &Diagnostico| d.codigo.clone().unwrap_or_else(|| d.mensaje.clone());
        v.sort_by(|a, b| {
            (
                &a.archivo,
                a.linea,
                clave(a),
                a.enlace.is_none(),
                a.categoria.is_none(),
            )
                .cmp(&(
                    &b.archivo,
                    b.linea,
                    clave(b),
                    b.enlace.is_none(),
                    b.categoria.is_none(),
                ))
        });
        v.dedup_by(|b, a| a.archivo == b.archivo && a.linea == b.linea && clave(a) == clave(b));
        v.sort_by(|a, b| {
            (&a.archivo, a.linea, a.severidad).cmp(&(&b.archivo, b.linea, b.severidad))
        });
        v
    }

    /// Diagnósticos de una línea (0-based) del buffer activo.
    pub fn diagnosticos_linea(&self, ruta: &Path, linea: usize) -> Vec<&Diagnostico> {
        self.diagnosticos()
            .into_iter()
            .filter(|d| {
                d.linea == linea + 1 && d.archivo.as_deref().is_some_and(|a| mismo_archivo(a, ruta))
            })
            .collect()
    }

    /// Nombres de las tareas en segundo plano, para la barra de estado.
    pub fn tareas_en_curso(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .procesos
            .values()
            .filter_map(|t| match t {
                Tarea::Compilar { .. } => Some("compilando".into()),
                Tarea::Integracion { nombre, .. } => Some(nombre.clone()),
                Tarea::AccionHerramienta { integracion, .. } => Some(integracion.clone()),
                Tarea::Verificar { .. } => Some("verificando".into()),
                Tarea::Explicar { .. } => Some("explicando".into()),
                Tarea::MemTrace { .. } => Some("mem-trace".into()),
                Tarea::Objetivo { .. } => Some("make".into()),
                Tarea::Formatear { .. } => Some("formateando".into()),
                Tarea::Traducir { integracion, .. } => Some(integracion.clone()),
                // Corre a cada pausa al escribir: en la barra sería un parpadeo.
                Tarea::EnVivo { .. } => None,
            })
            .collect();
        v.extend(
            self.integraciones_programadas
                .keys()
                .map(|(n, _)| n.clone()),
        );
        v.sort();
        v.dedup();
        v
    }

    pub fn activo_ruta(&self) -> Option<PathBuf> {
        self.buf().buf.ruta.clone()
    }

    fn cambiar_foco(&mut self, f: Foco) {
        if self.foco != f {
            self.tel(TelemetryEvent::FocusChange {
                panel: self.foco.nombre().into(),
                focused: false,
            });
            self.foco = f;
            self.tel(TelemetryEvent::FocusChange {
                panel: f.nombre().into(),
                focused: true,
            });
        }
    }

    fn copiar_texto(&mut self, t: String) {
        if self.proyecto.config.interfaz.osc52 {
            sistema::osc52(&t);
        }
        self.portapapeles = t;
    }
}
