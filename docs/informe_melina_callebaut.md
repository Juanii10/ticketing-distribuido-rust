# Distribución y resiliencia – Melina Callebaut

Mi parte del trabajo es que el sistema siga vendiendo, sin perder ni duplicar nada, cuando un servidor se cae, se cuelga o se queda atrás. Este informe cuenta:
- cómo está armado el cluster para lograrlo;
- qué pasa con cada tipo de falla, incluidas las que encontramos probando y tuvimos que corregir;
- qué alternativas medimos;
- cómo verificamos que funciona.

Abarca el crate `nodo`, salvo `VALIDAR`, `ANALYTICS` y la atención asíncrona, que agregó Juan Ignacio. También abarca los tests de integración del cluster, la demo, el generador `carga_nodo` y las mediciones de `mediciones/cluster/` y `mediciones/escenarios/`. El registro del uso de IA de esta parte está en la sección con mi nombre de `PROMPTS.md`.

## Lo que pide la consigna

Tres frases del enunciado definen esta parte.
- **Si un servidor de transacciones falla, otro nodo tiene que retomar las operaciones pendientes sin pérdida de datos.**
- **El estado tiene que ser consistente:** ningún asiento para dos personas, ningún cobro sin entrada, ninguna entrada sin cobro.
- **La propagación de estado entre servidores tiene que ser eficiente.**

La dificultad está en que una compra no es una operación sola. Hay que retener asientos, cobrar contra un servicio que no controlamos, mandar las entradas por otro, y confirmar. Un servidor se puede caer entre cualesquiera de esos pasos, y el que lo reemplace tiene que saber dónde quedó la compra sin poder preguntarle.

## La idea central: un log, un escritor, un líder

**El log.** El cluster son tres nodos que corren el mismo binario. En cada momento uno es líder. Todo lo que cambia el estado (reservar, comprar, cancelar, vencer, validar) es una entrada de un log numerado, que el líder escribe y replica a los otros dos. Cada nodo aplica las mismas entradas en el mismo orden y llega al mismo estado. Es el writeahead log de la clase de transacciones, replicado en otros procesos en lugar de escrito en un disco.

Que lo que se replique sea el log y no una foto del estado es lo que resuelve el problema de retomar. Una foto del inventario dice que un asiento está reservado. El log dice, además, que esa reserva ya pasó a `COBRANDO`, con qué `operacion_id` y por qué monto. Con eso, un líder nuevo sabe exactamente qué paso de la compra le toca hacer.

**El determinismo.** Para que aplicar el log dé el mismo resultado en todos los nodos, las decisiones viajan tomadas. Un `RESERVAR` en el log no dice "dos asientos", sino cuáles, con qué id de reserva y hasta qué instante. El líder es el único que elige asientos y el único que mira el reloj; las réplicas solo aplican. Si cada réplica eligiera los asientos por su cuenta, alcanzaría una diferencia mínima de estado para que, después de un failover, el mismo asiento terminara vendido dos veces.

**El escritor.** Dentro del líder, todas las escrituras pasan por un canal a un único hilo escritor, que las atiende de a una. Es un actor con su buzón, como en la clase de actores. Decide sobre el estado con el candado tomado, lo suelta mientras la operación viaja a las réplicas, y lo vuelve a tomar para aplicarla cuando alguna confirmó. Ninguna otra escritura puede colarse en ese hueco porque todas pasan por el mismo hilo, y las lecturas siguen entrando porque el candado está libre. La alternativa era tomar el candado desde que se decide hasta que se aplica, pero entonces cada lectura esperaría una replicación entera.

