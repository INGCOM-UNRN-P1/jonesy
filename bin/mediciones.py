#!/usr/bin/env python3
"""Resultados de los presupuestos de rendimiento con su commit y su entorno.

    bin/mediciones.py armar --herramienta bench-tui --jsonl m.jsonl --salida r.json [--parametro k=v]
    bin/mediciones.py resumen r.json [...]
    bin/mediciones.py comparar base.json nuevo.json

`bin/bench-tui` y `bin/estres-sesiones` escriben un JSON por corrida (esquema 1) con
cada medición, su presupuesto vigente, el commit medido y el entorno. `resumen` lo
muestra como tabla Markdown (la CI lo vuelca en el resumen del job) y `comparar` pone
dos corridas lado a lado, avisando si el entorno difiere y la comparación no es pareja.
"""

import argparse
import datetime
import json
import os
import platform
import subprocess
import sys

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ESQUEMA = 1
# Claves del entorno que deben coincidir para que dos corridas sean comparables.
ENTORNO_COMPARABLE = ("sistema", "arquitectura", "cpu", "nucleos")
# Criterio de cada presupuesto: cómo se muestra y cuándo se cumple.
CRITERIOS = {
    "<=": ("≤", lambda v, p: v <= p),
    "<": ("<", lambda v, p: v < p),
    ">=": ("≥", lambda v, p: v >= p),
}


