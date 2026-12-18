#!/usr/bin/env bash
# Corre todas las mediciones del TP en un contenedor Linux, en la misma máquina.
# Se ejecuta dentro del contenedor, con el repo montado en /repo y la salida en /salida;
# ver mediciones/README.md.
set -u
cd /repo

echo "== preparación $(date +%T)"
apt-get update -qq >/dev/null && apt-get install -y -qq netcat-openbsd procps python3 iproute2 >/dev/null
# nc de Debian no cierra al terminar la entrada; -N hace que mande EOF y salga al recibir la respuesta,
# como el nc de macOS con el que se escribieron los scripts.
printf '#!/bin/sh\nexec /bin/nc.openbsd -N "$@"\n' > /usr/local/bin/nc && chmod +x /usr/local/bin/nc
ulimit -n 65536
{
  echo "máquina: $(uname -srm), $(nproc) núcleos, $(awk '/MemTotal/ {printf "%.1f GB", $2/1048576}' /proc/meminfo)"
  echo "rustc: $(rustc --version)"
  echo "commit: $(git -C /repo log -1 --format='%h %s' 2>/dev/null || echo 'sin git en el contenedor')"
  echo "fecha: $(date)"
} | tee /salida/maquina.txt
cargo build --release --workspace --examples 2>&1 | tail -2

echo "== cluster: atención $(date +%T)"
SALIDA=/salida/cluster PEDIDOS=100 ./mediciones/cluster/medir_atencion.sh
echo "== cluster: sincronización $(date +%T)"
SALIDA=/salida/cluster ./mediciones/cluster/medir_sincronizacion.sh
echo "== cluster: failover $(date +%T)"
SALIDA=/salida/cluster ./mediciones/cluster/medir_failover.sh

echo "== validación de ingreso con el generador $(date +%T)"
mkdir -p /salida/validacion
for est in global particionado actores; do
  for c in 1 2 3; do
    ./target/release/validacion_ingreso --estrategia "$est" --entradas 1000 --particiones 16 > /dev/null 2>&1 &
    V=$!; sleep 0.5
    ./target/release/generador_carga --direccion 127.0.0.1:9002 --hilos 32 --entradas 1000 --rondas 20 > "/salida/validacion/${est}_32h_c${c}.txt" 2>&1
    kill $V; wait $V 2>/dev/null
    echo "$est c$c: $(grep validaciones_por_segundo "/salida/validacion/${est}_32h_c${c}.txt")"
  done
done

mkdir -p /salida/benchmarks
for b in "validacion_ingreso benchmark_almacenes" "inventario benchmark_candados" "analytics benchmark_analytics" "reportes benchmark_reportes" "carga_nodo benchmark_conexiones"; do
  set -- $b
  echo "== benchmark $2 $(date +%T)"
  cargo run --release -q -p "$1" --example "$2" > "/salida/benchmarks/$2.txt" 2>&1
  echo "  salida: $(wc -l < "/salida/benchmarks/$2.txt") líneas, código $?"
done



echo "== carga de compras de punta a punta $(date +%T)"
printf '1 Enorme 400x250\n' > /tmp/eventos_carga.txt
mkdir -p /salida/carga
for c in 1 2 3; do
  python3 /repo/mediciones/escenarios/escenarios.py /repo/target/release /tmp/eventos_carga.txt carga > "/salida/carga/final_c${c}.txt" 2>&1
  echo "c$c: $(grep -o '[0-9]* compras confirmadas en [0-9.]* s ([0-9]*/s)' "/salida/carga/final_c${c}.txt")"
  # que se liberen los puertos antes de la siguiente
  while [ "$(ss -tan state time-wait | wc -l)" -gt 200 ]; do sleep 2; done
done

echo "== escenarios de consistencia $(date +%T)"
printf '1 Grande 100x100\n' > /tmp/eventos_escenarios.txt
python3 /repo/mediciones/escenarios/escenarios.py /repo/target/release /tmp/eventos_escenarios.txt contencion validar lenta congelado despierta ack vencimiento cancelar reinicio caos > /salida/escenarios.txt 2>&1
grep -A20 '^RESUMEN' /salida/escenarios.txt
echo "== fin $(date +%T)"
