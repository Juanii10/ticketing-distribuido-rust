#!/usr/bin/env bash
# Levanta un cluster local y lo deja corriendo para probarlo a mano desde la terminal.
# Se puede llamar desde cualquier carpeta. Todo lo que genera queda en datos/cluster.
#
# Los nodos arrancan con la traza prendida. Después de cada orden que cambia algo, se muestra lo
# que hicieron los nodos por dentro, ordenado por hora.
#
#   scripts/cluster.sh levantar [N]      compila y arranca pagos, mail y N nodos (3 si no se dice)
#   scripts/cluster.sh estado            qué nodos están vivos, quién es líder y hasta dónde llega su log
#   scripts/cluster.sh lider             id del nodo líder
#   scripts/cluster.sh pedir 1 EVENTOS   le manda un pedido al nodo 1; muestra la respuesta y la traza
#   scripts/cluster.sh matar 2           mata el nodo 2; con pagos o mail, mata ese servicio
#   scripts/cluster.sh revivir 2         lo vuelve a arrancar, con el log que tenía en disco
#   scripts/cluster.sh pausar 2          lo congela sin matarlo
#   scripts/cluster.sh reanudar 2        lo despierta
#   scripts/cluster.sh novedades         la traza de todos los nodos desde la última vez que se mostró
#   scripts/cluster.sh traza             la traza completa de todos los nodos, ordenada por hora
#   scripts/cluster.sh seguir            la traza en vivo, para dejar en otra terminal (Ctrl-C para salir)
#   scripts/cluster.sh log 2             el log en disco del nodo 2
#   scripts/cluster.sh salida 2 [L]      las últimas L líneas de lo que imprimió (20 si no se dice)
#   scripts/cluster.sh bajar             mata todo; los archivos quedan para mirarlos
#
# Con INSTANCIA=2 (un dígito) delante se maneja otro cluster aparte, en otros puertos y en
# datos/cluster-2, sin tocar el primero:  INSTANCIA=2 scripts/cluster.sh levantar 5
# Con PAGOS_FLAGS y MAIL_FLAGS se les pasan flags a los servicios simulados al levantar:
#   PAGOS_FLAGS="--latencia-ms 300" scripts/cluster.sh levantar
set -u
cd "$(dirname "$0")/.."

INSTANCIA=${INSTANCIA:-0}
case "$INSTANCIA" in
    [0-9]) ;;
    *) echo "error: INSTANCIA tiene que ser un dígito" >&2; exit 1 ;;
esac
DIR=datos/cluster
[ "$INSTANCIA" = 0 ] || DIR="datos/cluster-$INSTANCIA"
# Cada instancia corre sus puertos de a cien: la 0 usa 7001, 8001, 9000 y 9001; la 2 usa 7201...
BASE=$((INSTANCIA * 100))
PIDS="$DIR/pids"
# Una línea de traza empieza con la hora: 21:04:11.205312
HORA='^[0-9][0-9]:[0-9][0-9]:[0-9][0-9]\.[0-9]* '

fallar() { echo "error: $1" >&2; exit 1; }

cantidad() { cat "$DIR/cantidad" 2>/dev/null || echo 0; }

# Pid anotado para un proceso: nodo-1, pagos o mail.
pid_de() { awk -v nombre="$1" '$1 == nombre { pid = $2 } END { print pid }' "$PIDS" 2>/dev/null; }

anotar_pid() {
    touch "$PIDS"
    grep -v "^$1 " "$PIDS" > "$PIDS.tmp"
    echo "$1 $2" >> "$PIDS.tmp"
    mv "$PIDS.tmp" "$PIDS"
}

vivo() {
    local pid
    pid=$(pid_de "$1")
    [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null
}

pausado() {
    local pid
    pid=$(pid_de "$1")
    [ -n "$pid" ] && ps -o state= -p "$pid" 2>/dev/null | grep -q '^T'
}

# Valida que el argumento sea el id de un nodo del cluster levantado.
nodo_valido() {
    [ -n "${1:-}" ] || fallar "falta el id del nodo"
    case "$1" in *[!0-9]*) fallar "id de nodo inválido: $1" ;; esac
    [ "$1" -ge 1 ] && [ "$1" -le "$(cantidad)" ] || fallar "no hay nodo $1: el cluster tiene $(cantidad)"
}

