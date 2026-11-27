# Entrega del examen y su verificación

## Qué arma jonesy

Al entregar (F12 o `[ Entregar Examen ]`), jonesy guarda todo, corre la verificación
(`[examen] verificar`, `make test` o el `verificar` del entorno de la cátedra), cierra la
bitácora con `SessionEnd` y arma `.jonesy/entrega/entrega-<usuario>-<ts>.tar`:

| Entrada | Contenido |
|---|---|
| `entrega/<ruta>` | cada archivo de la entrega (`*.c`, `*.h`, `*.md`, Makefile o `[examen] archivos`) |
| `telemetry.log` | la bitácora JSON Lines con SHA-256 encadenado (§9.1 de la especificación) |
| `entrega.json` | usuario, momento, versión de jonesy, resultado de la verificación, SHA-256 de cada archivo, último hash y cantidad de registros de la bitácora |

Junto al paquete queda `<paquete>.tar.sha256`. jonesy comprueba ambos con el mismo
verificador que usa la CLI y registra la confirmación en `.jonesy/examen.json`.
Recién entonces muestra el SHA-256 y deja el editor en solo lectura. Si el comando de
verificación de la cátedra devuelve un error, su resultado queda en el manifiesto.

Si falla el guardado, el sellado o la publicación, el editor sigue disponible para
corregir el problema y reintentar con F12. La bitácora continúa después de un intento
fallido. Si el proceso se interrumpe durante la publicación, el siguiente intento
retira los archivos parciales que coinciden con el registro de ese intento. El estado
guardado del examen determina si la entrega está confirmada al reabrir el proyecto.

Antes de confirmar, la ventana de la entrega lista los archivos que van en el paquete
(avisa si un `.c` abierto queda afuera) y cómo terminaron la última compilación y las
últimas pruebas de la sesión.

## Pausa autorizada por el docente

Si hace falta frenar el cronómetro (un corte de luz, una consulta larga), el docente
elige Examen → Pausar y escribe su código en la máquina del alumno. En `.jonesy.toml`
va sólo el SHA-256 del código, nunca el código:

```bash
printf '%s' 'el-codigo' | sha256sum      # → [examen] pausa_sha256 = "…"
```

El alumno puede leer `.jonesy.toml`, así que el hash queda a la vista: usá un código
largo y al azar (por ejemplo cuatro palabras sueltas o 12 caracteres o más), que no se
pueda adivinar probando. Uno corto, como un número de cuatro cifras, se descubre en
segundos.

En pausa el cronómetro no corre (la pausa sobrevive a un reinicio) y no se puede
editar; reanudar no pide código. La bitácora registra cada pausa, cada reanudación (con
el total de segundos en pausa) y cada código rechazado.

## Cómo verificarla (dredd, docentes)

```bash
jonesy verificar entrega-ana-1700000000.tar          # legible
jonesy verificar entrega-ana-1700000000.tar --json   # para dredd
```

Comprueba, y sale con 1 si algo falla:

1. el SHA-256 del paquete contra su `.sha256` (si está al lado);
2. que cada archivo coincida con el SHA-256 del manifiesto y que no sobren ni falten;
3. la cadena completa de `telemetry.log` (`seq`, `prev_hash`, `payload_hash`);
4. que el último hash y la cantidad de registros sean los sellados en `entrega.json`
   (nadie agregó ni quitó registros después de entregar);
5. que la sesión termine con `SessionEnd`.

Con `--json` emite el sobre común del ecosistema:

```json
{"schema_version": "1.0.0", "herramienta": "jonesy", "comando": "verificar",
 "ok": true, "paquete": "…", "sha256": "…", "usuario": "ana",
 "pegados": 1, "caracteres_pegados": 120,
 "chequeos": [{"nombre": "cadena de la bitácora", "ok": true, "detalle": "…"}]}
```

`pegados` y `caracteres_pegados` resumen lo que llegó por pegado (bracketed paste);
`jonesy replay telemetry.log` permite revisar la sesión paso a paso.

## Para dredd

dredd no tiene que reimplementar la cadena: alcanza con correr
`jonesy verificar <paquete.tar> --json` y usar `ok` y `chequeos` para su sección de
devolución. Integrarlo es un cambio en el repositorio de dredd.
