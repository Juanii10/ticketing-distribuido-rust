#!/usr/bin/env bash
# Tiempo de failover: desde que muere el líder hasta que otro nodo responde como líder, con
# carga de compras en curso, para distintos períodos de latido. También cuenta cuántos pedidos
# fallaron del lado del cliente durante el corte (deben ser cero: el cliente reintenta).
cd "$(dirname "$0")/../.." && source mediciones/cluster/comun.sh && preparar
LATIDOS="${LATIDOS:-300 100}"
REPETICIONES="${REPETICIONES:-5}"
ARCHIVO="$SALIDA/failover_$(date +%Y%m%d_%H%M%S).txt"
echo "# latido_ms repeticion failover_ms pedidos_ok pedidos_fallados" | tee "$ARCHIVO"
servicios
for lat in $LATIDOS; do
  for r in $(seq 1 "$REPETICIONES"); do
    for i in $(seq 1 "$NODOS"); do nodo "$i" --latido-ms "$lat"; done
    verificar_arranque
    esperar_lider || exit 1; L=$(lider)
    $BIN/carga_nodo --nodos "127.0.0.1:$(puerto_clientes "$L"),$(direcciones)" --clientes 20 --pedidos 200 --comando "RESERVAR {id} 1 1" > "$LOGS/carga.txt" &
    CARGA=$!
    sleep 0.5
    t0=$(ahora_ms)
    matar "$(pid_de "$L")"
    while ! lider > /dev/null; do sleep 0.01; done
    t1=$(ahora_ms)
    wait $CARGA
    ok=$(sed -n 's/.* ok=\([0-9]*\).*/\1/p' "$LOGS/carga.txt"); fallas=$(sed -n 's/.* fallas=\([0-9]*\).*/\1/p' "$LOGS/carga.txt")
    echo "$lat $r $((t1 - t0)) $ok $fallas" | tee -a "$ARCHIVO"
    limpiar
    servicios
  done
done
echo "resultados en $ARCHIVO"
