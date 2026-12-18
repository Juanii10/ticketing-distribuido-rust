#!/usr/bin/env bash
# Demo del sistema para la presentación, con pagos, mail y cinco nodos. Recorre los casos clave de
# la operación: el arranque, una venta de punta a punta (eventos, reserva, compra, ingreso,
# analytics y reportes), la concurrencia, la caída del líder, la vuelta del nodo caído, una caída
# de pagos en medio de una compra, la pérdida de la mayoría y las cuentas al final. Se puede
# llamar desde cualquier carpeta.
#
#   scripts/demo.sh              los pasos 1 a 8, con una pausa entre una parte y la siguiente
#   scripts/demo.sh 4 5          solo esos pasos; el cluster se levanta igual
#   scripts/demo.sh 9            un líder detenido que despierta, que no está en el recorrido
#   PAUSAS=0 scripts/demo.sh     de punta a punta, sin esperar una tecla
#   DETALLE=1 scripts/demo.sh    toda la traza de los nodos, no solo lo principal de cada paso
#   DEJAR=1 scripts/demo.sh      al terminar deja el cluster corriendo para seguir probando a mano
#
# Maneja el cluster con scripts/cluster.sh en la instancia 5: puertos 7501, 8501, 9500 y 9501, y
# archivos en datos/cluster-5. No toca un cluster levantado a mano en la instancia de siempre.
# Con INSTANCIA=N usa otra.
set -u
cd "$(dirname "$0")/.."

export INSTANCIA="${INSTANCIA:-5}"
PAUSAS="${PAUSAS:-1}"
DETALLE="${DETALLE:-0}"
DEJAR="${DEJAR:-0}"
NODOS=5
DIR=datos/cluster
[ "$INSTANCIA" = 0 ] || DIR="datos/cluster-$INSTANCIA"
BASE=$((INSTANCIA * 100))
PASOS="${*:-1 2 3 4 5 6 7 8}"
# Id del líder, y del último nodo que la demo mató.
L=""
CAIDO=""

c() { scripts/cluster.sh "$@"; }
titulo() { printf '\n\033[1m== %s ==\033[0m\n' "$1"; }
parte() { printf '\n  \033[1m-- %s --\033[0m\n' "$1"; }
nota() { printf '  \033[36m%s\033[0m\n' "$*"; }
pausa() { if [ "$PAUSAS" = 1 ]; then read -r -p "  [enter] " _; else sleep 0.5; fi; }
quiere() { case " $PASOS " in *" $1 "*) return 0 ;; esac; return 1; }

# pedir <nodo> <pedido...>: la respuesta del nodo, sin nada más.
pedir() { printf '%s\n' "${*:2}" | nc -w 5 127.0.0.1 $((8000 + BASE + $1)); }
# mostrar <nodo> <pedido...>: el pedido y la respuesta.
mostrar() {
    local respuesta
    respuesta=$(pedir "$@")
    printf '  nodo %s > %s\n  %s\n' "$1" "${*:2}" "${respuesta:-(sin respuesta)}"
}
# pedir_y_ver <nodo> <expresión> <pedido...>: el pedido y, en orden, lo que hicieron los nodos con
# él, filtrado con la expresión. La respuesta sale en la traza, cuando el nodo le contesta al
# cliente, y queda en RESPUESTA.
pedir_y_ver() {
    local nodo=$1 patron=$2 traza
    shift 2
    descartar_traza
    printf '  nodo %s > %s\n' "$nodo" "$*"
    RESPUESTA=$(pedir "$nodo" "$@")
    sleep 0.4
    traza=$(c novedades | filtrar "$patron|\\[nodo $nodo\\] le contesto al cliente")
    echo "$traza"
    echo "$traza" | grep -q 'le contesto al cliente' || echo "  respuesta: ${RESPUESTA:-(sin respuesta)}"
}
# reservar <id de pedido> <cantidad>: reserva asientos del evento 1 en el líder y devuelve el id
# de la reserva.
reservar() { pedir "$L" RESERVAR "$1" 1 "$2" | awk '$1 == "OK" { print $3 }'; }
# primer_asiento <reserva>: el primer asiento de la reserva, según el líder.
primer_asiento() { pedir "$L" ESTADO "$1" | awk '$1 == "OK" { print $6 }'; }

pid_de() { awk -v nombre="nodo-$1" '$1 == nombre { pid = $2 } END { print pid }' "$DIR/pids"; }
vivo() { kill -0 "$(pid_de "$1")" 2>/dev/null; }
matar() { kill -9 "$(pid_de "$1")" 2>/dev/null; CAIDO=$1; }
# Si quedó un nodo caído de un paso anterior (el 4 corrido sin el 5), lo vuelve a levantar y
# espera a que todos los nodos vivos tengan confirmado lo mismo, para que el paso arranque con los
# cinco al día.
revivir_caido() {
    local _
    [ -z "$CAIDO" ] && return 0
    echo "  vuelve el nodo $CAIDO, que quedó caído de un paso anterior"
    c revivir "$CAIDO" > /dev/null
    CAIDO=""
    for _ in $(seq 1 40); do
        c estado | awk '/ vivo / { sub(/.*confirmado hasta la /, ""); if (!($0 in vistos)) { vistos[$0] = 1; n++ } }
            END { exit (n != 1) }' && break
        sleep 0.25
    done
    esperar_lider
    descartar_traza
}
# Una réplica viva: el primer nodo vivo que no es el líder ni los que se pasan como argumento.
una_replica() {
    local id
    for id in $(seq 1 "$NODOS"); do
        case " $L $* " in *" $id "*) continue ;; esac
        vivo "$id" && { echo "$id"; return 0; }
    done
    return 1
}

