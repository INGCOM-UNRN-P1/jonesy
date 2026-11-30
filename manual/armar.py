#!/usr/bin/env python3
"""Arma el manual de jonesy (mdBook) a partir del README y de docs/.

    python3 manual/armar.py [--salida target/manual] [--reproductor DIR]
    mdbook build target/manual            # el sitio queda en target/manual/book

El manual no tiene texto propio: reparte las secciones del README en páginas, suma
los documentos de docs/ y los casos de uso con su grabación (asciinema-player), y
reescribe los enlaces. Un enlace a un documento del manual apunta a su página; uno
a otro archivo del repositorio, a GitHub. Sale con 1 si un enlace interno apunta a
una página o a un ancla que no existe, para que la CI no publique enlaces rotos.
"""

import argparse
import hashlib
import html
import os
import posixpath
import re
import shutil
import sys
import urllib.request

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MANUAL = os.path.join(RAIZ, "manual")
REPO = "https://github.com/INGCOM-UNRN-P1/jonesy"

# Reproductor de las grabaciones: versión fija y huellas verificadas al descargar.
REPRODUCTOR_VERSION = "3.19.0"
REPRODUCTOR = {
    "asciinema-player.min.js": "808731d0463da04f6426972a5f929f1030988e0a003444a83741d64a17a7f128",
    "asciinema-player.css": "356c78feca80075c9f976a9cc078acd0b9ed02b4dba97718cc97d435f5d906e0",
}

# Sección del README (título de nivel 2) → página del manual. Las que no figuran van
# a la introducción.
SECCIONES_README = {
    "Instalación": "instalacion.md",
    "Uso": "uso.md",
    "Configuración": "configuracion.md",
    "Modo examen": "examen.md",
    "Herramientas del ecosistema": "ecosistema.md",
    "Extensiones": "extensiones.md",
    "Arquitectura": "referencia/arquitectura.md",
    "Rendimiento (§10)": "referencia/rendimiento.md",
    "Desvíos respecto de la especificación": "referencia/desvios.md",
    "Plataformas": None,  # resumen de docs/plataformas.md, que tiene su propia página
}

# Documento del repositorio → página del manual.
DOCUMENTOS = {
    "docs/menus.md": "menus.md",
    "docs/entrega.md": "entrega.md",
    "docs/integraciones.md": "integraciones.md",
    "docs/plataformas.md": "plataformas.md",
    "docs/casos_de_uso.md": "casos.md",
    "docs/casos/README.md": "casos.md",
    "jonesy_spec.md": "referencia/especificacion.md",
}

# Archivos de código que se muestran como página.
CODIGO = {
    "docs/ejemplo.jonesy.toml": ("ejemplo-configuracion.md", "Ejemplo de `.jonesy.toml`", "toml"),
    "docs/plugin-ejemplo.py": ("plugin-ejemplo.md", "Plugin de ejemplo en Python", "python"),
}

ENLACE = re.compile(r"(!?\[(?:[^\]\[]|\[[^\]]*\])*\])\(([^)\s]+)(\s+\"[^\"]*\")?\)")
VALLA = re.compile(r"^\s*(```|~~~)")


def leer(ruta):
    with open(os.path.join(RAIZ, ruta), encoding="utf-8") as f:
        return f.read()


def ancla(titulo):
    """Id del título como lo genera mdBook (y, para el castellano, también GitHub)."""
    texto = re.sub(r"`([^`]*)`", r"\1", titulo)
    texto = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", texto)
    texto = re.sub(r"[*_]{1,2}([^*_]+)[*_]{1,2}", r"\1", texto)
    salida = []
    for c in texto.strip():
        if c.isalnum() or c in "_-":
            salida.append(c.lower())
        elif c.isspace():
            salida.append("-")
    return "".join(salida)


def fuera_de_codigo(lineas):
    """(línea, está fuera de un bloque de código) para cada línea."""
    dentro = False
    for l in lineas:
        if VALLA.match(l):
            dentro = not dentro
            yield l, False
        else:
            yield l, not dentro