def _salida(comando, cwd=RAIZ):
    try:
        r = subprocess.run(comando, cwd=cwd, capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return r.stdout.strip() if r.returncode == 0 else None


def commit():
    """Commit medido: el de la CI si existe; si no, el HEAD local y si el árbol está sucio."""
    sha = os.environ.get("GITHUB_SHA") or _salida(["git", "rev-parse", "HEAD"])
    estado = _salida(["git", "status", "--porcelain", "--untracked-files=no"])
    datos = {"sha": sha, "sucio": bool(estado) if estado is not None else None}
    if os.environ.get("GITHUB_RUN_ID"):
        datos["ref"] = os.environ.get("GITHUB_REF_NAME")
        datos["corrida"] = (f"{os.environ.get('GITHUB_SERVER_URL', 'https://github.com')}/"
                            f"{os.environ.get('GITHUB_REPOSITORY')}/actions/runs/"
                            f"{os.environ['GITHUB_RUN_ID']}")
    return datos


def _cpu():
    try:
        with open("/proc/cpuinfo") as f:
            for linea in f:
                if linea.startswith("model name"):
                    return linea.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or None


def _memoria_gib():
    try:
        with open("/proc/meminfo") as f:
            for linea in f:
                if linea.startswith("MemTotal:"):
                    return round(int(linea.split()[1]) / 2**20, 1)
    except OSError:
        pass
    return None


def _distribucion():
    try:
        with open("/etc/os-release") as f:
            for linea in f:
                if linea.startswith("PRETTY_NAME="):
                    return linea.split("=", 1)[1].strip().strip('"')
    except OSError:
        pass
    return None


def entorno(jonesy=None):
    datos = {
        "sistema": platform.system(),
        "distribucion": _distribucion(),
        "kernel": platform.release(),
        "arquitectura": platform.machine(),
        "cpu": _cpu(),
        "nucleos": os.cpu_count(),
        "memoria_gib": _memoria_gib(),
        "rustc": _salida(["rustc", "--version"]),
        "python": platform.python_version(),
    }
    if jonesy:
        datos["jonesy"] = _salida([jonesy, "--version"])
    if os.environ.get("GITHUB_ACTIONS") == "true":
        datos["runner"] = {
            "imagen": os.environ.get("ImageOS"),
            "version_imagen": os.environ.get("ImageVersion"),
            "nombre": os.environ.get("RUNNER_NAME"),
        }
    return datos


def armar(herramienta, mediciones, parametros=None, jonesy=None):
    return {
        "esquema": ESQUEMA,
        "herramienta": herramienta,
        "fecha": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "commit": commit(),
        "entorno": entorno(jonesy),
        "parametros": parametros or {},
        "mediciones": mediciones,
        "ok": all(m.get("ok", True) for m in mediciones),
    }


def medicion(id, nombre, valor, unidad, presupuesto=None, criterio="<="):
    """Una medición; sin presupuesto es informativa y no afecta `ok`."""
    m = {"id": id, "nombre": nombre, "valor": valor, "unidad": unidad,
         "presupuesto": presupuesto, "criterio": criterio if presupuesto is not None else None}
    if presupuesto is not None:
        m["ok"] = CRITERIOS[criterio][1](valor, presupuesto)
    return m


def guardar(ruta, resultado):
    tmp = f"{ruta}.tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(resultado, f, ensure_ascii=False, indent=2)
        f.write("\n")
    os.replace(tmp, ruta)


def leer(ruta):
    with open(ruta, encoding="utf-8") as f:
        datos = json.load(f)
    if datos.get("esquema") != ESQUEMA:
        sys.exit(f"{ruta}: esquema {datos.get('esquema')!r}, se esperaba {ESQUEMA}")
    return datos


def _num(v):
    if v is None:
        return "—"
    return f"{v:.3f}".rstrip("0").rstrip(".") if isinstance(v, float) else str(v)


def _presupuesto(m):
    if m.get("presupuesto") is None:
        return "—"
    signo = CRITERIOS.get(m.get("criterio"), (m.get("criterio"),))[0]
    return f"{signo} {_num(m['presupuesto'])} {m['unidad']}"


def _estado(m):
    if "ok" not in m:
        return "info"
    return "OK" if m["ok"] else "EXCEDE"


def _corto(sha):
    return (sha or "?")[:12]


def resumen(resultados):
    lineas = []
    for r in resultados:
        c, e = r["commit"], r["entorno"]
        sucio = " (con cambios sin commit)" if c.get("sucio") else ""
        lineas += [
            f"### {r['herramienta']} · `{_corto(c.get('sha'))}`{sucio} · "
            f"{'✓ dentro del presupuesto' if r['ok'] else '✗ excede el presupuesto'}",
            "",
            f"{e.get('distribucion') or e.get('sistema')} · {e.get('cpu')} · "
            f"{e.get('nucleos')} núcleos · {_num(e.get('memoria_gib'))} GiB · {r['fecha']}",
            "",
            "| Medición | Valor | Presupuesto | Estado |",
            "| --- | ---: | ---: | --- |",
        ]
        for m in r["mediciones"]:
            lineas.append(f"| {m['nombre']} | {_num(m['valor'])} {m['unidad']} | "
                          f"{_presupuesto(m)} | {_estado(m)} |")
        if r.get("parametros"):
            lineas += ["", "Parámetros: " + ", ".join(f"`{k}={v}`" for k, v in r["parametros"].items())]
        lineas.append("")
    return "\n".join(lineas)


def comparar(base, nuevo):
    lineas = [
        f"### {nuevo['herramienta']}: `{_corto(base['commit'].get('sha'))}` → "
        f"`{_corto(nuevo['commit'].get('sha'))}`",
        "",
    ]
    if base["herramienta"] != nuevo["herramienta"]:
        lineas += [f"⚠ herramientas distintas: {base['herramienta']} y {nuevo['herramienta']}", ""]
    distintos = [k for k in ENTORNO_COMPARABLE if base["entorno"].get(k) != nuevo["entorno"].get(k)]
    if distintos:
        lineas += ["⚠ el entorno difiere (" + ", ".join(
            f"{k}: {base['entorno'].get(k)} → {nuevo['entorno'].get(k)}" for k in distintos)
            + "): las diferencias pueden no deberse al código.", ""]
    if base.get("parametros") != nuevo.get("parametros"):
        lineas += [f"⚠ parámetros distintos: {base.get('parametros')} → {nuevo.get('parametros')}", ""]
    lineas += ["| Medición | Base | Nuevo | Cambio | Presupuesto | Estado |",
               "| --- | ---: | ---: | ---: | ---: | --- |"]
    previas = {m["id"]: m for m in base["mediciones"]}
    for m in nuevo["mediciones"]:
        b = previas.pop(m["id"], None)
        if b is None:
            cambio, vb = "nueva", "—"
        else:
            vb = f"{_num(b['valor'])} {b['unidad']}"
            cambio = (f"{(m['valor'] - b['valor']) / b['valor'] * 100:+.1f} %"
                      if b["valor"] else "—")
        lineas.append(f"| {m['nombre']} | {vb} | {_num(m['valor'])} {m['unidad']} | {cambio} | "
                      f"{_presupuesto(m)} | {_estado(m)} |")
    for b in previas.values():
        lineas.append(f"| {b['nombre']} | {_num(b['valor'])} {b['unidad']} | — | quitada | "
                      f"{_presupuesto(b)} | — |")
    return "\n".join(lineas) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="orden", required=True)
    a = sub.add_parser("armar", help="arma el JSON de una corrida a partir del JSONL de mediciones")
    a.add_argument("--herramienta", required=True)
    a.add_argument("--jsonl", required=True)
    a.add_argument("--salida", required=True)
    a.add_argument("--jonesy")
    a.add_argument("--parametro", action="append", default=[], metavar="CLAVE=VALOR")
    r = sub.add_parser("resumen", help="tabla Markdown de una o más corridas")
    r.add_argument("archivos", nargs="+")
    c = sub.add_parser("comparar", help="tabla Markdown de dos corridas lado a lado")
    c.add_argument("base")
    c.add_argument("nuevo")
    args = ap.parse_args()

    if args.orden == "armar":
        with open(args.jsonl, encoding="utf-8") as f:
            mediciones = [json.loads(l) for l in f if l.strip()]
        parametros = dict(p.split("=", 1) for p in args.parametro)
        resultado = armar(args.herramienta, mediciones, parametros, args.jonesy)
        guardar(args.salida, resultado)
        print(f"── resultados en {args.salida}")
    elif args.orden == "resumen":
        print(resumen([leer(a) for a in args.archivos]), end="")
    else:
        print(comparar(leer(args.base), leer(args.nuevo)), end="")


if __name__ == "__main__":
    main()