# Espera a que haya un líder y deja su id en L. Con un argumento, espera uno distinto de ese nodo.
esperar_lider() {
    local _
    for _ in $(seq 1 60); do
        L=$(c lider 2>/dev/null | grep -E '^[0-9]+$') && [ "$L" != "${1:-}" ] && return 0
        sleep 0.25
    done
    echo "  no apareció un líder" >&2
    exit 1
}

# De la salida de una orden de cluster.sh deja lo que no es traza y, de la traza, las líneas
# que cumplen la expresión. Con DETALLE=1 deja toda la traza.
filtrar() {
    PATRON=${1:-.} awk -v detalle="$DETALLE" '
        /^por dentro:$/ { next }
        /^  [0-9][0-9]:[0-9][0-9]:[0-9][0-9]/ { if (detalle == 1 || $0 ~ ENVIRON["PATRON"]) print "  " $0; next }
        { print "  " $0 }'
}
# mensajes_eleccion <nodo>: la expresión para los ELECTION y COORDINATOR que manda el nodo, tal
# como viajan, y lo que le contestan.
mensajes_eleccion() {
    echo "\\[nodo $1\\] (le mando al nodo [0-9]*: (ELECTION|COORDINATOR)|el nodo [0-9]* (no )?contestó el (ELECTION|COORDINATOR))"
}
# Lo que hicieron los nodos desde la última vez que se mostró, filtrado igual.
por_dentro() { c novedades | filtrar "$1"; }
descartar_traza() { c novedades > /dev/null; }
# revivir_y_ver <nodo> <expresión>: vuelve a arrancar un nodo, espera a que haya líder y muestra
# de la traza lo que cumple la expresión.
revivir_y_ver() {
    local traza
    traza=$(c revivir "$1")
    esperar_lider
    sleep 0.5
    { echo "$traza"; c novedades; } | grep -E '^  [0-9][0-9]:' | filtrar "$2"
}

# Las entradas confirmadas del log en disco de un nodo: lo anotado hasta su último COMMIT.
confirmadas() {
    awk '$1 == "COMMIT" { confirmado = $2; next } $1 == "EPOCA" { next } { entrada[$1] = $0 }
         END { for (seq = 1; seq <= confirmado; seq++) print entrada[seq] }' "$DIR/nodo-$1.log"
}

# Las compras que el log confirmado de un nodo tiene empezadas y sin TERMINAR.
compras_a_medias() {
    confirmadas "$1" | awk '$3 == "PREPARAR" { abierta[$4] = 1 } $3 == "TERMINAR" { delete abierta[$4] }
                            END { for (r in abierta) print r }'
}

# Las líneas de los logs de pagos y de mail que mencionan una operación.
logs_servicios() {
    grep -H -- "$1" "$DIR/pagos.log" "$DIR/mail.log" | sed "s|^$DIR/\\(.*\\)\\.log:|    \\1: |"
}

# latencia_pagos <ms>: vuelve a levantar pagos, con su log, para que tarde eso en contestar cada
# mensaje. Si ya tardaba eso no lo toca.
latencia_pagos() {
    local viejo
    [ "$(cat "$DIR/pagos.flags")" = "--latencia-ms $1" ] && return 0
    viejo=$(awk '$1 == "pagos" { pid = $2 } END { print pid }' "$DIR/pids")
    c matar pagos > /dev/null
    while kill -0 "$viejo" 2>/dev/null; do sleep 0.05; done
    echo "--latencia-ms $1" > "$DIR/pagos.flags"
    c revivir pagos > /dev/null
    until nc -z 127.0.0.1 $((9000 + BASE)) 2>/dev/null; do sleep 0.05; done
}

terminar() {
    if [ "$DEJAR" = 1 ]; then
        echo
        echo "el cluster queda corriendo. Para seguir: INSTANCIA=$INSTANCIA scripts/cluster.sh estado"
        echo "y para bajarlo: INSTANCIA=$INSTANCIA scripts/cluster.sh bajar"
    else
        c bajar > /dev/null 2>&1
    fi
}

c bajar > /dev/null 2>&1
echo "compilando y levantando pagos, mail y $NODOS nodos..."
ARRANQUE=$(PAGOS_FLAGS="--latencia-ms 0" c levantar "$NODOS") || { echo "$ARRANQUE"; exit 1; }
trap terminar EXIT
esperar_lider

if quiere 1; then
    titulo "1. Arranque: cinco nodos iguales, sin líder configurado"
    # cluster.sh muestra primero cómo quedó y después la traza: acá va en el orden en que pasó
    echo "$ARRANQUE" | grep -E '^  [0-9][0-9]:' \
        | filtrar "me postulo|asumo en la época|entrada vacía|la seq 1 está en una mayoría|$(mensajes_eleccion "$L")"
    c estado | sed 's/^/  /'
    nota "Nadie tiene coordinador, así que todos se postulan, cada uno con una época propia."
    nota "Gana el de más prioridad: el log más completo y, con los logs iguales, el mayor id."
    nota "ELECTION <id> <época> <época y seq de su última entrada>: el que tiene menos prioridad"
    nota "contesta ACEPTO <época>, y el que tiene más, OK. Con una mayoría que lo acepta, manda"
    nota "COORDINATOR <id> <época> a todos."
    nota "Al asumir anota una entrada vacía de su época y no atiende hasta que la tiene una mayoría."
    pausa
