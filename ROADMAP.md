# Hoja de ruta de jonesy

## Objetivo

Hacer confiable el recorrido que más usa un estudiante de Programación I: abrir un TP, editar, entender el primer error, ejecutar y probar el programa, y recuperar el trabajo si se corta la conexión. En modo examen, una entrega confirmada tiene que contener los archivos que el estudiante acaba de guardar y poder verificarse después.

jonesy ya cubre ese recorrido con un binario Rust, diagnósticos en español, ayuda contextual offline, terminal integrada y depuración. El workspace separa la TUI, el núcleo, la terminal, Git, los plugins y la telemetría. El mayor retorno está en endurecer esos flujos y mejorar la devolución de las pruebas. Los presupuestos de rendimiento y los casos de uso existentes sirven como criterios de aceptación. [README](README.md) · [Casos de uso](docs/casos_de_uso.md) · [Criterios de aceptación](jonesy_spec.md#12-criterios-de-aceptación-globales)

## Hallazgos

| Prioridad | Hallazgo | Consecuencia |
| --- | --- | --- |
| P0 | El guardado previo bloquea la compilación y la entrega ante un fallo. La confirmación de entrega se persiste después de verificar el TAR y su SHA-256. [Examen](crates/jonesy-tui/src/app/examen.rs) · [Empaquetado](crates/jonesy-core/src/entrega.rs) | Si falla una escritura, el alumno conserva el texto editable y puede reintentar. Al reabrir, el estado persistido indica si se confirmó. |
| P0 | La bitácora devuelve errores de E/S y conserva lo pendiente entre reintentos. El manifiesto usa los mismos bytes que se guardan en el TAR. [Telemetría](crates/jonesy-telemetry/src/lib.rs) · [Verificador](crates/jonesy-core/src/verificar_entrega.rs) | El flujo muestra fallas de sellado y comprueba los archivos antes de confirmar la entrega. |
| P0 | Las dos pruebas de desconexión por `SIGHUP` agotaban el plazo local. El entorno rechazaba el `send` que avisaba al hilo de señales y la prueba podía elegir la raíz del repositorio que contiene su directorio temporal. [Prueba de corte](crates/jonesy-bin/tests/corte.rs) · [Manejo de señales](crates/jonesy-tui/src/sistema.rs#L84) | El cambio resolvió ambos problemas y las dos pruebas pasan localmente. Queda pendiente la validación en CI. |
| P1 | El workflow de CI incluye seis guiones en terminal real. El modo de verificación ejecuta los guiones en un directorio temporal y captura la pantalla al fallar. [CI](.github/workflows/ci.yml) · [Casos grabados](docs/casos/README.md#verificar-los-guiones) | Una aserción de pantalla fallida interrumpe el job y deja una captura para diagnosticarla. La primera ejecución en GitHub queda pendiente. |
| P1 | Los ocho crates declaran el Rust mínimo del workspace. Rust 1.88.0 pasó con el lockfile en los cinco destinos. Los cuatro paquetes publicados de v0.1.0 coincidieron con `SHA256SUMS`. [Manifiesto](Cargo.toml) · [Matriz de plataformas](docs/plataformas.md#matriz-de-validación) | Quedan por comprobar los recorridos interactivos en Windows con UCRT64 y en macOS. |
| P2 | `app.rs` quedó en 1.200 líneas con los métodos de `App` repartidos por área en `app/`, y `dibujo.rs` en 480 con `dibujo/`. El estado sigue concentrado en `App` y quedan funciones largas como `accion`, `fin_proceso` y `dibujar_editor`. [Aplicación TUI](crates/jonesy-tui/src/app.rs) · [Arquitectura](README.md#arquitectura) | Los cambios en el ciclo de trabajo todavía tocan varios estados de `App`. Conviene reducir ese estado a medida que se cubren y corrigen los flujos. |

## Plan de acción

P0 cubre pérdida de trabajo y entregas incorrectas. P1 prepara la validación del próximo release. P2 mejora el flujo pedagógico y el mantenimiento. Los tamaños son relativos: **S** para un cambio acotado, **M** para un flujo con pruebas y **L** para trabajo que conviene dividir en varios PR.

### 1. Proteger el trabajo del alumno · P0

- **Recuperación por corte (M) · implementada y verificada localmente.** El hilo de señales se despierta con `write`, cada PTY recibe su propio estado, configuración y raíz de proyecto, y los fallos muestran la pantalla y el código de salida. Las pruebas reabren el proyecto y verifican el contenido, el cursor, la posición del quick-doc y el `SessionEnd` de la bitácora del corte. Ambos escenarios pasan en serie y en paralelo en Linux local. **Cierre pendiente:** corrida de CI. [CU-26](docs/casos/CU-26-recuperar-tras-un-corte.md)
- **Guardado previo a operaciones (M) · implementado.** La compilación y la entrega se detienen y muestran el archivo cuando falla el guardado. El texto sigue disponible para corregir el problema y reintentar. La entrega pide una ruta para el texto sin nombre y vuelve a mostrar la vista previa al pedirla de nuevo. Cada escritura usa un temporal único en el directorio de destino. Las pruebas inducen una falla y verifican el contenido que reciben el compilador, el verificador y el paquete tras el reintento. [Guardado atómico](crates/jonesy-core/src/buffer.rs#L1002) · [Pruebas de la TUI](crates/jonesy-tui/tests/app.rs)
- **Entrega verificable y reintentable (L) · implementada.** El IDE usa el verificador de la CLI sobre el TAR y su SHA-256 antes de confirmar el estado. El registro del intento permite revertir una publicación parcial y la bitácora conserva los eventos entre reintentos. Las pruebas cubren errores de guardado, bitácora, paquete y estado, además de la reapertura del examen y el contrato de `jonesy verificar --json`. [Contrato de entrega](docs/entrega.md) · [Verificador](crates/jonesy-core/src/verificar_entrega.rs)

### 2. Validar el release con flujos reales · P1

- **Pruebas de punta a punta en CI (M) · implementadas y verificadas localmente.** El modo `--verificar` ejecuta CU-02, CU-08, CU-14, CU-26 y CU-29 en Linux desde el workflow. Otro job exige que GDB pueda detener un proceso real antes de ejecutar CU-17. Cada fallo devuelve un código distinto de cero y publica la pantalla y el último paso como artefacto. El workflow comprueba que el checkout queda limpio. **Cierre pendiente:** primera corrida en GitHub. [Guiones](docs/casos/grabador/guiones.py) · [Workflow](.github/workflows/ci.yml)
- **Instalación y plataformas (M) · verificación manual pendiente.** Rust 1.88.0 se comprobó con el lockfile en los cinco destinos. Se validaron el inventario, el contenido y los hashes del release publicado. El workflow comprueba cada binario extraído y coteja los hashes antes de publicar. La matriz distingue el recorrido Linux de los chequeos cruzados y las comprobaciones en runners. **Cierre pendiente:** primera corrida del workflow actualizado y recorridos interactivos en Windows con UCRT64 y en macOS. Si la E/S del inferior bloquea el recorrido de Windows, registrar el caso al evaluar ConPTY. [Release](.github/workflows/release.yml) · [Matriz de plataformas](docs/plataformas.md)
- **Presupuestos de rendimiento (S) · implementado y verificado localmente.** `bin/bench-tui` y `bin/estres-sesiones` aceptan `--resultados` y guardan un JSON con cada medición, su presupuesto vigente, el commit y el entorno. `bin/mediciones.py` resume una corrida y compara dos, y avisa cuando cambian la CPU, los núcleos o los parámetros. El job de presupuestos publica la tabla en el resumen y sube `presupuestos-<sha>` como artefacto aunque falle una medición. Una medición que no se puede registrar cuenta como falla. **Cierre pendiente:** primera corrida en GitHub y 100 sesiones en el servidor de cátedra con `--resultados` antes del despliegue. [Resultados comparables](README.md#resultados-comparables) · [Mediciones](bin/mediciones.py)

### 3. Mejorar la práctica cotidiana · P2

- **Comparación de salidas (S).** Implementar primero el ítem 67 de pendientes. Mostrar espacios finales, CRLF y ausencia de salto final en el diff. **Cierre:** con casos preparados para esas diferencias, la primera divergencia se puede reconocer por teclado a 80×24. [CU-13](docs/casos/CU-13-comparar-salidas.md)
- **Pruebas desde la consigna y depuración puntual (dos cambios M).** Proponer pares de entrada y salida a partir de bloques explícitos en Markdown, con vista previa y confirmación antes de crear archivos (ítem 70). Luego permitir depurar el `TEST` bajo el cursor reutilizando la selección individual existente (ítem 71). **Cierre:** un ejemplo de la consigna se convierte en un caso ejecutable y un test que falla abre GDB sobre ese test sin correr los demás. [Pendientes](PENDIENTES.md#mejoras-de-calidad-de-vida-qol) · [CU-14](docs/casos/CU-14-correr-las-pruebas.md)
- **Modularización incremental (M por área).** Empezar por construcción y ejecución en `jonesy-tui`. Mover juntos el despacho de comandos, el estado de la tarea y el tratamiento de su resultado. Aprovechar las pruebas de `App` para cubrir reintentos y fallas antes de mover lógica. **Cierre:** cada PR conserva el comportamiento de los flujos cubiertos y reduce el estado de construcción o ejecución manejado directamente por `App`. [Pruebas de la TUI](crates/jonesy-tui/tests/app.rs)

## Orden de implementación

El siguiente cambio de código es la comparación de salidas (P2). La validación interactiva de Windows y macOS queda pendiente de equipos con esos sistemas. Antes de publicar un release para uso en exámenes deben pasar los recorridos de recuperación y entrega en CI, quedar documentado el alcance por plataforma y guardarse la medición de 100 sesiones en el servidor de cátedra.

Las integraciones externas con dredd y corbel quedan para coordinación posterior. Dentro de P2, conviene empezar por el diff de salidas y usar los cambios siguientes para modularizar las áreas que se tocan. [Dependencias externas](PENDIENTES.md#lo-que-queda-fuera-del-perfil-estudiante)

## Verificación de partida

- Revisión estática sobre `4b5a4b2`. Las comprobaciones locales se ejecutaron en Fedora con Rust 1.100.0 y dependencias de Cargo en caché.
- `cargo fmt --all -- --check` y `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` terminaron correctamente. Cargo emitió advertencias de manifiesto.
- `cargo test --workspace --locked --offline --no-fail-fast` terminó con **325 pruebas aprobadas y 8 fallidas**. Fallaron las dos pruebas de `corte.rs`, la sesión real de GDB y cinco recorridos de depuración en la TUI. Una comprobación directa con `gdb -nx -batch -ex 'set startup-with-shell off' -ex run --args /bin/true` confirmó que este entorno deniega `ptrace`. Las dos pruebas de corte también agotaron el plazo con `--test-threads=1` y `SHELL=/bin/sh`. La causa del timeout de `SIGHUP` sigue abierta.
- La validación local cubre Linux. Los resultados de CI remota, artefactos publicados, pruebas manuales en Windows y macOS y presupuestos vigentes requieren verificación propia.

## Verificación de la recuperación por corte

- `cargo test --locked --offline -p jonesy-bin --test corte` pasó en paralelo y con `--test-threads=1`.
- Pasaron formato, Clippy y 327 pruebas del workspace. Se excluyeron seis pruebas que requieren GDB con `ptrace`, restringido en este entorno. La corrida de CI con el cambio queda pendiente.

## Verificación de los presupuestos

- `SEGUNDOS=2 SHELL=/bin/sh bin/bench-tui --resultados …` y `bin/estres-sesiones --sesiones 5 --resultados …` pasaron en Fedora y generaron los JSON. `bin/mediciones.py resumen` y `comparar` los leyeron.
- Con `JONESY_MEDICIONES` apuntando a una ruta inexistente, el benchmark terminó con código 1.
- Pasaron formato y Clippy de `jonesy-bin`. La corrida del job en CI queda pendiente.