**La compra.** Es el ciclo de vida de la reserva: `RESERVADA`, `COBRANDO`, `COBRADA`, `CONFIRMADA`, o `CANCELADA` con su motivo. La regla que permite retomar tiene dos partes. Cada paso se escribe en el log antes de la llamada externa que lo sigue. Y esa llamada es idempotente por un id que ya está en el log: el procesador de pagos recuerda cada `operacion_id` y el mail recuerda cada entrada. Quien retoma una compra no necesita averiguar si el anterior llegó a llamar al procesador: vuelve a llamar con el mismo id, y el procesador devuelve lo que ya había decidido o lo decide por primera vez.

Una función sin estado propio mira la reserva y hace el paso que falta. La usan tres:
- la conexión del cliente después de `COMPRAR`;
- un hilo del líder que cada dos segundos vence reservas y retoma compras a medias;
- un cliente que repite `COMPRAR` con el mismo `operacion_id` después de un corte.

El escritor no llama nunca a los servicios externos. Si lo hiciera, cada compra esperaría la latencia del procesador de todas las demás.

## Qué pasa cuando algo falla

**Se cae el líder.**
- *Cómo se detecta.* Cada nodo late cada 300 ms, y el latido lleva su época, la última secuencia que aplicó y el líder que conoce. Pasados tres latidos sin noticias del líder, los otros dos lo dan por caído.
- *Quién asume.* El candidato es el vivo con el log más largo, y a igual largo el de menor id. Cada nodo lo calcula por su cuenta con la información de los latidos, sin una ronda de mensajes de elección. Del bully de la cátedra se conserva la idea de que gana el mayor y se anuncia con un `COORDINADOR`; cambia qué significa "mayor". Elegir por id podría poner de líder a un nodo que no tiene la última operación confirmada. Elegir por log no, porque una operación confirmada está en dos de los tres nodos y uno de los dos sobrevive.
- *Qué pasa con las compras.* El líder nuevo retoma las que estaban a medias. Los clientes que estaban comprando reciben un corte o un `NO_LIDER` con la dirección nueva, y reintentan.
- *Cuánto tarda.* El failover medido está en la sección siguiente.

**Dos nodos se creen líderes.** Puede pasar un instante, porque un timeout no distingue un nodo caído de uno lento. Así lo plantea la clase de ambientes distribuidos: sin demoras acotadas no hay detector de fallas perfecto. El diseño no intenta evitarlo, sino que impide que los dos escriban.
- *Las épocas.* Cada liderazgo tiene una época que codifica la ronda y la posición del nodo, así que dos nodos nunca generan la misma. Cualquier época mayor que llegue por cualquier mensaje se adopta.
- *El quórum.* Para confirmar una escritura hacen falta dos nodos de tres, y dos pares de nodos siempre comparten uno. Ese nodo ya adoptó la época nueva y rechaza al líder viejo con `EPOCA_VIEJA`, y el líder viejo se baja solo con esa respuesta.

**Una réplica está lenta o colgada.** La primera versión mandaba cada escritura a las réplicas una después de la otra, y los latidos también.
- *Qué pasaba.* Con una réplica congelada, cada escritura esperaba el timeout de esa réplica, unos 959 ms medidos en la Mac. Peor: los latidos al otro nodo salían tarde, el otro nodo daba por caído al líder y armaba una elección falsa.
- *El arreglo.* Ahora cada réplica tiene su propio hilo emisor, con su cola, y su propio hilo de latidos. El escritor sigue con la primera confirmación que llegue. Con la misma réplica congelada, una escritura tarda menos de 1 ms (el máximo de 20 escrituras fue 1 ms) y el líder no cambia.