fi

if quiere 2; then
    esperar_lider
    R=$(una_replica)
    titulo "2. Camino feliz: una venta de punta a punta (líder $L)"

    parte "Los eventos y sus asientos libres"
    mostrar "$L" EVENTOS
    printf '  nodo %s > ASIENTOS 1\n  %s ...\n' "$L" "$(pedir "$L" ASIENTOS 1 | cut -d' ' -f1-12)"
    mostrar "$R" EVENTOS
    nota "Contesta el líder, con lo que está confirmado en el log. Una réplica manda al cliente con él."
    descartar_traza
    pausa

    parte "Una reserva, del pedido al commit (réplica $R)"
    pedir_y_ver "$L" "\\[nodo $L\\] (llega del cliente|elijo|decido|le mando al nodo [0-9]*: REPLICAR|el nodo [0-9]* contestó el REPLICAR|la seq|le mando al nodo $R un latido|el nodo $R contestó el latido)|\\[nodo $R\\] (llega REPLICAR|el líder avisa)" \
        RESERVAR r-camino-feliz 1 3
    ID=$(echo "$RESPUESTA" | awk '$1 == "OK" { print $3 }')
    ASIENTO=$(echo "$RESPUESTA" | awk '$1 == "OK" { print $6 }')
    echo "  el log en disco de la réplica $R:"
    c log "$R" | sed 's/^/    /'
    nota "El líder elige los asientos: los primeros libres seguidos en una misma fila, recorriendo"
    nota "zona, fila y número en orden. Si ninguna fila tiene tantos, los primeros libres sueltos."
    nota "La anota y se la manda a las cuatro réplicas: REPLICAR <líder> <época> <seq anterior>"
    nota "<su época> <confirmado> <cantidad> y cada entrada con su época. La réplica la anota sin"
    nota "aplicarla y contesta OK con la seq hasta la que su log coincide con el del líder."
    nota "Con el OK de dos réplicas la entrada está en tres de cinco: el líder commitea y contesta."
    nota "La réplica commitea con el aviso, que viaja en el latido siguiente: un REPLICAR sin entradas."
    pausa

    parte "La compra: commit en dos fases con pagos y mail"
    VER="\\[nodo $L\\] (llega del cliente|decido|le mando al nodo $R: REPLICAR|la seq [0-9]* está en una mayoría|llamo|pagos contestó|mail contestó|reviso las compras|sigo la de la reserva|la de la reserva [0-9]* (ya terminó|la está siguiendo))"
    # la fase 2 sigue después de contestar, en la misma conexión: casi siempre ya sale en el pedir
    COMPRA=$(pedir_y_ver "$L" "$VER" COMPRAR "$ID" op-demo-1 ana@mail.com 150000
        por_dentro "$VER" | grep -v 'no hicieron nada nuevo')
    echo "$COMPRA"
    nota "Fase 1: anota PREPARAR y les manda el PREPARE a pagos y a mail a la vez. Con los dos"
    nota "READY anota CONFIRMAR, que es el commit de la compra, y recién ahí le contesta al cliente."
    nota "Fase 2: COMMIT a pagos y, cuando contesta FINISHED, a mail. Al final anota TERMINAR."
    nota "Cada paso es una entrada del log que va a las cuatro réplicas, como la reserva (acá se ve"
    nota "el REPLICAR a la réplica $R), y se commitea con una mayoría antes del mensaje que sigue."
    if echo "$COMPRA" | grep -q 'reviso las compras'; then
        nota "En el medio pasó la revisión de compras a medias, que corre cada 2 s y busca compras sin"
        nota "terminar: encontró esta, pero como la está siguiendo la conexión del cliente, no la tocó."
    fi
    mostrar "$L" COMPRAR "$ID" op-demo-1 ana@mail.com 150000
    nota "Repetida con el mismo operacion_id devuelve cómo quedó la reserva, sin cobrar de nuevo."
    echo "  lo que anotaron pagos y mail en su log en disco:"
    logs_servicios op-demo-1
    nota "Cada uno anotó el READY de la fase 1 y el COMMIT de la fase 2: pagos cobró y mail envió"
    nota "las entradas."
    descartar_traza
    pausa

    parte "El ingreso al estadio"
    ENTRADA="$ID-$ASIENTO"
    INGRESO="\\[nodo $L\\] (la entrada|decido|le mando al nodo $R: REPLICAR|la seq [0-9]* está en una mayoría)"
    pedir_y_ver "$L" "$INGRESO" VALIDAR molinete-1-lectura-1 "$ENTRADA"
    pedir_y_ver "$L" "$INGRESO" VALIDAR molinete-2-lectura-1 "$ENTRADA"
    pedir_y_ver "$L" "$INGRESO" VALIDAR molinete-1-lectura-2 "$ENTRADA"
    pedir_y_ver "$L" "$INGRESO" VALIDAR molinete-1-lectura-1 "$ENTRADA"
    nota "La entrada es la reserva y el asiento, y el id es uno por cada lectura de la entrada."
    nota "Validarla es una escritura más del log: la primera lectura entra. Otra lectura, en otro"
    nota "molinete o en el mismo, la encuentra usada. Si el molinete no recibió la respuesta,"
    nota "reintenta con el mismo id y le contestan lo mismo: es el mismo ingreso, la persona todavía"
    nota "no pasó. El rechazo y el reintento no escriben nada: el líder contesta con lo confirmado."
    descartar_traza
    pausa

    parte "Analytics y reportes"
    mostrar "$L" ANALYTICS 1
    nota "Entradas vendidas, ingresos en centavos y personas que ya ingresaron, al momento."
    HOY=$(date -u +%F)
    echo "  reporte_log diario $DIR/nodo-$L.log $HOY"
    ./target/debug/reporte_log diario "$DIR/nodo-$L.log" "$HOY" | sed 's/^/    /'
    echo "  reporte_log mensual $DIR/nodo-$L.log ${HOY%-*}"
    ./target/debug/reporte_log mensual "$DIR/nodo-$L.log" "${HOY%-*}" | sed 's/^/    /'
    nota "Los reportes leen el log en disco de un nodo, sin hablar con el cluster: las ventas"
    nota "concretadas del día y los cobros del mes por estado final. Se programan con cron."
    pausa
