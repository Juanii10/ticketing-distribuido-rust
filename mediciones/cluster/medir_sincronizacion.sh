#!/usr/bin/env bash
# Decisión: cuántas entradas lleva cada REPLICAR a una réplica atrasada (una, o un lote de hasta N).
# Se mata una réplica, se escriben N reservas en el líder, se relanza la réplica y se mide desde
# afuera cuánto tarda su log en disco en tener confirmado lo mismo que el del líder. El tiempo
# incluye el arranque del proceso y la espera hasta el primer latido del líder.
cd "$(dirname "$0")/../.." && source mediciones/cluster/comun.sh && preparar
ESTRATEGIAS="${ESTRATEGIAS:-uno lote:10 lote:100 lote:1000}"
ATRASOS="${ATRASOS:-40 400 4000}"
REPETICIONES="${REPETICIONES:-3}"
EVENTOS="$LOGS/eventos_grande.txt"; printf '1 Grande 100x100\n' > "$EVENTOS"
ARCHIVO="$SALIDA/sincronizacion_$(date +%Y%m%d_%H%M%S).txt"
echo "# estrategia atraso repeticion entradas ms rss_replica_mb" | tee "$ARCHIVO"
for est in $ESTRATEGIAS; do
  for a in $ATRASOS; do
    for r in $(seq 1 "$REPETICIONES"); do
      for i in $(seq 1 "$NODOS"); do nodo "$i" --sincronizacion "$est" --eventos "$EVENTOS"; done
      verificar_arranque
      esperar_lider || exit 1; L=$(lider)
      # la réplica que se atrasa es cualquiera que no sea el líder
      R=1; [ "$L" = 1 ] && R=2
      matar "$(pid_de "$R")"; sleep 1
      antes=$(confirmado "$R")
      $BIN/carga_nodo --nodos "127.0.0.1:$(puerto_clientes "$L")" --clientes 1 --pedidos "$a" --comando "RESERVAR {id} 1 1" > /dev/null
      objetivo=$(confirmado "$L")
      t0=$(ahora_ms)
      nodo "$R" --sincronizacion "$est" --eventos "$EVENTOS"
      for _ in $(seq 1 3000); do [ "$(confirmado "$R")" -ge "$objetivo" ] && break; sleep 0.02; done
      t1=$(ahora_ms)
      [ "$(confirmado "$R")" -ge "$objetivo" ] || { echo "la réplica $R no llegó a la seq $objetivo" >&2; exit 1; }
      recursos=$(medir_proceso "$(pid_de "$R")")
      echo "$est $a $r $((objetivo - antes)) $((t1 - t0)) ${recursos% *}" | tee -a "$ARCHIVO"
      limpiar
    done
  done
done
echo "resultados en $ARCHIVO"