**Una escritura queda sin confirmar.** Este error apareció probando con nodos congelados y es el más sutil que encontramos.
- *La situación.* Si ninguna réplica confirmaba a tiempo, el líder respondía `SIN_QUORUM`, no aplicaba la entrada y usaba su número de secuencia para la operación siguiente. Pero una réplica podía haberla recibido y aplicado aunque su respuesta no llegara, por ejemplo si estaba congelada justo en ese momento.
- *La consecuencia.* Esa réplica quedaba con una operación distinta en esa posición del log, para siempre, y seguía aceptando las siguientes encima de un estado distinto. Es la incertidumbre del participante del commit en dos fases que ya dijo "listo" y no sabe si hubo commit.
- *El arreglo.* El líder guarda la entrada sin confirmar, la reenvía igual en cada período y no decide ninguna escritura nueva hasta que alguna réplica la confirme. Una réplica que ya tiene esa misma operación en esa secuencia la confirma sin volver a aplicarla.
- *Para el cliente.* `SIN_QUORUM` pasa a significar "resultado incierto". No es un problema, porque `COMPRAR` es idempotente y una reserva huérfana vence sola.

**Una réplica despierta de una pausa larga.** Otro error encontrado con nodos congelados.
- *Qué pasaba.* Al despertar, el detector de caídas de la réplica juzgaba a los demás con latidos viejos que no había podido leer. Los daba a todos por caídos, se elegía a sí misma y asumía, aunque tuviera el log atrasado. En una corrida, una réplica con 1 entrada contra 20 se quedó con el liderazgo y el cluster dejó de poder escribir.
- *El primer arreglo.* Solo asume quien ve viva a una mayoría, y un nodo sin líder lo recupera con el primer latido de su época que lo nombre. Quedó incompleto: el test lo seguía encontrando una de cada siete veces, cuando la réplica leía primero el latido de la otra réplica y todavía no el del líder.
- *El arreglo final.* Un detector que estuvo detenido más que el umbral sabe que sus latidos son viejos porque no los pudo leer, no porque los demás hayan caído, y les da otro umbral de gracia antes de juzgarlos.

**El procesador de pagos o el mail no responden.** El flujo de compra reintenta tres veces y, si no hay respuesta, deja la compra en el estado en que está. El hilo que retoma la vuelve a intentar cada dos segundos hasta que el servicio vuelve.
- *Por qué no se vence.* Una compra en `COBRANDO` no se vence ni se puede cancelar, porque el cobro puede estar en curso y liberar los asientos dejaría un cobro sin entrada. En una primera versión `CANCELAR` sí se aceptaba en `COBRANDO`: lo encontramos revisando el código contra la consigna y se corrigió.
- *Las conexiones.* Al principio se abría una conexión nueva para cada pedido a pagos y a mail. Bajo carga, los sockets cerrados se acumulaban hasta agotar los puertos locales. Ahora se reusan (detalle en la sección siguiente).

**Se reinicia todo el cluster.** Cada nodo anota en disco cada entrada que aplica, una línea de texto por entrada, y al arrancar la vuelve a aplicar antes de empezar a latir. Así su primer latido ya dice hasta dónde llegó. Se anota al aplicar y no antes de replicar, para que una entrada que nunca se aplicó no aparezca al reiniciar. El líder que sale elegido retoma las compras que quedaron a medias.

**Una réplica vuelve atrasada.** Por los latidos, el líder sabe quién está atrasado y cuánto, y le manda lo que le falta. Mientras no se ponga al día, esa réplica no cuenta para el quórum.

## Qué se midió para decidir

Las mediciones son de Linux, en un contenedor con 6 núcleos fijos y Rust 1.100 en release, sobre `main` en el commit `c053556`. Cada punto se repitió tres veces y se muestra la mediana. Los crudos y los comandos están en `mediciones/`.

**Puesta al día de una réplica con 4.000 entradas de atraso, de a una o en lotes.**

| Estrategia | Bytes | Bytes por entrada | Tiempo |
| --- | --- | --- | --- |
| De a una | 220.386 | 55,1 | 385 ms |
| Lotes de 10 | 163.382 | 40,8 | 229 ms |
| Lotes de 100 | 158.121 | 39,5 | 204 ms |
| Lotes de 1000 | 157.558 | 39,4 | 202 ms |