fi

if quiere 3; then
    esperar_lider
    titulo "3. Concurrencia"

    LIBRES=$(pedir "$L" EVENTOS | awk '{ for (i = 4; i <= NF; i += 3) if ($i == 2) print $(i + 2) }')
    parte "60 clientes a la vez por los $LIBRES asientos del evento 2"
    DIRECCIONES=$(for id in $(seq 1 "$NODOS"); do printf '127.0.0.1:%s,' $((8000 + BASE + id)); done)
    descartar_traza
    echo "  cada uno de los 60 clientes manda 5 veces RESERVAR <id> 2 1: un asiento del evento 2,"
    echo "  con un id nuevo por pedido, y sigue la redirección hasta el líder"
    ./target/debug/carga_nodo --nodos "${DIRECCIONES%,}" --clientes 60 --pedidos 5 --comando "RESERVAR {id} 2 1" \
        | sed -n 's/.* duracion_ms=\([0-9]*\).* ok=\([0-9]*\) err=\([0-9]*\) fallas=\([0-9]*\).*/  300 pedidos en \1 ms: \2 reservas, \3 rechazos, \4 sin respuesta/p'
    # de la traza, una respuesta de cada tipo; los rechazos son todos iguales y salen juntos
    RESPUESTAS=$(c novedades | grep -E "\\[nodo $L\\] le contesto al cliente: (OK RESERVA|ERR RECHAZADO)")
    echo "  el líder contesta, por ejemplo:"
    { echo "$RESPUESTAS" | grep -m1 'OK RESERVA'; echo "$RESPUESTAS" | grep -m1 'ERR RECHAZADO'; } \
        | sed 's/.*le contesto al cliente: /    /'
    confirmadas "$L" | awk '$3 == "RESERVAR" && $5 == 2 { for (i = 8; i <= NF; i++) veces[$i]++ }
        END { for (asiento in veces) { total++; if (veces[asiento] > 1) repetidos++ }
              printf "  en el log del líder: %d asientos reservados, %d repetidos\n", total, repetidos }'
    mostrar "$L" EVENTOS
    nota "El líder decide las escrituras de a una, en el orden del log: los que llegan tarde"
    nota "reciben un rechazo y ningún asiento queda con dos dueños."
    descartar_traza
    pausa

    parte "30 molinetes a la vez con la misma entrada"
    ID=$(reservar r-molinetes 1)
    pedir "$L" COMPRAR "$ID" op-molinetes mara@mail.com 50000 > /dev/null
    ASIENTO=$(primer_asiento "$ID")
    ENTRADA="$ID-$ASIENTO"
    # la fase 2 de la compra sigue después de la respuesta: se espera a que termine, para que en
    # la traza quede solo lo de los molinetes
    for _ in $(seq 1 40); do
        pedir "$L" ESTADO "$ID" | grep -q TERMINADA && break
        sleep 0.1
    done
    rm -rf "$DIR/molinetes"
    mkdir -p "$DIR/molinetes"
    descartar_traza
    MOLINETES=""
    for n in $(seq 1 30); do
        pedir "$L" VALIDAR "molinete-$n-lectura-1" "$ENTRADA" > "$DIR/molinetes/$n" &
        MOLINETES="$MOLINETES $!"
    done
    # sin comillas a propósito: cada pid es una palabra
    wait $MOLINETES
    sleep 0.3
    por_dentro "\\[nodo $L\\] (la entrada $ENTRADA|decido la seq [0-9]*: VALIDAR|hay una escritura en curso|todavía no tengo todo mi log|la seq [0-9]* está en una mayoría)"
    echo "  la entrada $ENTRADA, desde 30 molinetes a la vez:"
    cat "$DIR"/molinetes/* | sort | uniq -c | sed 's/^ */    /'
    echo "  entró por el molinete $(grep -lx OK "$DIR"/molinetes/* | xargs -n 1 basename)"
    confirmadas "$L" | awk -v r="$ID" -v a="$ASIENTO" '$3 == "VALIDAR" && $5 == r && $6 == a { n++ }
        END { printf "  en el log del líder: %d ingreso con esa entrada\n", n }'
    nota "Los 30 pedidos llegan casi juntos. El líder decide las escrituras de a una y solo con todo"
    nota "su log confirmado: los que llegan mientras el primer VALIDAR espera la mayoría quedan en la"
    nota "cola. Cuando les toca, igual que los que llegan después, ven la entrada usada y se rechazan"
    nota "sin escribir nada."
    descartar_traza
    pausa
fi