arrancar_nodo() {
    nohup ./target/debug/nodo --id "$1" --config "$DIR/nodos.txt" --log "$DIR/nodo-$1.log" \
        --pagos "127.0.0.1:$((9000 + BASE))" --mail "127.0.0.1:$((9001 + BASE))" \
        --traza si >> "$DIR/nodo-$1.out" 2>&1 < /dev/null &
    anotar_pid "nodo-$1" $!
}

# Arranca pagos o mail con su log en disco y los flags con que se levantó el cluster.
arrancar_servicio() {
    local puerto=$((9000 + BASE))
    [ "$1" = mail ] && puerto=$((9001 + BASE))
    # sin comillas a propósito: cada flag es una palabra
    nohup ./target/debug/mock_"$1" --puerto "$puerto" --log "$DIR/$1.log" $(cat "$DIR/$1.flags") \
        >> "$DIR/$1.out" 2>&1 < /dev/null &
    anotar_pid "$1" $!
}

# Manda una línea al puerto de clientes del nodo y devuelve la respuesta.
pedir() {
    local id=$1
    shift
    printf '%s\n' "$*" | nc -w 3 127.0.0.1 $((8000 + BASE + id))
}

lider() {
    local id
    for id in $(seq 1 "$(cantidad)"); do
        if vivo "nodo-$id" && ! pausado "nodo-$id" && [ "$(pedir "$id" PING)" = "OK" ]; then
            echo "$id"
            return 0
        fi
    done
    return 1
}

# Hasta qué secuencia llega el log en disco de un nodo y hasta cuál está confirmado. La última
# entrada del archivo es la última del log: una entrada que reemplaza a otra descarta las que le
# seguían.
resumen_log() {
    awk '$1 == "COMMIT" { confirmado = $2 } $1 ~ /^[0-9]+$/ { ultima = $1 }
         END { printf "log hasta la seq %d, confirmado hasta la %d", ultima, confirmado }' \
        "$DIR/nodo-$1.log" 2>/dev/null
}

estado() {
    local id situacion rol el_lider
    el_lider=$(lider || true)
    for id in $(seq 1 "$(cantidad)"); do
        # el relleno va a mano: printf cuenta bytes y los acentos ocupan dos
        if ! vivo "nodo-$id"; then
            situacion="caído  "
        elif pausado "nodo-$id"; then
            situacion="pausado"
        else
            situacion="vivo   "
        fi
        rol="     "
        [ "$id" = "$el_lider" ] && rol="líder"
        echo "nodo $(printf '%-2s' "$id") $situacion  $rol  $(resumen_log "$id")"
    done
    [ -n "$el_lider" ] || echo "sin líder"
}

# Líneas de traza que los nodos imprimieron desde la última vez que se mostraron, de todos los
# nodos juntas y ordenadas por hora. Guarda hasta dónde mostró de cada nodo.
novedades() {
    local id archivo visto total lineas
    lineas=$(
        for id in $(seq 1 "$(cantidad)"); do
            archivo="$DIR/nodo-$id.out"
            visto=$(cat "$DIR/visto-$id" 2>/dev/null || echo 0)
            total=$(wc -l < "$archivo" 2>/dev/null | tr -d ' ')
            total=${total:-0}
            tail -n +"$((visto + 1))" "$archivo" 2>/dev/null
            echo "$total" > "$DIR/visto-$id"
        done | grep "$HORA" | sort | juntar_repetidas
    )
    if [ -n "$lineas" ]; then
        echo "$lineas" | sed 's/^/  /'
    else
        echo "  (los nodos no hicieron nada nuevo)"
    fi
}

# Cuando un mismo texto aparece tres veces o más, deja solo la primera línea, con la cuenta.
# Sirve para lo que un nodo reintenta en cada período, que si no tapa todo lo demás.
juntar_repetidas() {
    awk '{
        linea[NR] = $0
        texto = $0
        sub(/^[^ ]+ /, "", texto)
        clave[NR] = texto
        veces[texto]++
    }
    END {
        for (i = 1; i <= NR; i++) {
            texto = clave[i]
            if (veces[texto] < 3) print linea[i]
            else if (!(texto in mostrada)) { print linea[i] " (" veces[texto] " veces)"; mostrada[texto] = 1 }
        }
    }'
}

# Espera a que los nodos reaccionen y muestra lo que hicieron.
mostrar_reaccion() {
    sleep "${1:-0.4}"
    echo "por dentro:"
    novedades
}

