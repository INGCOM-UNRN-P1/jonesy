# Changelog

Todos los cambios notables de este proyecto se documentan en este archivo.
Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/);
versiones según la política uniforme `<año-release.minor>` (`AAAA-L.M`).

## [2027-A.0] - 2026-12-02

Primera versión con registro de cambios; lo anterior está en el historial de git.

### Agregado

- **manual**: dibujar a Jonesy en la portada (`a8c3b75`)
- **manual**: armar un manual mdBook desde el README y docs/ (`11c695e`)
- **bench**: guardar resultados comparables con commit y entorno (`0c11378`)
- **bench**: registrar cada medición con su presupuesto en JSONL (`61ee924`)
- **casos**: verificar guiones en una terminal temporal (`a884c26`)
- **mouse**: botón para cerrar cada panel (`98488bb`)
- **ayuda**: F1 en un hallazgo de gaff dice cómo aceptarlo con justificación (`e5ef4ff`)
- **depurador**: estado visible y reiniciar cuando cambia el código (`4e45509`)
- **archivo**: guardar como y guardar el buffer sin nombre del inicio (`6e9eee9`)
- **depurador**: memoria en vivo con bishop en cada paso (Ola 42) (`ba8248b`)
- **compilar**: Alt+K revisa sólo el archivo activo (`add77d7`)
- **tema**: colores adaptados a terminales de 256 y 16 colores (`13c7518`)
- **editor**: errores de estructura del C sin compilar (`0ec7d23`)
- **doctor**: sanitizers, toolchain, variables de entorno y cabeceras de la cátedra (`2dd24d9`)
- diagnósticos en caliente, errores explicados por daedalus y ejecución con sanitizers (`cd7040e`)

### Cambiado

- **tui**: extraer submódulos dibujo/lateral.rs y dibujo/diff.rs (`08b5a45`)

### Corregido

- **buffer**: reintentar persist ante PermissionDenied en Windows (`35a7db2`)
- **entrega**: verificar y confirmar los paquetes de forma recuperable (`dafb45c`)
- **telemetria**: propagar fallas de escritura y permitir reintentos (`32e5d64`)
- **guardado**: detener la compilación y la entrega ante errores (`c86dd41`)
- **sesion**: recuperar el trabajo tras un corte por SIGHUP (`00a1813`)
- **proyecto**: relativa entiende rutas sin canonizar (`a8719c4`)
- **explorador**: mostrar los archivos creados desde afuera y avisar lo que crea una herramienta (`18fdfed`)
- **editor**: los hallazgos siguen a su línea al agregar o quitar líneas (`74001c8`)
- **core**: despojar secuencias ansi antes de interpretar informes de asan y valgrind (`588e71b`)
- **deck**: separar texto visible de salida_completa para no alterar parser vt100 (`6570f9c`)
- **deck**: retener salida acumulada en buffer para diagnósticos de memoria y sanitizers (`04a8322`)
- **clippy**: simplificar if anidado en parseo de pruebas (`7a9ae41`)
- **pruebas**: no cerrar diagnostico de p1_test ante mensajes intercalados de make (`db81c58`)

### Documentación

- **readme**: enlazar el manual publicado (`21feba5`)
- **rendimiento**: documentar los resultados comparables (`0b806d0`)
- **plataformas**: registrar la validación de instalación (`5c21db5`)
- **readme**: actualizar información de contacto (`33ecef3`)
- **menus**: el cierre de paneles en su propia sección (`03bbee1`)
- PENDIENTES con el cierre de paneles con el mouse (`445589b`)
- PENDIENTES con la prueba corte, que falla sólo en esta máquina (`b9a39f8`)
- PENDIENTES con el CI de Windows y macOS (Ola 49) (`54ea2fc`)
- PENDIENTES con los hallazgos de uso (guardar como, hallazgos, depurador, explorador, gaff:ignore) (`c9b9dee`)
- PENDIENTES con la memoria en vivo de bishop (Ola 42) y la QoL #78 (`2b4bc22`)
- **menus**: Construir tiene 15 acciones desde Alt+K (`f2e11e8`)
- PENDIENTES con la Ola 41 (estructura sin compilar, terminal pura, Alt+K) (`9851d7d`)
- PENDIENTES con la Ola 7 (en caliente, daedalus, sanitizers, doctor) y QoL #62 (`5049b80`)

### Mantenimiento

- **tui**: aplicar cargo fmt (`887222e`)
- **manual**: publicar el manual en GitHub Pages (`dcfb5e1`)
- **presupuestos**: publicar las mediciones como artefacto del commit (`a898368`)
- **casos**: validar teclado y depuración en el release publicado (`4087b30`)
- **release**: verificar los paquetes y sus huellas antes de publicar (`338757c`)
- **msrv**: declarar Rust 1.88 en todos los crates (`bab18be`)
- **casos**: ejecutar pruebas de punta a punta en Linux (`37d7a42`)
- **workflows**: actualizar actions a versiones con Node.js 24 (`4b5a4b2`)
- **lint**: activar clippy::missing_safety_doc en todos los crates (`c4ddf0e`)
- **app**: turnar las pruebas que cambian JONESY_ESTADO (`eb02617`)
- **app**: comparar rutas canónicas y aceptar las barras de Windows (`4d2f5a4`)
- **pruebas**: tope de 30 minutos por sistema. Ola 49 (`5a4d3d9`)
- **tema**: fijar el color verdadero en la prueba del tema turbo (`8c008df`)
- **windows**: permitir dead_code en constante de analizador vivo (`f07b1ef`)
- **tui**: silenciar dead_code en Windows y ampliar timeout de espera a 90s (`8721a5a`)
- **tui**: el estado de las pruebas se fija una vez (carrera con la de la bienvenida) (`624474b`)
