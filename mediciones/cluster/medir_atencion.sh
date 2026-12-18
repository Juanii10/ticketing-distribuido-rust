#!/usr/bin/env bash
# Atención de las conexiones de clientes en el nodo, que usa una tarea por conexión.
# Para cada cantidad de clientes concurrentes: pedidos por segundo, latencia p50/p99, memoria
# (RSS) y CPU acumulada del proceso del líder al terminar la carga. El comando es de lectura
# (EVENTOS), que no pasa por el disco ni por las réplicas, para medir solo la atención de sockets.
# La comparación con hilo por conexión y con pool se hizo sobre la versión anterior del nodo, que
# tenía las tres estrategias; esos resultados están en mediciones/README.md.
cd "$(dirname "$0")/../.." && source mediciones/cluster/comun.sh && preparar
CLIENTES="${CLIENTES:-10 100 1000}"
PEDIDOS="${PEDIDOS:-50}"
REPETICIONES="${REPETICIONES:-3}"
ARCHIVO="$SALIDA/atencion_$(date +%Y%m%d_%H%M%S).txt"
echo "# estrategia clientes repeticion pedidos_s p50_ms p99_ms p999_ms ok err fallas rss_mb cpu_s" | tee "$ARCHIVO"
for c in $CLIENTES; do
  for r in $(seq 1 "$REPETICIONES"); do
    for i in $(seq 1 "$NODOS"); do nodo "$i"; done
    verificar_arranque
    esperar_lider || exit 1
    L=$(lider)
    res=$($BIN/carga_nodo --nodos "127.0.0.1:$(puerto_clientes "$L"),$(direcciones)" --clientes "$c" --pedidos "$PEDIDOS" --comando EVENTOS)
    recursos=$(medir_proceso "$(pid_de "$L")")
    campo() { echo "$res" | sed -n "s/.*$1=\([^ ]*\).*/\1/p"; }
    echo "tareas $c $r $(campo pedidos_s) $(campo p50_ms) $(campo p99_ms) $(campo p999_ms) $(campo ok) $(campo err) $(campo fallas) $recursos" | tee -a "$ARCHIVO"
    limpiar
  done
done
echo "resultados en $ARCHIVO"