levantar() {
    local n=${1:-3} id
    case "$n" in *[!0-9]*) fallar "cantidad de nodos inválida: $n" ;; esac
    # el tope lo ponen los puertos de este script, que van de a cien por instancia
    [ "$n" -ge 1 ] && [ "$n" -le 99 ] || fallar "la cantidad de nodos tiene que estar entre 1 y 99"
    if [ -f "$PIDS" ]; then
        while read -r nombre _; do
            vivo "$nombre" && fallar "ya hay un cluster corriendo acá: primero bajar"
        done < "$PIDS"
    fi
    cargo build --workspace --quiet || fallar "no compiló"
    rm -rf "$DIR"
    mkdir -p "$DIR"
    echo "$n" > "$DIR/cantidad"
    for id in $(seq 1 "$n"); do
        echo "$id 127.0.0.1:$((7000 + BASE + id)) 127.0.0.1:$((8000 + BASE + id))"
    done > "$DIR/nodos.txt"
    echo "${PAGOS_FLAGS:-}" > "$DIR/pagos.flags"
    echo "${MAIL_FLAGS:-}" > "$DIR/mail.flags"
    arrancar_servicio pagos
    arrancar_servicio mail
    for id in $(seq 1 "$n"); do
        arrancar_nodo "$id"
    done
    # los nodos esperan un umbral antes de elegir líder
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        lider > /dev/null && break
        sleep 0.5
    done
    estado
    mostrar_reaccion 0.2
}

bajar() {
    local nombre pid
    [ -f "$PIDS" ] || { echo "no hay nada corriendo"; return 0; }
    while read -r nombre pid; do
        kill -CONT "$pid" 2>/dev/null
        kill -9 "$pid" 2>/dev/null
    done < "$PIDS"
    rm -f "$PIDS"
    echo "cluster abajo; los archivos quedaron en $DIR"
}

orden=${1:-}
[ $# -gt 0 ] && shift
case "$orden" in
    levantar) levantar "$@" ;;
    bajar) bajar ;;
    estado) estado ;;
    lider) lider || { echo "sin líder"; exit 1; } ;;
    novedades) novedades ;;
    traza) cat "$DIR"/nodo-*.out 2>/dev/null | grep "$HORA" | sort ;;
    seguir) tail -n 0 -f "$DIR"/nodo-*.out | grep --line-buffered "$HORA" ;;
    pedir)
        nodo_valido "${1:-}"
        id=$1
        shift
        [ $# -gt 0 ] || fallar "falta el pedido"
        respuesta=$(pedir "$id" "$@")
        echo "respuesta: ${respuesta:-(sin respuesta)}"
        mostrar_reaccion
        ;;
    matar)
        if [ "${1:-}" = pagos ] || [ "${1:-}" = mail ]; then
            vivo "$1" || fallar "$1 ya está caído"
            kill -9 "$(pid_de "$1")"
            echo "$1 caído"
            exit 0
        fi
        nodo_valido "${1:-}"
        vivo "nodo-$1" || fallar "el nodo $1 ya está caído"
        kill -CONT "$(pid_de "nodo-$1")" 2>/dev/null
        kill -9 "$(pid_de "nodo-$1")"
        echo "nodo $1 caído"
        mostrar_reaccion 1.5
        ;;
    revivir)
        if [ "${1:-}" = pagos ] || [ "${1:-}" = mail ]; then
            vivo "$1" && fallar "$1 está vivo"
            arrancar_servicio "$1"
            echo "$1 arrancado"
            exit 0
        fi
        nodo_valido "${1:-}"
        vivo "nodo-$1" && fallar "el nodo $1 está vivo"
        arrancar_nodo "$1"
        echo "nodo $1 arrancado"
        mostrar_reaccion 1.5
        ;;
    pausar)
        nodo_valido "${1:-}"
        vivo "nodo-$1" || fallar "el nodo $1 está caído"
        kill -STOP "$(pid_de "nodo-$1")"
        echo "nodo $1 pausado"
        mostrar_reaccion 1.5
        ;;
    reanudar)
        nodo_valido "${1:-}"
        vivo "nodo-$1" || fallar "el nodo $1 está caído"
        kill -CONT "$(pid_de "nodo-$1")"
        echo "nodo $1 reanudado"
        mostrar_reaccion 1.5
        ;;
    log)
        nodo_valido "${1:-}"
        if [ -s "$DIR/nodo-$1.log" ]; then cat "$DIR/nodo-$1.log"; else echo "(vacío)"; fi
        ;;
    salida)
        nodo_valido "${1:-}"
        tail -n "${2:-20}" "$DIR/nodo-$1.out"
        ;;
    *)
        sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'
        exit 1
        ;;
esac