def anclas(texto):
    vistas = {}
    for l, fuera in fuera_de_codigo(texto.splitlines()):
        m = re.match(r"^(#{1,6})\s+(.*?)\s*#*\s*$", l) if fuera else None
        if m:
            base = ancla(m.group(2))
            n = vistas.get(base, 0)
            vistas[base] = n + 1
            yield base if n == 0 else f"{base}-{n}"


def subir_titulos(texto, niveles):
    """Sube los títulos `niveles` niveles (## → #) fuera de los bloques de código."""
    salida = []
    for l, fuera in fuera_de_codigo(texto.splitlines()):
        if fuera and re.match(r"^#{2,6}\s", l):
            l = l[niveles:]
        salida.append(l)
    return "\n".join(salida) + "\n"


def partir_readme():
    """{página: [(texto, anclas de las secciones)]} y {ancla del README: página}."""
    paginas, destinos = {}, {}
    actual, bloque = "introduccion.md", []
    secciones = []

    def cerrar():
        if bloque:
            secciones.append((actual, "\n".join(bloque) + "\n"))

    for l, fuera in fuera_de_codigo(leer("README.md").splitlines()):
        m = re.match(r"^## (.*)$", l) if fuera else None
        if m:
            cerrar()
            titulo = m.group(1).strip()
            actual = SECCIONES_README.get(titulo, "introduccion.md")
            if actual is None:
                actual = DOCUMENTOS["docs/plataformas.md"]
            bloque = []
        bloque.append(l)
    cerrar()
    for pagina, texto in secciones:
        for a in anclas(texto):
            destinos.setdefault(a, pagina)
        if pagina == DOCUMENTOS["docs/plataformas.md"]:
            continue  # la página la arma docs/plataformas.md
        paginas.setdefault(pagina, []).append(texto)
    return paginas, destinos


def con_portada(texto):
    """Pone el dibujo de manual/portada.txt debajo del título de la introducción."""
    with open(os.path.join(MANUAL, "portada.txt"), encoding="utf-8") as f:
        dibujo = html.escape(f.read().rstrip("\n"))
    portada = (f'<pre class="portada" role="img" aria-label="Jonesy, el gato, duerme sobre un '
               f'monitor con jonesy abierto">{dibujo}</pre>\n')
    titulo, _, resto = texto.partition("\n")
    return f"{titulo}\n\n{portada}{resto}"