if quiere 4; then
    esperar_lider
    titulo "4. Se cae el líder con tres compras en curso"
    latencia_pagos 500
    echo "  pagos tarda medio segundo en contestar cada mensaje, para que el líder caiga con las"
    echo "  compras por la mitad"
    COMPRAS=""
    for n in 1 2 3; do COMPRAS="$COMPRAS $(reservar "r-caida-$n" 1)"; done
    rm -rf "$DIR/caida"
    mkdir -p "$DIR/caida"
    descartar_traza
    n=0
    for ID in $COMPRAS; do
        n=$((n + 1))
        pedir "$L" COMPRAR "$ID" "op-caida-$n" "cliente$n@mail.com" 50000 > "$DIR/caida/$n" 2>&1 &
    done
    # pagos tarda medio segundo en contestar: a esta altura las tres están en PREPARANDO
    sleep 0.2
    VIEJO=$L
    echo "  el nodo $VIEJO recibe tres COMPRAR y se cae antes de que pagos conteste:"
    ANTES=$(por_dentro "\\[nodo $VIEJO\\] (decido la seq [0-9]*: PREPARAR|la seq [0-9]* está en una mayoría|reviso las compras|sigo la de la reserva|la de la reserva [0-9]* (ya terminó|la está siguiendo)|llamo a|pagos contestó|mail contestó)")
    matar "$VIEJO"
    echo "$ANTES"
    nota "Los tres PREPARAR ya están commiteados en una mayoría y mail contestó READY, pero pagos"
    nota "todavía no contestó ninguno."
    if echo "$ANTES" | grep -q 'reviso las compras'; then
        nota "En el medio pasó la revisión de compras a medias, que corre cada 2 s: encontró las"
        nota "compras, pero como las siguen las conexiones de sus clientes, no las tocó."
    fi
    echo "  nodo $VIEJO caído"
    sleep 0.2
    RESPUESTAS=$(cat "$DIR"/caida/*)
    echo "  a los tres clientes se les corta la conexión: ${RESPUESTAS:-ninguno recibió respuesta}"
    esperar_lider "$VIEJO"
    sleep 0.3
    por_dentro "dejó de latir|me postulo|asumo en la época|entrada vacía|$(mensajes_eleccion "$L")"
    nota "Las réplicas dejan de recibir REPLICAR, pasa el umbral y se postulan. Asume el nodo $L."
    for ID in $COMPRAS; do mostrar "$L" ESTADO "$ID"; done
    nota "Las compras quedaron en la fase 1 en el log, y el líder nuevo no tiene las conexiones de"
    nota "los clientes."
    echo "  la revisión de compras a medias del nodo $L:"
    for _ in $(seq 1 60); do
        PENDIENTES=0
        for ID in $COMPRAS; do
            pedir "$L" ESTADO "$ID" | grep -q TERMINADA || PENDIENTES=1
        done
        [ "$PENDIENTES" = 0 ] && break
        sleep 0.25
    done
    por_dentro "\\[nodo $L\\] (reviso las compras|sigo la de la reserva|la de la reserva [0-9]* (ya terminó|la está siguiendo)|llamo a|pagos contestó|mail contestó|decido la seq [0-9]*: (CONFIRMAR|TERMINAR))"
    for ID in $COMPRAS; do mostrar "$L" ESTADO "$ID"; done
    nota "Las sigue la revisión de compras a medias, que corre cada 2 s en el líder: busca en el log"
    nota "las compras sin terminar y sigue cada una desde la fase en que quedó. Las tres estaban en"
    nota "la fase 1, así que repite el PREPARE con el mismo operacion_id y, con los dos READY, sigue"
    nota "como siempre: CONFIRMAR, COMMIT a pagos y a mail, y TERMINAR."
    echo "  lo que contestaron pagos y mail:"
    grep 'op-caida' "$DIR/pagos.out" | sed 's/^/    /'
    grep 'op-caida' "$DIR/mail.out" | sed 's/^/    /'
    nota "Los dos ya tenían anotado el primer PREPARE: al repetido contestan lo mismo, sin hacer nada"
    nota "de nuevo (repetida=true). El cobro sale una sola vez, con el COMMIT a pagos, y las entradas"
    nota "también, con el COMMIT a mail, que sale después de que pagos cobró."
    PRIMERA=$(echo "$COMPRAS" | awk '{ print $1 }')
    pedir_y_ver "$L" "\\[nodo $L\\] la operación" COMPRAR "$PRIMERA" op-caida-1 cliente1@mail.com 50000
    nota "Al cliente se le cortó la conexión y no sabe si su compra quedó: la repite igual, con el"
    nota "mismo operacion_id. El líder nuevo la encuentra en el log y le contesta cómo terminó, sin"
    nota "volver a cobrar."
    latencia_pagos 0
    descartar_traza
    pausa
fi

if quiere 5; then
    esperar_lider
    if [ -z "$CAIDO" ]; then
        # sin el paso 4 no hay ningún nodo caído: se cae una réplica y el líder sigue sin ella
        REPLICA=$(una_replica)
        titulo "5. Se cae el nodo $REPLICA y vuelve: lee su disco y se pone al día"
        descartar_traza
        matar "$REPLICA"
        echo "  nodo $REPLICA caído, una réplica. Mientras no está, el líder anota tres reservas:"
        sleep 0.3
        for n in 1 2 3; do reservar "r-atraso-$n" 1 > /dev/null; done
        sleep 0.3
        por_dentro "\\[nodo $L\\] (decido la seq|el nodo $REPLICA no contestó|la seq [0-9]* está en una mayoría)"
        nota "Sin el nodo $REPLICA quedan cuatro de cinco, que siguen siendo mayoría: cada entrada se"
        nota "confirma con otras dos réplicas y el sistema sigue atendiendo."
    else
        titulo "5. Vuelve el nodo $CAIDO: lee su disco y se pone al día"
    fi
    descartar_traza
    VUELTA=$(c revivir "$CAIDO" | filtrar "\\[nodo $CAIDO\\] (arranco|veo la época|llega REPLICAR|el nodo [0-9]* asumió|el líder avisa)|\\[nodo $L\\] (le mando al nodo $CAIDO|el nodo $CAIDO contestó)")
    echo "$VUELTA"
    c estado | sed 's/^/  /'
    nota "Arranca aplicando lo confirmado en su disco."
    if echo "$VUELTA" | grep -q 'veo la época'; then
        nota "Ve una época mayor que la suya, porque mientras estaba caído hubo una elección: la"
        nota "adopta y sigue al líder nuevo."
    else
        nota "El líder y la época son los mismos que cuando se cayó: lo sigue como antes."
    fi
    # REPLICAR <id> <época> <seq-anterior> <época-anterior> <confirmado> <cantidad> <entradas>
    read -r ANTERIOR EPOCA_ANTERIOR CONFIRMADO CANTIDAD <<< "$(echo "$VUELTA" \
        | grep "le mando al nodo $CAIDO: REPLICAR" | tail -1 \
        | sed 's/.*: REPLICAR [0-9]* [0-9]* \([0-9]*\) \([0-9]*\) \([0-9]*\) \([0-9]*\) .*/\1 \2 \3 \4/')"
    if [ -n "$CANTIDAD" ]; then
        nota "El líder le manda en un solo REPLICAR las $CANTIDAD entradas que le faltan: las que siguen"
        nota "a la seq $ANTERIOR de la época $EPOCA_ANTERIOR, que los dos tienen igual. El nodo $CAIDO coincide"
        nota "en esa, así que las anota, y como el confirmado que viaja es $CONFIRMADO, las aplica todas."
    fi
    CAIDO=""
    descartar_traza
    pausa
fi

if quiere 6; then
    esperar_lider
    titulo "6. Se cae pagos en medio de una compra"
    revivir_caido
    ID=$(reservar r-sin-pagos 2)
    descartar_traza
    c matar pagos | sed 's/^/  /'
    mostrar "$L" EVENTOS
    REVISION="reviso las compras|sigo la de la reserva|la de la reserva [0-9]* (ya terminó|la está siguiendo)"
    COMPRA=$(pedir_y_ver "$L" "\\[nodo $L\\] (decido la seq [0-9]*: (PREPARAR|ABORTAR)|llamo a|(pagos|mail) contestó|pagos no contestó|$REVISION)" \
        COMPRAR "$ID" op-sin-pagos beto@mail.com 90000)
    echo "$COMPRA"
    mostrar "$L" ESTADO "$ID"
    mostrar "$L" EVENTOS
    nota "La conexión del cliente lleva la compra: anota PREPARAR y les manda el PREPARE a pagos y"
    nota "a mail. Mail contesta READY, pero pagos no contesta. A los 3 segundos el líder anota"
    nota "ABORTAR, que libera los asientos, y recién ahí le contesta al cliente que la compra se"
    nota "abortó y por qué. No se cobró nada."
    if echo "$COMPRA" | grep -q 'la está siguiendo'; then
        nota "Mientras espera a pagos pasa la revisión de compras a medias: la encuentra en el log,"
        nota "pero como la está siguiendo la conexión del cliente, no la toca."
    fi
    nota "Después de contestar, la misma conexión le manda el ABORT a pagos, que sigue sin contestar:"
    nota "la compra queda decidida pero sin terminar."
    pausa
    # la conexión ya terminó con su ABORT: se espera a que la revisión lo repita una vez
    for _ in $(seq 1 40); do
        [ "$(grep -c 'no contestó el ABORT op-sin-pagos' "$DIR/nodo-$L.out")" -ge 2 ] && break
        sleep 0.25
    done
    echo "  mientras pagos sigue caído:"
    por_dentro "\\[nodo $L\\] (llamo a|(pagos|mail) contestó|pagos no contestó|$REVISION)"
    nota "La revisión de compras a medias la encuentra, ve el ABORTAR sin el TERMINAR y repite el"
    nota "ABORT a pagos cada 2 s. A mail todavía no le manda nada: en la fase 2 va primero pagos y,"
    nota "cuando contesta, mail. Mail sigue guardando las entradas que separó con su READY."
    pausa
    c revivir pagos | sed 's/^/  /'
    for _ in $(seq 1 40); do
        grep -q 'ABORT op-sin-pagos' "$DIR/mail.log" 2>/dev/null && break
        sleep 0.25
    done
    sleep 0.3
    por_dentro "\\[nodo $L\\] (llamo a|(pagos|mail) contestó|pagos no contestó|decido la seq [0-9]*: TERMINAR|$REVISION)"
    nota "En la revisión siguiente pagos contesta el ABORT. Recién ahí va el ABORT a mail, que"
    nota "descarta las entradas que había guardado, y con las dos respuestas se anota TERMINAR."
    echo "  lo que anotó cada servicio en su log:"
    logs_servicios op-sin-pagos
    nota "Pagos nunca recibió el PREPARE, así que no tenía nada separado para esta compra. Igual"
    nota "contesta FINISHED al ABORT: abortar algo que no conoce no le cambia nada, y así la compra"
    nota "puede terminar."
    descartar_traza
    pausa
fi

if quiere 7; then
    esperar_lider
    titulo "7. Sin mayoría no se confirma nada"
    revivir_caido
    A=$(una_replica)
    B=$(una_replica "$A")
    C=$(una_replica "$A" "$B")
    matar "$A"
    matar "$B"
    echo "  nodos $A y $B caídos: quedan tres de cinco, que todavía es mayoría"
    pedir_y_ver "$L" "\\[nodo $L\\] la seq [0-9]* está en una mayoría" RESERVAR r-con-tres 1 1
    descartar_traza
    matar "$C"
    echo "  nodo $C caído: quedan dos de cinco"
    pedir_y_ver "$L" "\\[nodo $L\\] (decido|le mando al nodo [0-9]*: REPLICAR .*r-con-dos|el nodo [0-9]* (no )?contestó el REPLICAR|venció la espera|pasó el umbral)" \
        RESERVAR r-con-dos 1 1
    mostrar "$L" EVENTOS
    echo "  el final del log en disco del nodo $L:"
    c log "$L" | tail -3 | sed 's/^/    /'
    nota "La reserva quedó anotada en dos nodos y sin confirmar: en el log del nodo $L está la entrada"
    nota "y no su COMMIT. Al cliente se le dice que no se sabe. Sin respuesta de una mayoría el líder"
    nota "deja de serlo, y tampoco contesta lecturas."
    INCIERTA=$(c log "$L" | awk '$3 == "RESERVAR" { id = $6 } END { print id }')
    descartar_traza
    echo "  vuelve el nodo $C: otra vez hay tres de cinco"
    VUELTA=$(c revivir "$C")
    esperar_lider
    sleep 0.5
    ELECCION=$({ echo "$VUELTA"; c novedades; } | grep -E '^  [0-9][0-9]:' \
        | filtrar "me postulo|asumo en la época|entrada vacía|\\[nodo $L\\] la seq [0-9]* está en una mayoría|$(mensajes_eleccion "$L")|\\[nodo $C\\] llega REPLICAR del nodo $L")
    echo "$ELECCION"
    mostrar "$L" ESTADO "$INCIERTA"
    nota "Gana la elección el nodo $L, que tiene la entrada en duda: en su ELECTION manda la época y"
    nota "la seq de su última entrada, y nadie tiene un log más completo. Al asumir le manda al nodo"
    nota "$C lo que le falta, la entrada en duda incluida, y anota su entrada vacía."
    if echo "$ELECCION" | grep -q 'contesto FALTA'; then
        nota "El primer REPLICAR sale desde más adelante de lo que el nodo $C tiene: contesta FALTA con"
        nota "la seq que le falta y el líder se lo vuelve a mandar desde ahí."
    fi
    nota "Cuando la vacía está en una mayoría, su COMMIT confirma todo el log hasta ahí: también la"
    nota "seq $INCIERTA, que ya está en tres nodos."
    pedir_y_ver "$L" "\\[nodo $L\\] el pedido" RESERVAR r-con-dos 1 1
    nota "El cliente que recibió SIN_QUORUM repite el pedido con el mismo id: le contestan esa"
    nota "reserva, la $INCIERTA, y en el log no se anota otra."
    c revivir "$A" > /dev/null
    c revivir "$B" > /dev/null
    CAIDO=""
    descartar_traza
    pausa
fi

if quiere 8; then
    titulo "8. Al final: los cinco nodos iguales y las cuentas cerradas"
    for id in $(seq 1 "$NODOS"); do
        vivo "$id" || c revivir "$id" > /dev/null
    done
    esperar_lider
    # las compras que hayan quedado a medias las termina el líder; se espera a que no quede ninguna
    for _ in $(seq 1 60); do
        [ -z "$(compras_a_medias "$L")" ] && break
        sleep 0.25
    done
    sleep 1.5
    c estado | sed 's/^/  /'
    SUMAS=""
    for id in $(seq 1 "$NODOS"); do
        SUMA=$(confirmadas "$id" | cksum | cut -d' ' -f1)
        echo "  nodo $id: $(confirmadas "$id" | wc -l | tr -d ' ') entradas confirmadas, cksum $SUMA"
        SUMAS="$SUMAS$SUMA\n"
    done
    nota "El cksum es una suma de control del texto de las entradas confirmadas de cada nodo, en"
    nota "orden: cambia si cambia cualquier entrada, su época o su lugar en el log."
    if [ "$(printf '%b' "$SUMAS" | sort -u | wc -l | tr -d ' ')" = 1 ]; then
        nota "Es igual en los cinco: tienen confirmadas las mismas entradas, en el mismo orden."
    else
        nota "Los logs confirmados no coinciden."
    fi
    confirmadas "$L" > "$DIR/confirmadas"
    CUENTAS=$(awk '
        FILENAME == ARGV[1] && $3 == "PREPARAR" { operacion[$4] = $5 }
        FILENAME == ARGV[1] && $3 == "CONFIRMAR" { vendida[operacion[$4]] = 1 }
        FILENAME == ARGV[1] && $3 == "ABORTAR" { abortada[operacion[$4]] = 1 }
        FILENAME == ARGV[1] && $3 == "VALIDAR" { usos[$5 "-" $6]++ }
        FILENAME == ARGV[2] && $1 == "COMMIT" { cobrada[$2] = 1 }
        FILENAME == ARGV[3] && $1 == "COMMIT" { enviada[$2] = 1 }
        END {
            for (o in vendida) { ventas++; if (!(o in cobrada)) sin_cobro++; if (!(o in enviada)) sin_mail++ }
            for (o in abortada) { abortos++; if (o in cobrada) abortada_cobrada++; if (o in enviada) abortada_enviada++ }
            for (o in cobrada) { cobros++; if (!(o in vendida)) cobro_sin_venta++ }
            for (o in enviada) { mails++; if (!(o in cobrada)) mail_sin_cobro++ }
            for (e in usos) { ingresos++; if (usos[e] > 1) repetidas++ }
            printf "  ventas en el log: %d, %d sin cobrar y %d sin mail\n", ventas, sin_cobro, sin_mail
            printf "  compras abortadas en el log: %d, %d cobradas y %d con mail\n", abortos, abortada_cobrada, abortada_enviada
            printf "  cobros en pagos: %d, %d sin su venta\n", cobros, cobro_sin_venta
            printf "  mails con entradas: %d, %d sin su cobro\n", mails, mail_sin_cobro
            printf "  ingresos: %d, %d con una entrada que ya había entrado\n", ingresos, repetidas
            exit (sin_cobro + sin_mail + abortada_cobrada + abortada_enviada + cobro_sin_venta + mail_sin_cobro + repetidas > 0)
        }' "$DIR/confirmadas" "$DIR/pagos.log" "$DIR/mail.log")
    CERRADAS=$?
    echo "$CUENTAS"
    if [ "$CERRADAS" = 0 ]; then
        nota "Cruzando el log con lo que anotaron pagos y mail: cada venta tiene su cobro y su mail,"
        nota "ninguna compra abortada se cobró ni mandó entradas, no hay cobros ni mails sin venta y"
        nota "ninguna entrada se usó dos veces."
    else
        nota "Las cuentas no cierran: hay que mirar qué pasó."
    fi
fi

if quiere 9; then
    esperar_lider
    titulo "9. Un líder detenido no sigue siendo líder cuando despierta"
    revivir_caido
    DETENIDO=$L
    descartar_traza
    kill -STOP "$(pid_de "$DETENIDO")"
    echo "  nodo $DETENIDO detenido: el proceso sigue vivo, pero no corre"
    esperar_lider "$DETENIDO"
    sleep 0.3
    por_dentro "dejó de latir|me postulo|asumo en la época|$(mensajes_eleccion "$L")"
    nota "El nodo detenido no contesta el ELECTION ni rechaza la conexión: el candidato lo espera"
    nota "un umbral entero y asume con los que lo aceptaron, que son mayoría."
    mostrar "$L" RESERVAR r-lider-nuevo 1 1
    NUEVO=$L
    descartar_traza
    kill -CONT "$(pid_de "$DETENIDO")"
    echo "  nodo $DETENIDO despierto"
    sleep 1.2
    esperar_lider "$DETENIDO"
    sleep 0.5
    DESPIERTA=$(por_dentro "\\[nodo $DETENIDO\\] (estuve detenido|pasó el umbral|llega ELECTION|me postulo|le mando al nodo [0-9]*: ELECTION|llega un mensaje|el nodo [0-9]* contesta OK|el nodo [0-9]* asumió|llega REPLICAR)|\\[nodo $NUEVO\\] (hay una época|el nodo $DETENIDO contestó el (COORDINATOR|ELECTION|REPLICAR))|me postulo|asumo en la época")
    echo "$DESPIERTA"
    mostrar "$DETENIDO" EVENTOS
    nota "Al despertar ve que pasó el umbral sin respuesta de una mayoría y deja de ser líder antes"
    nota "de atender nada."
    if echo "$DESPIERTA" | grep -q "\\[nodo $DETENIDO\\] llega ELECTION.*Contesto OK y me postulo"; then
        nota "Pero lo primero que procesa son los mensajes que le llegaron mientras estaba detenido, y"
        nota "entre ellos hay un ELECTION de cuando su log era igual al del que se postulaba. Por el id"
        nota "tiene más prioridad: contesta OK y se postula con una época mayor, como dice la regla. Con"
        nota "esa época rechaza lo que le manda el nodo $NUEVO, y el nodo $NUEVO, al ver una época mayor, deja"
        nota "de ser líder. Los demás tienen un log más completo que el del nodo $DETENIDO: le contestan OK"
        nota "y se postulan. Gana el nodo $L y el nodo $DETENIDO lo sigue como réplica."
        nota "No se pierde nada y no puede ganar un log incompleto, pero hay una elección de más: es lo"
        nota "que cuesta un nodo que vuelve con mensajes viejos. Pasa cuando lee ese ELECTION antes que"
        nota "el COORDINATOR del nodo $NUEVO, y el orden entre las conexiones no está fijo: en otra corrida"
        nota "puede leer primero el COORDINATOR y no hay elección."
    else
        nota "Después conoce la época nueva y sigue al nodo $L como réplica."
        if echo "$DESPIERTA" | grep -q "\\[nodo $DETENIDO\\] llega un mensaje del nodo [0-9]* de la época [0-9]*, anterior a la mía"; then
            nota "Los ELECTION que le llegaron mientras estaba detenido son de épocas anteriores a la que"
            nota "ya conoce: los rechaza con EPOCA_VIEJA y no pasa nada más. Si leyera alguno antes que el"
            nota "COORDINATOR, podría postularse y forzar una elección de más."
        fi
    fi
    descartar_traza
    pausa
fi

echo
echo "fin. Lo que imprimió cada nodo quedó en $DIR/nodo-N.out, y su log en $DIR/nodo-N.log"