Los lotes bajan los bytes un 28 % y el tiempo un 47 %, porque mandan menos encabezados y hacen menos idas y vueltas. Lotes de 100 todavía mejoran sobre lotes de 10, pero de ahí en adelante el tamaño ya no cambia nada, así que quedó `lote:100`. Cuesta código: de a una son 15 líneas en el líder, y en lotes son 18 en el líder, 30 en la réplica y un mensaje nuevo en el protocolo.

**Atención de clientes con el cluster completo.** Complementa la medición de Juan Ignacio, que es de un nodo solo con conexiones ociosas. Acá cada cliente mantiene una conexión y hace 100 pedidos seguidos.

| Estrategia | Clientes | Pedidos/s | p50 | p99,9 | Memoria | CPU |
| --- | --- | --- | --- | --- | --- | --- |
| Hilo por conexión | 100 | 234.779 | 0,28 ms | 2,1 ms | 4,2 MB | 0,12 s |
| Hilo por conexión | 1.000 | 76.016 | 0,29 ms | 43,7 ms | 6,8 MB | 0,95 s |
| Pool de 8 | 100 | 219.148 | 0,02 ms | 28,4 ms | 2,2 MB | 0,11 s |
| Pool de 8 | 1.000 | 337.002 | 0,02 ms | 196,3 ms | 2,4 MB | 0,84 s |
| Pool de 64 | 100 | 225.611 | 0,22 ms | 13,7 ms | 3,7 MB | 0,13 s |
| Pool de 64 | 1.000 | 85.499 | 0,15 ms | 138,7 ms | 5,7 MB | 0,90 s |
| Async | 100 | 204.045 | 0,34 ms | 4,1 ms | 3,2 MB | 0,09 s |
| Async | 1.000 | 73.473 | 0,88 ms | 27,4 ms | 8,0 MB | 0,71 s |

Con 1.000 clientes, los pools mandan la cola de latencia a 139 y 196 ms, porque las conexiones esperan en la cola a que otras terminen. Hilo por conexión queda en 44 ms y async en 27 ms, a cambio de una mediana algo más alta en async. La memoria y la CPU son parecidas en las cuatro. Con conexiones que quedan abiertas el pool directamente no sirve: en la medición de conexiones ociosas, el de 8 hilos respondió al 0,3 % de 10.000 clientes. El throughput es ruidoso porque el generador comparte los núcleos con el nodo, así que la lectura se apoya en la cola. En código, hilo por conexión son unas 12 líneas, el pool 27 y async unas 55.

**Failover, con 20 clientes comprando.**

| Latido | Umbral | Failover | Pedidos fallados |
| --- | --- | --- | --- |
| 300 ms | 900 ms | 629 ms | 0 de 350 |
| 100 ms | 300 ms | 310 ms | 0 de 350 |

El failover cae entre el umbral menos un período y el umbral: la elección en sí no agrega tiempo medible. Bajar el latido lo acelera, a cambio de más tráfico y de más riesgo de detectar caídas que no ocurrieron.

**Conexiones a pagos y mail, una por pedido o reusadas, con 16 clientes comprando sin pausa durante 6 s.**

| Versión | Compras/s | Sockets en TIME_WAIT hacia los mocks |
| --- | --- | --- |
| Una conexión por pedido | 2.571 | unos 20.000 |
| Conexiones reusadas | 2.576 | 0 |

En Linux no cambia cuántas compras se confirman en 6 segundos, pero con una conexión por pedido se acumulan unos 3.300 sockets cerrados por segundo, y con carga sostenida se agotan los puertos locales. En la Mac, que tiene menos puertos disponibles, pasó a los pocos segundos y las compras quedaban a medias.

El cliente actual reusa hasta 32 conexiones. Toma el candado solo para sacar o devolver una, nunca mientras espera al servicio. Si una conexión reusada falla, reintenta una vez con una nueva, y eso es seguro porque los servicios son idempotentes.

## Por qué no hay deadlocks ni carreras