class Manual:
    def __init__(self, salida):
        self.salida = salida
        self.src = os.path.join(salida, "src")
        self.paginas = {}  # página → (fuente en el repositorio, texto)
        self.readme, self.anclas_readme = partir_readme()
        self.casos = []  # (página, título)
        self.archivos = {}  # archivo copiado tal cual: ruta del repo → página
        self.errores = []

    # Destino de un enlace ------------------------------------------------------

    def pagina_de(self, ruta, fragmento):
        if ruta == "README.md":
            if fragmento and fragmento in self.anclas_readme:
                return self.anclas_readme[fragmento]
            return "introduccion.md"
        if ruta in DOCUMENTOS:
            return DOCUMENTOS[ruta]
        if ruta in CODIGO:
            return CODIGO[ruta][0]
        if re.fullmatch(r"docs/casos/CU-\d\d-[^/]+\.md", ruta):
            return "casos/" + posixpath.basename(ruta)
        return self.archivos.get(ruta)

    def reescribir(self, texto, fuente, pagina):
        base = posixpath.dirname(fuente)
        aqui = posixpath.dirname(pagina)

        def cambiar(m):
            etiqueta, destino, titulo = m.group(1), m.group(2), m.group(3) or ""
            if re.match(r"^[a-z][a-z0-9+.-]*:", destino):
                return m.group(0)
            ruta, _, fragmento = destino.partition("#")
            if not ruta:
                ruta = fuente  # ancla de la misma página de origen
            else:
                ruta = posixpath.normpath(posixpath.join(base, ruta))
            if ruta.startswith(".."):
                self.errores.append(f"{fuente}: {destino} sale del repositorio")
                return m.group(0)
            objetivo = self.pagina_de(ruta, fragmento)
            if objetivo is None:
                tipo = "tree" if os.path.isdir(os.path.join(RAIZ, ruta)) else "blob"
                if not os.path.exists(os.path.join(RAIZ, ruta)):
                    self.errores.append(f"{fuente}: {destino} no existe en el repositorio")
                url = f"{REPO}/{tipo}/main/{ruta}" + (f"#{fragmento}" if fragmento else "")
                return f"{etiqueta}({url}{titulo})"
            relativo = posixpath.relpath(objetivo, aqui or ".")
            if objetivo == pagina and fragmento:
                relativo = ""
            nuevo = relativo + (f"#{fragmento}" if fragmento else "")
            return f"{etiqueta}({nuevo}{titulo})"

        salida = []
        for l, fuera in fuera_de_codigo(texto.splitlines()):
            salida.append(ENLACE.sub(cambiar, l) if fuera else l)
        return "\n".join(salida) + "\n"

    # Páginas -------------------------------------------------------------------

    def agregar(self, pagina, fuente, texto):
        self.paginas[pagina] = (fuente, self.reescribir(texto, fuente, pagina))

    def armar(self):
        for pagina, partes in self.readme.items():
            if pagina == "introduccion.md":
                texto = con_portada("".join(partes[:1])) + "".join(subir_titulos(p, 0) for p in partes[1:])
            else:
                texto = "".join(subir_titulos(p, 1) for p in partes)
            self.agregar(pagina, "README.md", texto)

        vistos = set()
        for fuente, pagina in DOCUMENTOS.items():
            if pagina in vistos:
                continue
            vistos.add(pagina)
            self.agregar(pagina, fuente, leer(fuente))

        for fuente, (pagina, titulo, lenguaje) in CODIGO.items():
            enlace = f"{REPO}/blob/main/{fuente}"
            texto = (f"# {titulo}\n\nEl archivo está en el repositorio como "
                     f"[`{fuente}`]({enlace}).\n\n```{lenguaje}\n{leer(fuente).rstrip()}\n```\n")
            self.paginas[pagina] = (fuente, texto)

        carpeta = os.path.join(RAIZ, "docs/casos")
        for nombre in sorted(os.listdir(carpeta)):
            if nombre.endswith(".cast"):
                self.archivos[f"docs/casos/{nombre}"] = f"casos/{nombre}"
        for nombre in sorted(os.listdir(carpeta)):
            if not re.fullmatch(r"CU-\d\d-.+\.md", nombre):
                continue
            fuente = f"docs/casos/{nombre}"
            pagina = f"casos/{nombre}"
            texto = self.con_grabacion(leer(fuente), nombre)
            self.agregar(pagina, fuente, texto)
            self.casos.append((pagina, texto.splitlines()[0].lstrip("# ").strip()))

    def con_grabacion(self, texto, nombre):
        """Inserta el reproductor después de la línea con el actor y la grabación."""
        grabacion = nombre[:-3] + ".cast"
        if not os.path.exists(os.path.join(RAIZ, "docs/casos", grabacion)):
            return texto
        reproductor = f'<div class="grabacion" data-cast="{grabacion}"></div>'
        lineas = texto.splitlines()
        for i, l in enumerate(lineas):
            if l.startswith("**Actor:**"):
                lineas.insert(i + 1, "\n" + reproductor)
                break
        else:
            lineas.insert(1, "\n" + reproductor)
        return "\n".join(lineas) + "\n"

    def resumen(self):
        casos = "\n".join(f"  - [{t}]({p})" for p, t in self.casos)
        return f"""# Resumen

[Introducción](introduccion.md)

# Para empezar

- [Instalación](instalacion.md)
- [Uso](uso.md)
- [Menús](menus.md)
- [Configuración](configuracion.md)
  - [Ejemplo de .jonesy.toml](ejemplo-configuracion.md)

# Examen

- [Modo examen](examen.md)
- [Entrega y verificación](entrega.md)

# Ecosistema

- [Herramientas del ecosistema](ecosistema.md)
- [Integraciones](integraciones.md)
- [Extensiones](extensiones.md)
  - [Plugin de ejemplo](plugin-ejemplo.md)

# Casos de uso

- [Casos de uso](casos.md)
{casos}

# Referencia

- [Plataformas](plataformas.md)
- [Rendimiento](referencia/rendimiento.md)
- [Arquitectura](referencia/arquitectura.md)
- [Desvíos respecto de la especificación](referencia/desvios.md)
- [Especificación](referencia/especificacion.md)
"""

    # Verificación --------------------------------------------------------------

    def verificar(self):
        ids = {p: set(anclas(t)) for p, (_, t) in self.paginas.items()}
        for pagina, (fuente, texto) in self.paginas.items():
            aqui = posixpath.dirname(pagina)
            for l, fuera in fuera_de_codigo(texto.splitlines()):
                if not fuera:
                    continue
                for m in ENLACE.finditer(l):
                    destino = m.group(2)
                    if re.match(r"^[a-z][a-z0-9+.-]*:", destino):
                        continue
                    ruta, _, fragmento = destino.partition("#")
                    objetivo = posixpath.normpath(posixpath.join(aqui, ruta)) if ruta else pagina
                    if objetivo in self.archivos.values():
                        continue
                    if objetivo not in ids:
                        self.errores.append(f"{pagina} ({fuente}): {destino} no es una página")
                    elif fragmento and fragmento not in ids[objetivo]:
                        self.errores.append(f"{pagina} ({fuente}): no hay ancla #{fragmento} en {objetivo}")

    # Escritura -----------------------------------------------------------------

    def escribir(self, reproductor):
        if os.path.exists(self.salida):
            shutil.rmtree(self.salida)
        os.makedirs(self.src)
        shutil.copy(os.path.join(MANUAL, "book.toml"), self.salida)
        shutil.copytree(os.path.join(MANUAL, "tema"), os.path.join(self.salida, "tema"))
        for nombre in REPRODUCTOR:
            shutil.copy(os.path.join(reproductor, nombre), os.path.join(self.salida, "tema", nombre))
        for pagina, (_, texto) in self.paginas.items():
            destino = os.path.join(self.src, pagina)
            os.makedirs(os.path.dirname(destino), exist_ok=True)
            with open(destino, "w", encoding="utf-8") as f:
                f.write(texto)
        for fuente, pagina in self.archivos.items():
            shutil.copy(os.path.join(RAIZ, fuente), os.path.join(self.src, pagina))
        with open(os.path.join(self.src, "SUMMARY.md"), "w", encoding="utf-8") as f:
            f.write(self.resumen())


