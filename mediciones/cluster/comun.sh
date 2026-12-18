# Funciones compartidas por los scripts de medición del cluster. Se incluye con `source`.
# Corre desde la raíz del repo. Los nodos escuchan a otros nodos en PUERTO_BASE+1, +2... y a los
# clientes en PUERTO_BASE+1001, +1002...; pagos y mail van en PUERTO_BASE+2000 y +2001. Con la
# base por defecto son 7001-7003, 8001-8003, 9000 y 9001. La configuración, la salida y el log en
# disco de cada nodo quedan en $LOGS: no se toca datos/ ni un cluster levantado en otros puertos.

set -u
BIN=./target/release
SALIDA="${SALIDA:-mediciones/cluster/crudo}"
LOGS="${LOGS:-/tmp/mediciones-cluster}"
DATOS="$LOGS/datos"
PUERTO_BASE="${PUERTO_BASE:-7000}"
NODOS="${NODOS:-3}"
PUERTO_PAGOS=$((PUERTO_BASE + 2000))
PUERTO_MAIL=$((PUERTO_BASE + 2001))
PIDS=()

puerto_nodos() { echo $((PUERTO_BASE + $1)); }
puerto_clientes() { echo $((PUERTO_BASE + 1000 + $1)); }
# Direcciones para clientes de todos los nodos, separadas por coma, como las pide carga_nodo.
direcciones() { for i in $(seq 1 "$NODOS"); do printf '%s127.0.0.1:%s' "$([ "$i" = 1 ] || echo ,)" "$(puerto_clientes "$i")"; done; }

pedir() { printf '%s\n' "$2" | nc -w 3 127.0.0.1 "$1" 2>/dev/null; }
# Id del nodo que responde como líder.
lider() { for i in $(seq 1 "$NODOS"); do [ "$(pedir "$(puerto_clientes "$i")" PING)" = "OK" ] && { echo "$i"; return 0; }; done; return 1; }
pid_de() { eval echo "\$P$1"; }
ahora_ms() { python3 -c 'import time; print(int(time.time()*1000))'; }
# Hasta qué secuencia está confirmado el log en disco de un nodo: su último registro de commit.
confirmado() { awk '$1 == "COMMIT" { c = $2 } END { print c + 0 }' "$DATOS/nodo-$1.log" 2>/dev/null || echo 0; }
esperar_lider() { for _ in $(seq 1 100); do lider > /dev/null && return 0; sleep 0.1; done; echo "sin líder" >&2; return 1; }
matar() { { kill "$1" && wait "$1"; } 2>/dev/null; }

# Memoria y CPU de un proceso vivo, muestreadas con ps justo antes de matarlo: RSS en MB y CPU
# acumulada (user+sys) en segundos. No se usa /usr/bin/time porque en macOS no escribe nada si el
# hijo muere por una señal, y un nodo solo termina matándolo.
medir_proceso() {
  if [ -r "/proc/$1/stat" ]; then
    # Linux: ps da la CPU con resolución de un segundo; /proc cuenta en ticks (campos 14 y 15).
    local ticks rss
    ticks=$(awk '{ print $14 + $15 }' "/proc/$1/stat")
    rss=$(awk '/VmRSS/ { print $2 }' "/proc/$1/status")
    awk -v t="$ticks" -v r="$rss" -v hz="$(getconf CLK_TCK)" 'BEGIN { printf "%.1f %.2f", r/1024, t/hz }'
  else
    ps -o rss=,cputime= -p "$1" | awk '{ n=split($2,a,":"); s=0; for(i=1;i<=n;i++) s=s*60+a[i]; printf "%.1f %.2f", $1/1024, s }'
  fi
}

# nodo <id> <flags...>: lanza un nodo y deja su pid en P<id>.
nodo() {
  local id=$1; shift
  $BIN/nodo --id "$id" --config "$LOGS/nodos.txt" --log "$DATOS/nodo-$id.log" \
    --pagos "127.0.0.1:$PUERTO_PAGOS" --mail "127.0.0.1:$PUERTO_MAIL" "$@" > "$LOGS/nodo-$id.out" 2>&1 &
  PIDS+=($!); eval "P$id=$!"
}

# Lanza pagos y mail en los puertos de esta corrida, cada uno con su log en disco.
servicios() {
  $BIN/mock_pagos --puerto "$PUERTO_PAGOS" --log "$DATOS/pagos.log" > "$LOGS/pagos.out" 2>&1 & PIDS+=($!)
  $BIN/mock_mail --puerto "$PUERTO_MAIL" --log "$DATOS/mail.log" > "$LOGS/mail.out" 2>&1 & PIDS+=($!)
}

# Mata lo lanzado por este script y borra los logs en disco de los nodos, para que la corrida
# siguiente arranque de cero.
limpiar() {
  for pid in "${PIDS[@]:-}"; do [ -n "$pid" ] && matar "$pid"; done; PIDS=()
  sleep 0.2
  rm -rf "$DATOS"
}
trap limpiar EXIT

# Falla si alguien está escuchando en los puertos de la corrida antes de empezar. Un nodo que
# quedó de una corrida anterior con los puertos tomados arruina todas las mediciones siguientes.
puertos_libres() {
  local p
  for p in $(for i in $(seq 1 "$NODOS"); do puerto_nodos "$i"; puerto_clientes "$i"; done) "$PUERTO_PAGOS" "$PUERTO_MAIL"; do
    if nc -z 127.0.0.1 "$p" 2>/dev/null; then echo "el puerto $p está ocupado: bajar lo que lo usa o elegir otro PUERTO_BASE" >&2; exit 1; fi
  done
}

# Aborta si algún nodo de la corrida no pudo abrir sus puertos.
verificar_arranque() { sleep 0.3; if grep -l 'no se pudo escuchar' "$LOGS"/nodo-*.out > /dev/null 2>&1; then echo 'un nodo no pudo escuchar' >&2; exit 1; fi; }

preparar() {
  mkdir -p "$SALIDA" "$LOGS"; rm -rf "$DATOS"
  ulimit -n 8192 2>/dev/null || true
  cargo build --release --workspace --quiet || exit 1
  puertos_libres
  for i in $(seq 1 "$NODOS"); do echo "$i 127.0.0.1:$(puerto_nodos "$i") 127.0.0.1:$(puerto_clientes "$i")"; done > "$LOGS/nodos.txt"
  echo "máquina: $(uname -sm), $(sysctl -n hw.ncpu 2>/dev/null || nproc) núcleos"
}