**Entre nodos.** No hay candados distribuidos, así que no puede haber deadlock: escribe un solo nodo y los demás aplican en orden.

**Dentro de un nodo.** Hay un candado sobre el estado y uno por cada conexión a otro nodo. Ningún hilo pide un candado teniendo otro tomado: copia lo que necesita del estado, lo suelta y recién después habla por la red. Eso rompe la retención y espera, una de las cuatro condiciones de Coffman, y sin ella no hay espera circular. Las esperas por canales tampoco cierran ciclos: una conexión espera al escritor sin retener nada, y una réplica nunca espera al líder. Además, toda espera de red tiene timeout.

**Carreras de lógica.** Rust no deja compartir datos entre hilos sin sincronizar, pero eso no evita las carreras de lógica, como chequear en un momento y actuar en otro. Acá el chequeo y la acción ocurren siempre dentro de la misma decisión del escritor. Por eso dos clientes no se llevan el mismo asiento, un `COMPRAR` no se cruza con el vencimiento de su reserva y dos molinetes no aceptan la misma entrada.

## Cómo se verificó

**Tests unitarios.** Cubren la lógica sin red: el estado del cluster (caídas, sucesión, épocas, reenvíos), cada transición de la compra con sus rechazos, el protocolo y el log en disco.

**Tests de integración con tres nodos como procesos reales.**
- *Failover:* mata al líder con clientes comprando.
- *Escritura sin confirmar:* reproduce el caso.
- *Seis escenarios de concurrencia y fallas,* en `nodo/tests/escenarios_cluster.rs`:
  - muchos clientes por los mismos asientos;
  - pagos y mail fallando mientras cae el líder;
  - cancelar durante el cobro;
  - comprar justo al vencer;
  - la réplica que despierta, seis veces seguidas;
  - el reinicio total con compras pendientes.

  Al final de cada uno se lee el log en disco de los tres nodos, sin usar el código del nodo, y se verifica que son iguales, que ningún asiento tiene dos dueños, que todo cobro aprobado terminó en entrada y que ninguna entrada salió sin cobro.

**El arnés de `mediciones/escenarios/`.** Corre esos escenarios y otros más contra los binarios reales, con los mocks de pagos y mail. Sobre `main` pasan los diez:
- contención;
- validación concurrente, con 30 molinetes y la misma entrada: una sola aceptada;
- réplica lenta;
- líder congelado;
- réplica que despierta;
- escritura sin confirmar;
- vencimiento contra compra;
- cancelación contra compra;
- reinicio total;
- compras con fallas mientras cae el líder.

**Que los tests detecten lo que dicen.** Cada test que agregamos por un error se corrió contra el código anterior a su arreglo. El de la réplica que despierta falla con ese código, el de cancelar falla con el commit anterior a su arreglo, y el de la escritura sin confirmar falla siempre.

**Para verlo en vivo.** `scripts/demo.sh` recorre los casos principales con pausas. Con `CONSERVAR=1 cargo test -p nodo --test escenarios_cluster` quedan los logs de cada nodo para mirarlos.

## Lo que queda afuera

**Tamaño del cluster.** El quórum de una réplica es mayoría solo con tres nodos. Con más nodos habría que pedir tantas confirmaciones como haga falta para formar mayoría.

**Doble caída.** Si caen el líder y una réplica que tenía una escritura incierta, y vuelve primero un nodo que no la tiene, los logs pueden quedar distintos. Resolverlo exige que una réplica pueda truncar su log cuando no coincide con el del líder, como hace Raft, y quedó afuera por tiempo.

**Lecturas en una partición.** Un líder aislado responde lecturas con su estado hasta enterarse de que lo reemplazaron, así que esas lecturas pueden estar desactualizadas.

**Compactación y durabilidad.** El log no se compacta. La escritura en disco no hace `sync`: resiste la caída del proceso, no un corte de energía.
