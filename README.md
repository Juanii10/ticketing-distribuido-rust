# Sistema de ticketing distribuido

Trabajo práctico de Programación Concurrente, 2C 2026. Backend para la venta y validación de entradas de eventos deportivos: un cluster de nodos que replica un log de operaciones, servicios externos de pagos y mail simulados, analytics en vivo, reportes batch, un validador de ingreso para comparar estrategias y generadores de carga. Todo en Rust, un proceso por instancia, con comunicación por sockets TCP y protocolos de texto de una línea por mensaje. El único crate externo es `tokio`, sobre el que corren los servidores (el nodo, los mocks de pagos y mail y el validador de ingreso), con una tarea por conexión; está permitido porque se vio en clase.

## Trabajo en grupo

Lo hicimos entre tres integrantes, como el grupo *Better Call Mutex*, para la materia Programación Concurrente de la Facultad de Ingeniería de la UBA (FIUBA). Este repositorio es una copia del original de la cátedra, sin el historial de commits.

| Integrante | Parte |
|---|---|
| **Melina Callebaut** | El nodo del cluster: log replicado y en disco, elección de líder (Bully, elegido con el prototipo que lo compara con Ring), compra con commit en dos fases, puesta al día de réplicas atrasadas, tests de fallas sobre el cluster, generador de carga del cluster y la demo. |
| **Alessandro Perez** | Los servicios simulados de pagos y mail (`mock_pagos`, `mock_mail`, `common`), el validador de ingreso con candado global y mapa particionado, y el generador de carga del validador. |
| **Juan Ignacio Darsaut** | El inventario de asientos, analytics en vivo, reportes batch, el actor por puerta en el validador, la atención asíncrona de clientes con Tokio y las mediciones de cada una de esas decisiones. |

Cada integrante documentó su parte en `docs/`, y el uso de IA de cada uno está en `PROMPTS.md`.

## Mi parte

Soy Juan Ignacio Darsaut. Cada decisión la comparé con al menos dos prototipos bajo la misma carga, en `--release` sobre una máquina de 12 núcleos. El detalle está en mi [informe](docs/informe_juan_ignacio_darsaut.md) y, paso a paso, en mi [bitácora](docs/bitacora_juan_ignacio_darsaut.md).

- **Inventario de asientos** ([`inventario`](inventario/)): reservas todo o nada, confirmar y liberar, sugerencia de asientos contiguos, vencimiento de reservas con un barredor y traducción de errores a códigos del protocolo. Comparé un candado global contra un candado por zona: con una operación larga y 8 hilos, el candado por zona rinde 5,6 veces más. El orden fijo de los candados evita el deadlock, y lo prueba un test que con el orden incorrecto falla siempre.
- **Atención de clientes con Tokio** (en [`nodo`](nodo/)): con 10.000 conexiones abiertas, hilo por conexión, pool fijo y async. Async responde el 100 % con 16 hilos y un tercio de la memoria; hilo por conexión necesita 10.011 hilos; el pool fijo responde apenas el 0,3 %. Las tres quedan en el nodo detrás de `--atencion`.
- **Actor por puerta** ([`validacion_ingreso`](validacion_ingreso/)): la tercera estrategia de validación, sin `Mutex`, con un hilo y un canal por puerta. Rinde un 18 % menos que las otras dos, pero tiene la cola de latencia más corta: p99,9 de 1,1 ms contra 14,1 ms del candado global.
- **Analytics en vivo** ([`analytics`](analytics/)): contadores atómicos frente a una consulta bajo demanda. Los contadores registran 17,6 millones de ventas por segundo, contra 2,1 millones, y responden en el mismo tiempo con cualquier historial. Quedaron dentro del estado replicado del nodo, junto con `VALIDAR` y `ANALYTICS` pasando por el log.
- **Reportes batch** ([`reportes`](reportes/)): reporte diario de ventas concretadas y mensual de cobros por estado final, leyendo el log en disco. Como hilo dentro del nodo hacía las compras 2,2 veces más lentas; como proceso aparte no se nota.

## Qué hay en el repositorio

