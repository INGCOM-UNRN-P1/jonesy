# Instalación y validación por plataforma

Los paquetes y la lista `SHA256SUMS` están en GitHub Releases. Verificá el
archivo que descargaste antes de descomprimirlo. La versión mínima de Rust
para compilar este checkout con `Cargo.lock` es 1.88. [Release v0.1.0](https://github.com/INGCOM-UNRN-P1/jonesy/releases/tag/v0.1.0)

## Instalación de v0.1.0

### Linux

Descargá el archivo `linux-x86_64.tar.gz` para un sistema con glibc.
En sistemas que requieran el ejecutable estático, usá el paquete
`linux-x86_64-musl.tar.gz` y conservá el sufijo `-musl` al extraerlo e instalarlo.
El [README](../README.md#instalación) muestra el comando de instalación.

### macOS

El paquete universal contiene ejecutables para Intel y Apple Silicon.

```bash
grep '  jonesy-0.1.0-macos-universal.tar.gz$' SHA256SUMS | shasum -a 256 -c
tar -xzf jonesy-0.1.0-macos-universal.tar.gz
./jonesy-0.1.0-macos-universal/jonesy --version
./jonesy-0.1.0-macos-universal/jonesy doctor
```

### Windows

Desde PowerShell, compará `Hash` con la línea del ZIP en `SHA256SUMS`.

```powershell
Get-FileHash .\jonesy-0.1.0-windows-x86_64.zip -Algorithm SHA256
Select-String "jonesy-0.1.0-windows-x86_64.zip" .\SHA256SUMS
Expand-Archive .\jonesy-0.1.0-windows-x86_64.zip -DestinationPath .
.\jonesy-0.1.0-windows-x86_64\jonesy.exe --version
.\jonesy-0.1.0-windows-x86_64\jonesy.exe doctor
```

Para el TP, abrí la terminal del entorno de la cátedra (MSYS2 UCRT64) y
comprobá en `doctor` qué `gcc`, `make` y `gdb` encuentra jonesy.

## Matriz de validación

Verificación local del 27 de noviembre de 2026.

La corrida de release de v0.1.0 aprobó las pruebas y el arranque de los binarios
en Linux, Windows y macOS. Se descargaron los cuatro paquetes y se verificaron
sus nombres, estructura, arquitectura y SHA-256. [Corrida de release](https://github.com/INGCOM-UNRN-P1/jonesy/actions/runs/38953344234)

| Destino | `cargo check --workspace --all-targets --locked` con Rust 1.88.0 | Paquete publicado | Recorrido interactivo |
| --- | --- | --- | --- |
| Linux x86-64 glibc | Aprobado localmente | `--version` y `doctor --json` en Linux local | Compilación, entrada de teclado y depuración con CU-11 y CU-17 |
| Linux x86-64 musl | Chequeo cruzado aprobado | ELF estático. `--version` y `doctor --json` en Linux local | Compilación y entrada de teclado con CU-11 |
| macOS Intel y Apple Silicon | Chequeos cruzados aprobados desde Linux | Mach-O universal. Arranque en el runner del release | Pendiente en macOS con el paquete extraído |
| Windows x64 MSVC | Chequeo cruzado aprobado | PE x86-64. Arranque en el runner del release | Pendiente con MSYS2 UCRT64 y el entorno de la cátedra |

El workflow de release ejecuta `--version` y comprueba el informe de
`doctor --json` desde cada paquete extraído en su plataforma. También verifica
los archivos y las sumas SHA-256 antes de armar `SHA256SUMS`. Los resultados
del workflow actualizado se podrán consultar en su primera corrida. [Workflow de release](../.github/workflows/release.yml)

En Linux también se instaló el checkout con `cargo install --locked --offline
--debug --path crates/jonesy-bin` usando Rust 1.88.0. En el lockfile,
`instability` y `darling` declaran Rust 1.88 como mínimo.

## Recorridos interactivos

- **Windows.** Abrí el TP de demostración con el binario extraído desde UCRT64.
  Corré `doctor`, abrí `ejercicios/ej1-promedio/main.c` y pulsá F6. Con Ctrl+F5,
  ingresá `3` y luego `4 5 6`, y comprobá `Promedio: 5.00`. Poné un breakpoint
  y ejecutá F5 y F10. Registrá si se pueden distinguir la consola de GDB y la
  entrada y salida del programa depurado. Si esta última impide trabajar,
  conservá el ejemplo y la terminal usados para reproducirlo al evaluar ConPTY.
- **macOS.** Desde el paquete extraído, corré `doctor`, abrí el TP y repetí
  la compilación y la ejecución con teclado. Anotá la arquitectura del equipo
  y los resultados de `doctor`.

El proyecto de demostración está en [docs/casos/grabador/demo](casos/grabador/demo).
