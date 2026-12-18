"""Medianas de las repeticiones de cada medición, a partir de los crudos de esta carpeta.

Uso: python3 medianas.py  (desde la carpeta de la corrida)
"""
import glob
import re
import statistics
from collections import defaultdict


def tabla(archivo, claves):
    """Agrupa las filas de un crudo con encabezado `# col col ...` por las columnas `claves` y
    devuelve la mediana de cada columna numérica restante."""
    columnas, grupos = None, defaultdict(list)
    for linea in open(archivo):
        if linea.startswith("# "):
            columnas = linea[2:].split()
            continue
        partes = linea.split()
        if not columnas or len(partes) != len(columnas):
            continue
        fila = dict(zip(columnas, partes))
        grupos[tuple(fila[c] for c in claves)].append(fila)
    salida = []
    for clave, filas in grupos.items():
        medianas = {}
        for c in columnas:
            if c in claves or c == "repeticion":
                continue
            try:
                medianas[c] = statistics.median(float(f[c]) for f in filas)
            except ValueError:
                pass
        salida.append((clave, medianas))
    return columnas, salida


def imprimir(titulo, archivo, claves):
    print(f"\n## {titulo} ({archivo})")
    columnas, filas = tabla(archivo, claves)
    resto = [c for c in columnas if c not in claves and c != "repeticion"]
    print(" | ".join(claves + resto))
    for clave, medianas in filas:
        print(" | ".join(list(clave) + [f"{medianas.get(c, float('nan')):g}" for c in resto]))


for archivo in sorted(glob.glob("cluster/atencion_*.txt")):
    imprimir("Atención", archivo, ["estrategia", "clientes"])
for archivo in sorted(glob.glob("cluster/sincronizacion_*.txt")):
    imprimir("Sincronización", archivo, ["estrategia", "atraso"])
for archivo in sorted(glob.glob("cluster/failover_*.txt")):
    imprimir("Failover", archivo, ["latido_ms"])

print("\n## Validación con el servidor real (mediana de 3)")
for estrategia in ("global", "particionado", "actores"):
    tasas, p50, p99, dobles = [], [], [], []
    for archivo in glob.glob(f"validacion/{estrategia}_32h_c*.txt"):
        texto = open(archivo).read()
        tasas.append(float(re.search(r"validaciones_por_segundo=([\d.]+)", texto).group(1)))
        p50.append(float(re.search(r"p50=(\d+)", texto).group(1)))
        p99.append(float(re.search(r"p99=(\d+)", texto).group(1)))
        dobles.append(int(re.search(r"aceptadas_mas_de_una_vez=(\d+)", texto).group(1)))
    print(f"{estrategia}: {statistics.median(tasas):.0f}/s p50={statistics.median(p50):.0f}us p99={statistics.median(p99):.0f}us dobles={sum(dobles)}")

print("\n## Compras de punta a punta (mediana de 3)")
for version in ("final", "sin_pr14"):
    tasas, tw, pendientes = [], [], []
    for archivo in glob.glob(f"carga/{version}_c*.txt"):
        texto = open(archivo).read()
        m = re.search(r"(\d+) compras confirmadas en ([\d.]+) s \((\d+)/s\)", texto)
        if not m:
            continue
        tasas.append(int(m.group(3)))
        tw.append(int(re.search(r"TIME_WAIT hacia los mocks: (\d+)", texto).group(1)))
        respuestas = re.search(r"respuestas (\{.*?\})", texto).group(1)
        # COBRANDO y COBRADA son los estados sin decidir de las corridas anteriores al commit en dos fases
        pendientes.append(sum(int(n) for e, n in re.findall(r"'OK RESERVA (PREPARANDO|COBRANDO|COBRADA)': (\d+)", respuestas)))
        ok = "invariantes OK" in texto
    if tasas:
        print(f"{version}: {statistics.median(tasas):.0f} compras/s, respondidas sin decidir {statistics.median(pendientes):.0f}, TIME_WAIT {statistics.median(tw):.0f}, corridas {len(tasas)}")
