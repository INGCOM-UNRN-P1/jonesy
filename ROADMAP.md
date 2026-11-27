# Hoja de ruta de jonesy

## Objetivo

Hacer confiable el recorrido que más usa un estudiante de Programación I: abrir un TP, editar, entender el primer error, ejecutar y probar el programa, y recuperar el trabajo si se corta la conexión. En modo examen, una entrega confirmada tiene que contener los archivos que el estudiante acaba de guardar y poder verificarse después.

jonesy ya cubre ese recorrido con un binario Rust, diagnósticos en español, ayuda contextual offline, terminal integrada y depuración. El workspace separa la TUI, el núcleo, la terminal, Git, los plugins y la telemetría. El mayor retorno está en endurecer esos flujos y mejorar la devolución de las pruebas. Los presupuestos de rendimiento y los casos de uso existentes sirven como criterios de aceptación. [README](README.md) · [Casos de uso](docs/casos_de_uso.md) · [Criterios de aceptación](jonesy_spec.md#12-criterios-de-aceptación-globales)

## Hallazgos

| Prioridad | Hallazgo | Consecuencia |
| --- | --- | --- |
| P0 | La entrega llama a `guardar_todo()` e ignora el resultado. La compilación manual hace lo mismo. La entrega también ignora el error al persistir el estado de examen después de crear el paquete. [Examen](crates/jonesy-tui/src/app/examen.rs#L104) · [Guardado](crates/jonesy-tui/src/app.rs#L1836) · [Compilación](crates/jonesy-tui/src/app.rs#L2808) | Un fallo de escritura puede dejar que se compile o empaquete una versión anterior. El alumno puede recibir una confirmación cuyo estado no se restaure al reabrir. Hallazgo por lectura de código. |
| P0 | El escritor de telemetría descarta los errores de escritura, vaciado y sincronización. La entrega cierra la bitácora antes de empaquetar y el manifiesto calcula los hashes en una lectura distinta de la que alimenta el TAR. [Telemetría](crates/jonesy-telemetry/src/lib.rs#L208) · [Empaquetado](crates/jonesy-core/src/entrega.rs#L101) | Un error de E/S puede aparecer tarde o quedar sin informar. También hay una ventana para que los bytes archivados difieran de los que se usaron para el manifiesto. Hallazgo por lectura de código. |
| P0 | Las dos pruebas de desconexión por `SIGHUP` agotaban el plazo local. El entorno rechazaba el `send` que avisaba al hilo de señales y la prueba podía elegir la raíz del repositorio que contiene su directorio temporal. [Prueba de corte](crates/jonesy-bin/tests/corte.rs) · [Manejo de señales](crates/jonesy-tui/src/sistema.rs#L84) | El cambio resolvió ambos problemas y las dos pruebas pasan localmente. Queda pendiente la validación en CI. |
| P1 | La CI ya cubre formato, Clippy, Rust mínimo, tres sistemas y presupuestos. Los guiones de los 38 casos de uso comprueban lo que aparece en pantalla, pero el flujo de CI no los ejecuta y el grabador actual escribe documentación y grabaciones. [CI](.github/workflows/ci.yml) · [Grabador](docs/casos/grabador/grabar.py#L272) · [Casos grabados](docs/casos/README.md) | La suite puede pasar sin detectar una rotura en un recorrido completo con terminal real. |
| P1 | `Cargo.toml` fija Rust 1.88, los crates no heredan `rust-version` y el README indica 1.85. Existe un tag local `v0.1.0`, mientras el inventario todavía describe el primer release como pendiente. [Manifiesto](Cargo.toml) · [Instalación](README.md#instalación) · [Pendientes](PENDIENTES.md#lo-que-queda-fuera-del-perfil-estudiante) | La versión mínima que ve quien instala y la disponibilidad de paquetes requieren una única verificación antes de actualizar las instrucciones de instalación. |
| P2 | `app.rs` ronda las 7.900 líneas y reúne estado, guardado, construcción, diagnóstico, procesos y otros flujos. Ya existen módulos por área como `app/examen.rs` y `app/depurador.rs`. [Aplicación TUI](crates/jonesy-tui/src/app.rs) · [Arquitectura](README.md#arquitectura) | Los cambios en el ciclo de trabajo obligan a seguir varios estados y puntos de entrada. Conviene extraer módulos a medida que se cubren y corrigen esos flujos. |

## Plan de acción

P0 cubre pérdida de trabajo y entregas incorrectas. P1 prepara la validación del próximo release. P2 mejora el flujo pedagógico y el mantenimiento. Los tamaños son relativos: **S** para un cambio acotado, **M** para un flujo con pruebas y **L** para trabajo que conviene dividir en varios PR.

### 1. Proteger el trabajo del alumno · P0

- **Recuperación por corte (M) · implementada y verificada localmente.** El hilo de señales se despierta con `write`, cada PTY recibe su propio estado, configuración y raíz de proyecto, y los fallos muestran la pantalla y el código de salida. Las pruebas reabren el proyecto y verifican el contenido, el cursor, la posición del quick-doc y el `SessionEnd` de la bitácora del corte. Ambos escenarios pasan en serie y en paralelo en Linux local. **Cierre pendiente:** corrida de CI. [CU-26](docs/casos/CU-26-recuperar-tras-un-corte.md)
- **Guardado previo a operaciones (M).** Hacer que compilación y entrega respeten el resultado del guardado. Mostrar qué archivo falló, conservar el buffer editable y resolver los buffers modificados sin ruta antes de continuar con una entrega. Usar temporales únicos en el directorio de destino para que dos escrituras concurrentes no compartan el mismo archivo temporal. **Cierre:** ante una falla de escritura inducida, el texto sigue disponible y la operación se detiene. Al corregirla, el reintento usa la versión nueva. [Guardado atómico](crates/jonesy-core/src/buffer.rs#L982)
- **Entrega verificable y reintentable (L).** Propagar el resultado de escritura y sellado de la bitácora. Calcular los hashes con los mismos bytes que ingresan al TAR. Definir el punto de confirmación del paquete, su SHA-256 y el estado de examen, con recuperación de intentos parciales. Mantener el contrato de `jonesy verificar --json`. **Cierre:** el alumno recibe confirmación sólo cuando el verificador acepta el paquete y el estado se restaura al reabrir. Cubrir fallas de guardado, bitácora, paquete y persistencia del estado, seguidas de reintento. [Contrato de entrega](docs/entrega.md) · [Verificador](crates/jonesy-bin/src/verificar.rs)

### 2. Validar el release con flujos reales · P1

- **Pruebas de punta a punta en CI (M).** Reusar el grabador en un modo de verificación con salida temporal. Arrancar en Linux con apertura de TP, error explicado y ejecución de pruebas (CU-02, CU-08 y CU-14). Sumar recuperación y entrega (CU-26 y CU-29) al cerrar P0. Publicar la captura de terminal cuando falle un paso. Para las pruebas con GDB real, comprobar al inicio que el entorno permite depurar un proceso y exigir esa capacidad en el job dedicado. **Cierre:** la CI reproduce los pasos con dependencias explícitas, falla si una comprobación de pantalla no se cumple y deja limpio el checkout. [Guiones](docs/casos/grabador/guiones.py)
- **Instalación y plataformas (M).** Hacer que cada crate herede `rust-version` y verificar la versión efectiva con el lockfile antes de corregir la documentación. Comprobar los paquetes que genera el workflow, sus nombres y sus hashes. Probar en una máquina Windows con el entorno de la cátedra la instalación, `doctor`, compilación, entrada por teclado y depuración. Hacer un recorrido básico en macOS y dejar registrada la matriz de resultados. **Cierre:** instrucciones alineadas con los artefactos y capacidades verificadas por plataforma. Si la E/S del inferior en Windows bloquea el recorrido, abrir el trabajo de ConPTY con el caso reproducido. [Release](.github/workflows/release.yml) · [Plataformas](README.md#plataformas)
- **Presupuestos de rendimiento (S).** Guardar como artefactos de CI las mediciones que ya generan `bin/bench-tui` y `bin/estres-sesiones`, junto con el commit y el entorno. Ejecutar 100 sesiones en el servidor de cátedra antes del despliegue. **Cierre:** resultados comparables entre revisiones, con los umbrales vigentes y evidencia para la concurrencia prevista. [Presupuestos](README.md#rendimiento-10) · [Estrés](bin/estres-sesiones)

### 3. Mejorar la práctica cotidiana · P2

- **Comparación de salidas (S).** Implementar primero el ítem 67 de pendientes. Mostrar espacios finales, CRLF y ausencia de salto final en el diff. **Cierre:** con casos preparados para esas diferencias, la primera divergencia se puede reconocer por teclado a 80×24. [CU-13](docs/casos/CU-13-comparar-salidas.md)
- **Pruebas desde la consigna y depuración puntual (dos cambios M).** Proponer pares de entrada y salida a partir de bloques explícitos en Markdown, con vista previa y confirmación antes de crear archivos (ítem 70). Luego permitir depurar el `TEST` bajo el cursor reutilizando la selección individual existente (ítem 71). **Cierre:** un ejemplo de la consigna se convierte en un caso ejecutable y un test que falla abre GDB sobre ese test sin correr los demás. [Pendientes](PENDIENTES.md#mejoras-de-calidad-de-vida-qol) · [CU-14](docs/casos/CU-14-correr-las-pruebas.md)
- **Modularización incremental (M por área).** Empezar por construcción y ejecución en `jonesy-tui`. Mover juntos el despacho de comandos, el estado de la tarea y el tratamiento de su resultado. Aprovechar las pruebas de `App` para cubrir reintentos y fallas antes de mover lógica. **Cierre:** cada PR conserva el comportamiento de los flujos cubiertos y reduce el estado de construcción o ejecución manejado directamente por `App`. [Pruebas de la TUI](crates/jonesy-tui/tests/app.rs)

## Orden de implementación

El siguiente cambio de código es el guardado previo a compilación y entrega. La integridad del paquete se trabaja después de ese guardado. Los smoke tests de los TP y la revisión de instalación pueden avanzar en paralelo. Antes de publicar un release para uso en exámenes deben estar cerrados los tres puntos de P0, pasar los recorridos de recuperación y entrega en CI y quedar documentado el alcance por plataforma.

Las integraciones externas con dredd y corbel quedan para coordinación posterior. Dentro de P2, conviene empezar por el diff de salidas y usar los cambios siguientes para modularizar las áreas que se tocan. [Dependencias externas](PENDIENTES.md#lo-que-queda-fuera-del-perfil-estudiante)

## Verificación de partida

- Revisión estática sobre `4b5a4b2`. Las comprobaciones locales se ejecutaron en Fedora con Rust 1.100.0 y dependencias de Cargo en caché.
- `cargo fmt --all -- --check` y `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` terminaron correctamente. Cargo emitió advertencias de manifiesto.
- `cargo test --workspace --locked --offline --no-fail-fast` terminó con **325 pruebas aprobadas y 8 fallidas**. Fallaron las dos pruebas de `corte.rs`, la sesión real de GDB y cinco recorridos de depuración en la TUI. Una comprobación directa con `gdb -nx -batch -ex 'set startup-with-shell off' -ex run --args /bin/true` confirmó que este entorno deniega `ptrace`. Las dos pruebas de corte también agotaron el plazo con `--test-threads=1` y `SHELL=/bin/sh`. La causa del timeout de `SIGHUP` sigue abierta.
- La validación local cubre Linux. Los resultados de CI remota, artefactos publicados, pruebas manuales en Windows y macOS y presupuestos vigentes requieren verificación propia.

## Verificación de la recuperación por corte

- `cargo test --locked --offline -p jonesy-bin --test corte` pasó en paralelo y con `--test-threads=1`.
- Pasaron formato, Clippy y 327 pruebas del workspace. Se excluyeron seis pruebas que requieren GDB con `ptrace`, restringido en este entorno. La corrida de CI con el cambio queda pendiente.