| Crate | Qué es |
|---|---|
| `nodo` | Un nodo del cluster: atiende clientes, replica el log, elige líder, lleva la compra contra pagos y mail, valida entradas, responde analytics, persiste su log y pone al día a las réplicas atrasadas. Todos los nodos corren el mismo binario. |
| `inventario` | Eventos, zonas, asientos y reservas: reservar todo o nada, confirmar, liberar y sugerir asientos contiguos. Además, para comparar, dos prototipos concurrentes (candado global y candado por zona) y un inventario con vencimiento y barredor. |
| `analytics` | El resumen de ventas e ingreso por evento que responde `ANALYTICS`, y dos prototipos para llevarlo: contadores atómicos y suma bajo demanda. |
| `reportes` | Reportes batch sobre el log en disco: totales por evento, ventas concretadas de un día y cobros de un mes por estado final. Binario `reporte_log`. |
| `mock_pagos` | Procesador de pagos simulado, participante del commit en dos fases de la compra: reserva el monto con `PREPARE`, lo cobra con `COMMIT` y lo suelta con `ABORT`. Anota cada paso en un log propio en disco. Con rechazo, caída y latencia configurables. |
| `mock_mail` | Servicio de mail simulado, el otro participante: guarda las entradas con `PREPARE`, las envía con `COMMIT` y las descarta con `ABORT`, con su log en disco. Con caída y latencia configurables. |
| `validacion_ingreso` | Validador de entradas independiente del cluster, para comparar tres estrategias de exclusión con la misma carga: candado global, mapa particionado y un actor por puerta. |
| `generador_carga` | Carga contra el validador: N hilos validando, con throughput y percentiles. |
| `carga_nodo` | Carga contra el cluster: N clientes concurrentes que siguen al líder, con throughput y percentiles. |
| `prototipo_eleccion` | El prototipo con el que se eligió el algoritmo de elección: Bully y Ring adaptados al log replicado, sobre un simulador con tiempo virtual, y la comparación de mensajes y tiempos con 3 a 31 nodos. |
| `common` | Lo que comparten los mocks: el estado de un participante del commit en dos fases con su log en disco, y un generador pseudoaleatorio. |

Además:
- `config/`: la lista de nodos y el catálogo de eventos;
- `mediciones/`: los scripts de medición, sus resultados y el análisis;
- `scripts/demo.sh`: la demo guiada;
- `scripts/cluster.sh`: levanta un cluster y lo deja corriendo para probarlo a mano;
- `docs/`: el informe de cada integrante sobre su parte, con las decisiones, las mediciones y las correcciones;
- `PROMPTS.md`: el registro del uso de IA.

## Compilar y probar

Rust stable. Desde la raíz:

```
cargo build --release --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Además de los tests unitarios, `nodo/tests/` tiene dos grupos de tests del cluster.

`simulacion` prueba el protocolo sobre un cluster simulado: varios nodos en un mismo proceso, con el tiempo, la red y el disco en manos del test. Lo que corre es la misma máquina de estados que usa el proceso, así que se puede matar a un nodo entre dos mensajes, cortar un enlace o detener un proceso, y repetir la corrida igual todas las veces. Tiene casos escritos a mano de replicación, elección, cambio de líder, pedidos repetidos, vencimientos y compras a medias que sigue otro líder, y corridas al azar con semilla. Después de cada evento controla lo que el protocolo tiene que cumplir siempre: un solo líder por época, lo confirmado es igual en todos los nodos y no cambia nunca, quien asume tiene en su log todo lo que se confirmó antes, y ninguna reserva vence antes de que pase su duración.

Los otros levantan los nodos como procesos reales:

- `cluster_failover` mata al líder con clientes comprando y verifica que no se pierde ni se duplica nada.
- `atencion_conexiones` abre trescientas conexiones contra un nodo y verifica que todas responden y que no le cuestan un hilo cada una.
- `escenarios_cluster` corre once escenarios de concurrencia y fallas:
  - muchos clientes por los mismos asientos;
  - pagos y mail fallando mientras cae el líder;
  - cancelar durante la compra;
  - comprar justo al vencer;
  - una réplica que despierta de una pausa;
  - el reinicio total con compras a medias en cada punto del camino;
  - pagos caído durante el `PREPARE`, que aborta la compra;
  - mail caído después del commit, que deja la venta hecha y la compra sin terminar hasta que vuelve;
  - cinco nodos que se quedan sin mayoría;
  - una escritura que queda anotada sin mayoría y se confirma cuando la mayoría vuelve;
  - un líder detenido que vuelve como réplica del que lo reemplazó.

  Al final de cada uno verifica, sobre lo confirmado en los logs en disco y lo que registraron pagos y mail, que todos los nodos tienen lo mismo, que ningún asiento tiene dos dueños, que no hay cobro sin su venta anotada y que ninguna entrada salió sin cobro.

Los escenarios corren de a uno y usan los puertos 17001 a 22121. Con `CONSERVAR=1` quedan los logs de cada nodo para mirarlos.

## Correr el sistema

Lo más corto es la demo, que levanta pagos, mail y cinco nodos y recorre los casos clave de la operación, con una pausa entre una parte y la siguiente:

```
scripts/demo.sh
```

Los pasos son:
1. el arranque, con la elección de líder;
2. una venta de punta a punta: eventos y asientos, una reserva del pedido al commit, la compra con pagos y mail, el ingreso con una entrada que no se puede usar dos veces, analytics y los reportes diario y mensual;
3. la concurrencia: sesenta clientes a la vez por los mismos asientos y treinta molinetes a la vez con la misma entrada;
4. la caída del líder con compras en curso;
5. la vuelta del nodo caído;
6. la caída de pagos en medio de una compra;
7. la pérdida de la mayoría;
8. los cinco logs comparados, y el log cruzado con lo que anotaron pagos y mail.

En cada uno muestra las respuestas y lo principal de lo que hicieron los nodos por dentro. Con `scripts/demo.sh 4 5` corre solo esos pasos, con `PAUSAS=0` no espera una tecla, con `DETALLE=1` muestra toda la traza y con `DEJAR=1` deja el cluster corriendo al terminar. `scripts/demo.sh 9` muestra un caso que no está en el recorrido: un líder detenido que despierta y ya no es líder. Usa sus propios puertos, del 7501 en adelante, y la carpeta `datos/cluster-5`.

Para probar a mano, `scripts/cluster.sh` levanta el cluster con la traza prendida y lo deja corriendo. Después de cada orden muestra lo que hizo cada nodo por dentro, ordenado por hora:

```
scripts/cluster.sh levantar 3
scripts/cluster.sh pedir 1 RESERVAR ana-1 1 2
scripts/cluster.sh matar 2
scripts/cluster.sh bajar
```

`matar` y `revivir` también aceptan `pagos` o `mail`, para tirar abajo un servicio y volver a levantarlo con su log.

Sin argumentos lista todas las órdenes. `levantar` acepta cualquier cantidad de nodos hasta 99, que es lo que entra en los puertos que usa el script. Sin el script, en terminales separadas:

```
cargo run --release -p mock_pagos
cargo run --release -p mock_mail
cargo run --release -p nodo -- --id 1
cargo run --release -p nodo -- --id 2
cargo run --release -p nodo -- --id 3
```

El orden no importa. Pasado un segundo, los nodos eligen líder: gana el que tiene el log más completo y, si están iguales, el de mayor id. Alcanza con que esté viva una mayoría. Se les habla con cualquier cliente de texto por TCP, por ejemplo `nc`:

```
echo "RESERVAR ana-1 1 2" | nc 127.0.0.1 8001
echo "COMPRAR 1 op-1 ana@mail.com 150000" | nc 127.0.0.1 8001
```

Si el nodo al que se le habla no es líder, responde `ERR NO_LIDER` con la dirección del que sí lo es.

### Nodo

`nodo --id N` lee dos archivos:
- `config/nodos.txt`, con una línea por nodo: `id direccion_nodos direccion_clientes`;
- `config/eventos.txt`, con una línea por evento: `id nombre zonas...`, donde cada zona es `filas x asientos`.

Flags:

| Flag | Qué hace | Por defecto |
|---|---|---|
| `--config` | archivo del cluster | `config/nodos.txt` |
| `--eventos` | catálogo de eventos | `config/eventos.txt` |
| `--log` | log en disco de este nodo | `datos/nodo-N.log` |
| `--latido-ms` | período del latido entre nodos | 300 |
| `--latidos-perdidos` | latidos sin recibir para dar por caído a un nodo | 3 |
| `--reserva-ms` | cuánto dura una reserva antes de vencer | 300000 |
| `--pagos`, `--mail` | direcciones de los servicios externos | `127.0.0.1:9000`, `127.0.0.1:9001` |
| `--sincronizacion` | cuántas entradas lleva cada mensaje a una réplica atrasada: `uno` o `lote:N` | `lote:100` |
| `--fsync` | si espera al disco antes de contestar que anotó una entrada: `si` o `no` | `si` |
| `--traza` | si el nodo imprime paso a paso lo que hace, con la hora: `si` o `no` | `no` |

La cantidad de nodos es la del archivo: el cluster funciona con cualquier N y una escritura queda confirmada cuando está en el disco de una mayoría.

Cada nodo escribe su log en `datos/`. El archivo solo crece y tiene tres tipos de línea:
- `secuencia época operación`: una entrada anotada, todavía sin aplicar. Si aparece una secuencia que ya estaba, la entrada nueva reemplaza a esa y a las que le seguían;
- `COMMIT secuencia`: hasta ahí está confirmado;
- `EPOCA época`: la época más alta que el nodo vio, que queda en disco antes de contestar.

Al arrancar, el nodo lee el archivo y aplica las entradas hasta el último `COMMIT`; las que siguen quedan anotadas hasta que un líder las confirme o las reemplace. Para arrancar de cero, borrar `datos/`.

### Servicios externos

```
mock_pagos --puerto 9000 --log datos/pagos.log --rechazo P --caida P --latencia-ms MS
mock_mail --puerto 9001 --log datos/mail.log --caida P --latencia-ms MS
```

Las probabilidades van en porcentaje: `--rechazo` es la de contestar `RECHAZADO` a un `PREPARE` nuevo y `--caida` la de contestar `ERR NO_DISPONIBLE` a un mensaje cualquiera. La latencia se aplica a cada mensaje. Mail además rechaza una dirección sin `@`.

Cada uno anota en su log lo que va a contestar, espera al disco y recién después contesta. Al arrancar relee el log: un servicio que se cae después de decir `READY` lo sigue sabiendo cuando vuelve. Los dos imprimen cada mensaje en su salida estándar y marcan los repetidos. Los mensajes están en "La compra".

### Reportes

`reporte_log` lee el log en disco de un nodo, sin hablar con él. Las fechas van en UTC.

```
cargo run --release -p reportes --bin reporte_log -- datos/nodo-1.log
cargo run --release -p reportes --bin reporte_log -- diario datos/nodo-1.log [AAAA-MM-DD]
cargo run --release -p reportes --bin reporte_log -- mensual datos/nodo-1.log [AAAA-MM]
```

- **Sin subcomando:** da las ventas confirmadas por evento, de todo el log.
- **`diario`:** lista las ventas concretadas de un día. Sin fecha, reporta el día anterior.
- **`mensual`:** totaliza los cobros de un mes por estado final: aprobado, aprobado sin terminar, rechazado o pendiente. Sin mes, reporta el mes anterior.

Para que corran solos se programan con `cron`, por ejemplo `5 0 * * * reporte_log diario datos/nodo-1.log >> reportes/diario.txt`.

### Validación de ingreso

En el cluster, `VALIDAR` es una operación del log como cualquier otra. El crate `validacion_ingreso` es un servidor aparte para comparar estrategias de exclusión con la misma carga:

```
validacion_ingreso --puerto 9002 --estrategia global|particionado|actores --entradas 1000 --particiones 16
```

A `VALIDAR entrada_id` responde `OK`, `ERR ENTRADA_YA_USADA` o `ERR ENTRADA_INEXISTENTE`. Arranca con las entradas `e0` a `eN`.

### Carga

- **Contra el validador:**
  ```
  generador_carga --direccion 127.0.0.1:9002 --hilos 32 --entradas 1000 --rondas 5
  ```
- **Contra el cluster:** el comando puede ser cualquiera del protocolo de clientes. En los que llevan id de pedido se escribe `{id}` en ese lugar, y cada pedido pone uno propio, que repite si reintenta.
  ```
  carga_nodo --nodos 127.0.0.1:8001,127.0.0.1:8002,127.0.0.1:8003 --clientes 100 --pedidos 100 --comando EVENTOS
  carga_nodo --nodos 127.0.0.1:8001,127.0.0.1:8002,127.0.0.1:8003 --clientes 20 --pedidos 50 --comando "RESERVAR {id} 1 1"
  ```
- **Compras completas y escenarios de fallas:** con `mediciones/escenarios/escenarios.py`.

## Protocolo de clientes

Una línea por comando y una por respuesta. Lo atiende el líder; una réplica responde `ERR NO_LIDER direccion` a todo, o `ERR NO_LIDER ?` si todavía no hay líder.

| Comando | Respuesta |
|---|---|
| `PING` | `OK` |
| `EVENTOS` | `OK EVENTOS n id nombre libres ...` |
| `ASIENTOS evento` | `OK ASIENTOS n asiento ...` |
| `RESERVAR id_pedido evento cantidad` | `OK RESERVA id duracion RESERVADA asiento ...`; el líder elige los asientos, contiguos si puede |
| `COMPRAR reserva operacion_id email monto` | la misma línea con la reserva `CONFIRMADA` si pagos y mail pueden; si la compra se abortó, `ERR RECHAZADO` con el motivo, y la reserva queda `CANCELADA RECHAZADO` |
| `CANCELAR reserva` | `OK RESERVA ... CANCELADA CANCELADO`; solo antes de `COMPRAR` |
| `ESTADO reserva` | `OK RESERVA id duracion estado asiento ...` |
| `VALIDAR id_pedido reserva-zona-fila-numero` | `OK`, `ERR ENTRADA_YA_USADA` o `ERR ENTRADA_INEXISTENTE` |
| `ANALYTICS evento` | `OK entradas=<vendidas> ingresos=<centavos> ingresados=<entradas usadas>` |

Errores:
- **`ERR RECHAZADO motivo`:** el pedido no se puede cumplir.
- **`ERR SIN_QUORUM`:** la operación quedó anotada en el log del líder, pero no llegó a tiempo al disco de una mayoría de los nodos. El resultado es incierto: se confirma si la mayoría vuelve o si el líder siguiente la tiene, y si no se descarta. El cliente repite el pedido con el mismo id.
- **`ERR COMANDO_INVALIDO`:** el comando no se entendió.

Los asientos se escriben `zona-fila-numero`, la duración de la reserva va en milisegundos y el monto en centavos. La entrada de cada asiento es `reserva-asiento`.

Una reserva dura lo que dice `--reserva-ms`. La entrada del log guarda esa duración y no una hora. El líder la cuenta con su reloj desde que aplica la reserva y, cuando se cumple y la reserva sigue sin comprar, anota la entrada que la libera. Lo revisa cada dos segundos, así que la liberación puede tardar eso en quedar escrita; mientras tanto, un `COMPRAR` de esa reserva se rechaza por vencida. La cuenta está solo en la memoria del líder: si cae, el que lo reemplaza cuenta la duración entera desde que empieza a atender, y por eso una reserva puede durar hasta el doble. Ningún nodo decide un vencimiento mirando la hora del sistema, que se usa solo para fechar las ventas en los reportes.

Un cliente al que se le cortó la conexión o que recibió `SIN_QUORUM` no sabe si su pedido quedó, y lo que hace es repetirlo. Para que repetirlo no haga nada dos veces, cada escritura lleva un id de pedido que elige el cliente: el mismo en todos los intentos de un pedido y otro distinto para cada pedido nuevo. En `COMPRAR` ese id es el `operacion_id`. No puede tener espacios ni `|`. El id queda en la entrada del log, y cada nodo lo guarda en su estado al aplicarla, así que también lo reconoce un líder nuevo.

| Pedido | Si llega de nuevo con el mismo id |
|---|---|
| `RESERVAR` | devuelve la misma reserva, como esté en ese momento, sin crear otra |
| `COMPRAR` | devuelve el estado de esa compra, sin cobrar de nuevo |
| `VALIDAR` | `OK`: es el mismo ingreso. Con otro id, `ERR ENTRADA_YA_USADA` |
| `CANCELAR` | no lleva id: la segunda vez responde `ERR RECHAZADO`, porque la reserva ya está cancelada |

Los ids de `RESERVAR`, de `COMPRAR` y de `VALIDAR` se guardan por separado: el mismo texto en dos comandos distintos no se confunde. En `VALIDAR` el id vale junto con la entrada: el mismo id con otra entrada es otro ingreso.

## La compra

Una compra tiene que dejar hechas tres cosas o ninguna: los asientos, el cobro y el envío de las entradas. Se resuelve con un commit en dos fases. El coordinador es el líder, con el log replicado, y los participantes son pagos y mail. Los asientos son del propio nodo y ya quedaron retenidos al reservar.

| Mensaje | A quién | Qué hace el servicio | Respuestas |
|---|---|---|---|
| `PREPARE operacion_id monto` | a pagos | comprueba que puede cobrar y reserva el monto | `READY`, `RECHAZADO` |
| `PREPARE operacion_id email entrada ...` | a mail | comprueba que puede enviar y guarda el mail | `READY`, `RECHAZADO` |
| `COMMIT operacion_id` | a pagos y después a mail | lo hace efectivo: pagos cobra, mail envía | `FINISHED` |
| `ABORT operacion_id` | a pagos y después a mail | deshace lo que había reservado | `FINISHED` |

Los tres se pueden repetir: con el mismo `operacion_id` el servicio contesta lo mismo que la primera vez. Si contesta `ERR NO_DISPONIBLE` o no contesta, el líder repite el mensaje.

| Estado de la reserva | Qué significa |
|---|---|
| `RESERVADA` | Los asientos están retenidos. Puede vencer o cancelarse. |
| `PREPARANDO` | Llegó `COMPRAR` y se les preguntó a pagos y a mail si pueden. Ya no vence ni se cancela. |
| `CONFIRMADA` | Los dos dijeron `READY` y se anotó el commit: la venta está hecha. Falta que pagos cobre y que mail envíe. |
| `TERMINADA` | Pagos cobró y mail envió. |
| `CANCELADA motivo` | Los asientos se liberaron: `VENCIO`, `CANCELADO`, o `RECHAZADO` si la compra se abortó. |

Cada paso es una entrada del log, y el mensaje que sigue sale recién cuando esa entrada está confirmada por la mayoría. Con `COMPRAR` el líder anota `PREPARAR` y les manda el `PREPARE` a los dos a la vez. Si los dos contestan `READY` anota `CONFIRMAR`, que es el commit; si alguno contesta `RECHAZADO` o no contesta en 3 segundos anota `ABORTAR`, que libera los asientos. En ese momento le contesta al cliente: la reserva confirmada o, si se abortó, `ERR RECHAZADO` con el servicio que no pudo, como `ERR RECHAZADO compra abortada: pagos contestó RECHAZADO`. Después manda el `COMMIT` o el `ABORT`, primero a pagos y, cuando contestó `FINISHED`, a mail, y con las dos respuestas anota `TERMINAR`.

Así pagos cobra recién después de que la venta quedó anotada con sus asientos, y mail envía recién después de que pagos cobró. La entrada vale para `VALIDAR` y la venta cuenta en `ANALYTICS` y en los reportes desde `CONFIRMADA`.

La fase 2 se repite hasta que contestan los dos. Cada dos segundos el líder revisa qué compras quedaron a medias y las sigue desde lo que dice el log: en `PREPARANDO` repite el `PREPARE`, en `CONFIRMADA` repite el `COMMIT`, y en una abortada sin terminar repite el `ABORT`. Un líder nuevo hace lo mismo con las compras que dejó el anterior. Si la revisión encuentra una compra que todavía está llevando la conexión de su cliente, sus mensajes salen dos veces, y no pasa nada: pagos y mail contestan lo mismo, y el paso se anota una sola vez.

## Protocolo entre nodos

| Mensaje | Quién lo manda | Respuestas |
|---|---|---|
| `REPLICAR id epoca seq_anterior epoca_anterior confirmado n epoca op \| epoca op ...` | el líder, a cada réplica | `OK ultima_seq`, `FALTA seq`, `NO_COINCIDE`, `EPOCA_VIEJA epoca lider` |
| `ELECTION id epoca epoca_ultima seq_ultima` | el nodo que se postula, a todos | `ACEPTO epoca`, `OK epoca`, `EPOCA_VIEJA epoca lider` |
| `COORDINATOR id epoca` | el que ganó la elección, a todos | `OK epoca`, `EPOCA_VIEJA epoca lider` |

`REPLICAR` es un solo mensaje para tres cosas, según cuántas entradas lleve: sin entradas es el latido, con una es una escritura y con varias es la puesta al día de una réplica atrasada. Siempre lleva hasta dónde está confirmado, que es el aviso de commit, y la secuencia y la época de la entrada anterior a las que trae. La réplica acepta solo si su log coincide con el del líder en esa entrada: si le falta responde `FALTA` con la secuencia desde la que hay que mandarle, y si tiene otra responde `NO_COINCIDE` y el líder retrocede de a una entrada hasta encontrar el punto en común.

La elección es Bully con otra prioridad: en lugar del id solo, se compara la época de la última entrada del log, después su secuencia y después el id. A un `ELECTION` se responde `ACEPTO` si el que se postula tiene más prioridad, y `OK` si no; en ese caso el que responde se postula él, con una época mayor. El candidato asume cuando contestaron todos o venció la espera, si lo aceptó una mayoría. Al asumir anota una entrada vacía de su época, y recién cuando esa entrada está confirmada atiende clientes. Un líder que deja de recibir respuestas de una mayoría se baja solo.

En `EPOCA_VIEJA` el líder va como `?` si el que responde no lo conoce.

Las operaciones del log son:
- `RESERVAR id_pedido evento reserva duracion_ms asientos...`
- `PREPARAR reserva operacion_id email monto en_ms`, que empieza la fase 1 de una compra
- `CONFIRMAR reserva en_ms`, el commit de la compra
- `ABORTAR reserva`, el abort, que libera los asientos
- `TERMINAR reserva`, cuando pagos y mail contestaron el `COMMIT` o el `ABORT`
- `LIBERAR reserva motivo`, por vencimiento o por `CANCELAR`
- `VALIDAR id_pedido reserva asiento`
- `VACIA`, la entrada que anota un líder al asumir

El diseño, las decisiones y su justificación están en los informes de `docs/`.

## Mediciones

`mediciones/README.md` reúne las comparaciones y los comandos para reproducirlas:
- atención de clientes con hilo por conexión, pool y async, que es la comparación por la que el nodo quedó con tareas asincrónicas;
- puesta al día de réplicas, de a una y en lotes;
- tiempo de failover;
- elección de líder, Bully contra Ring, en `prototipo_eleccion/`;
- compras de punta a punta;
- validación con tres estrategias;
- inventario con candado global y con candado por zona;
- analytics;
- reportes.

## Límites conocidos

- El log de los nodos no se compacta.
- La lista de nodos es fija: para agregar o sacar uno hay que cambiar el archivo y reiniciar el cluster.
- El líder lleva una sola escritura en curso por vez y cada una espera al disco en una mayoría de los nodos, así que el throughput de escrituras lo marca el `sync`. Se podría mejorar agrupando varias entradas por `sync`.
- Las fallas que se toleran son caídas y cortes de red, no nodos que mienten. Un nodo que no puede escribir en su disco se detiene.
- El validador aparte no recibe las entradas vendidas desde el cluster: en el cluster, la validación va por el log.