def reproductor(cache):
    """Descarga (una vez) el reproductor de asciinema y verifica sus huellas."""
    carpeta = os.path.join(cache, f"asciinema-player-{REPRODUCTOR_VERSION}")
    os.makedirs(carpeta, exist_ok=True)
    for nombre, huella in REPRODUCTOR.items():
        ruta = os.path.join(carpeta, nombre)
        if not os.path.exists(ruta):
            url = (f"https://github.com/asciinema/asciinema-player/releases/download/"
                   f"v{REPRODUCTOR_VERSION}/{nombre}")
            with urllib.request.urlopen(url, timeout=60) as r:
                datos = r.read()
            with open(ruta + ".tmp", "wb") as f:
                f.write(datos)
            os.replace(ruta + ".tmp", ruta)
        with open(ruta, "rb") as f:
            obtenida = hashlib.sha256(f.read()).hexdigest()
        if obtenida != huella:
            os.remove(ruta)
            sys.exit(f"armar.py: {nombre} no coincide con su SHA-256 ({obtenida})")
    return carpeta


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--salida", default=os.path.join(RAIZ, "target/manual"))
    ap.add_argument("--reproductor", help="carpeta con los archivos del reproductor ya descargados")
    a = ap.parse_args()

    manual = Manual(os.path.abspath(a.salida))
    manual.armar()
    manual.verificar()
    if manual.errores:
        for e in manual.errores:
            print(f"✗ {e}", file=sys.stderr)
        sys.exit(f"armar.py: {len(manual.errores)} enlace(s) rotos")
    origen = a.reproductor or reproductor(os.path.join(RAIZ, "target/manual-cache"))
    manual.escribir(origen)
    print(f"── manual armado en {manual.salida}: {len(manual.paginas)} páginas; "
          f"mdbook build {os.path.relpath(manual.salida)}")


if __name__ == "__main__":
    main()
