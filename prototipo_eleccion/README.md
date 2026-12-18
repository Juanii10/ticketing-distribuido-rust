# Prototipo: elección de líder, Bully adaptado contra Ring adaptado

Prototipo para decidir con mediciones qué algoritmo de elección usa el cluster. Compara los dos de la clase 9, cada uno con los cambios mínimos para que sirva en un cluster que replica un log.

## Qué cambia respecto de la clase

Los dos algoritmos de la clase eligen un coordinador por número de proceso. Acá el coordinador nuevo tiene que tener todas las entradas confirmadas del log, y eso obliga a tres cambios en cada uno.

**Bully adaptado** (`src/nodo_bully.rs`)
1. Gana el de log más completo, no el de mayor id. La prioridad es (época de la última entrada, secuencia de la última entrada, id).
2. Para ganar hace falta la aceptación explícita de una mayoría. En la clase, si nadie responde, P gana; acá el que tiene menos prioridad contesta `ACEPTO` y el silencio no cuenta.
3. Cada `ELECTION` lleva una época nueva, que el nodo adopta al aceptar.

Mensajes: `ELECTION`, `OK`, `COORDINATOR` (los de la clase), `ACEPTO` y `EPOCA_VIEJA`.

**Ring adaptado** (`src/nodo_anillo.rs`)
1. La lista de `ELECTION` lleva la prioridad de cada nodo, y el coordinador es el de mayor prioridad de la lista.
2. La elección solo vale si la lista reúne a una mayoría.
3. Cada `ELECTION` lleva una época nueva, que el nodo adopta al firmar la lista.

Mensajes: `ELECTION` y `COORDINATOR`, los de la clase. El anillo es el orden de los ids, salteando a los nodos que no responden.

En los dos, el mensaje de elección nombra al coordinador que dejó de responder, para que nadie lo espere.

## Cómo está hecho

Cada algoritmo es una máquina de estados sin entrada ni salida: recibe un evento (llega un mensaje, suena una alarma, nota que el coordinador no responde) y devuelve acciones. Es el modelo de la clase 11: para cada estado y cada evento, una acción.

Un simulador con tiempo virtual (`src/simulador.rs`) hace de red, de reloj y de detector de caídas. No usa hilos ni sockets: cada corrida se repite igual con la misma semilla, y los dos algoritmos corren exactamente los mismos casos.

Parámetros: latencia de 0,5 a 1,5 ms por mensaje; 300 ms de silencio para dar por perdido un pedido; los nodos notan la caída del coordinador dentro de una ventana de 300 ms (un período de latido). El tiempo se mide desde que el primer nodo nota la caída.

## Cómo correrlo

Desde la raíz del repositorio:

```bash
cargo test --release -p prototipo_eleccion
```

```bash
cargo run --release -p prototipo_eleccion
```

```bash
cargo run --release -p prototipo_eleccion -- traza bully atrasado 5 1
```

El segundo escribe `resultados/resumen.md` y `resultados/resumen.csv`. El tercero imprime una elección paso a paso: algoritmo, escenario, cantidad de nodos y semilla. Escenarios: `escalonada`, `simultanea`, `atrasado`, `uno-mas`, `uno-mas-visible`, `maximo`, `en-el-medio`.

## Qué se verifica

En cada corrida: que termine con un solo coordinador vivo, que todos los nodos vivos lo reconozcan, que tenga todo lo confirmado, que no haya dos coordinadores en una misma época y que ningún mensaje quede circulando sin fin. Corrida del 5/12/2026: 74.000 elecciones, ninguna incorrecta.

La simulación encontró un defecto en el Ring: si el nodo que inició la elección se cae después de poner a circular el `COORDINATOR`, nadie lo saca del anillo y gira para siempre (unos 120.000 mensajes en la simulación, en el 1 % de las corridas del escenario `en-el-medio`). En la clase es el iniciador quien lo elimina al terminar la vuelta. Se agregó una regla: el nodo que ya lo procesó lo descarta. El test `anillo_siempre_termina...` falla sin esa regla.

## Resultados (mediana de 1.000 corridas por casilla)

Caso común: cae el coordinador y los demás lo notan en momentos distintos.

| Nodos | Bully: mensajes | Anillo: mensajes | Bully: ms hasta tener coordinador | Anillo: ms |
|---|---|---|---|---|
| 3 | 3 | 4 | 2,5 | 2,4 |
| 5 | 15 | 8 | 3,1 | 5,4 |
| 7 | 45 | 12 | 3,4 | 8,5 |
| 9 | 77 | 16 | 3,5 | 11,7 |
| 15 | 195 | 28 | 3,8 | 19,8 |
| 31 | 1.015 | 70 | 4,6 | 40,4 |

Peor caso de mensajes: inicia la elección el nodo de log más atrasado.

| Nodos | Bully: mensajes (máximo) | Anillo: mensajes |
|---|---|---|
| 5 | 33 (45) | 8 |
| 9 | 189 (385) | 16 |
| 31 | 4.495 (8.671) | 60 |

Con otros nodos caídos que no avisan (hay que esperar los 300 ms de silencio):

| Caso | Nodos | Bully: ms (p99) | Anillo: ms (p99) |
|---|---|---|---|
| Un nodo más caído | 5 | 301 (302) | 304 (582) |
| Un nodo más caído | 9 | 301 (303) | 311 (575) |
| Todos los caídos que se toleran | 7 | 301 (302) | 604 (848) |
| Todos los caídos que se toleran | 31 | 301 (304) | 1.377 (2.457) |
| Cae otro nodo en medio de la elección | 5 | 3,5 (620) | 6,9 (1.256) |
| Cae otro nodo en medio de la elección | 31 | 4,7 (392) | 44,7 (9.241) |

Otros datos:
- Bytes por elección con 5 nodos: 258 Bully, 268 Anillo. Los mensajes del anillo son menos pero más grandes, porque llevan la lista. Con 31 nodos: 21.842 contra 8.912.
- Mensaje más grande: 26 bytes en Bully para cualquier N; en el anillo crece con N (50 bytes con 5 nodos, 312 con 31).
- Código de cada algoritmo, sin comentarios ni líneas en blanco: 360 líneas Bully (5 tipos de mensaje, 4 roles, 2 alarmas), 373 líneas Anillo (2 tipos de mensaje, 4 roles, 2 alarmas).

## Cómo leerlos

Bully tarda casi lo mismo con 3 nodos que con 31, y un nodo caído le cuesta una sola espera de 300 ms porque pregunta a todos a la vez. A cambio, la cantidad de mensajes crece con el cuadrado de N: cada nodo con más prioridad que el que arrancó hace su propia elección, y el de mayor prioridad tiene que volver a postularse cada vez que otro lo pasa en época.

El anillo usa una cantidad de mensajes proporcional a N, pero el tiempo también es proporcional a N porque el mensaje va de a un salto, y cada nodo caído en el camino suma otra espera de 300 ms. Sus esperas de recuperación tienen que crecer con N, y por eso cuando algo falla en medio de la elección tarda mucho más en reponerse.

Con 3 nodos no hay diferencia. Con 5, el anillo manda la mitad de los mensajes (8 contra 15) y tarda unos 2 ms más; con fallas, Bully se repone en la mitad del tiempo.

## Límites de la medición

Es una simulación: los tiempos son virtuales y dependen de la latencia y de las esperas elegidas, no de una red real. El uso de CPU y de memoria de cada nodo es despreciable en los dos y no se midió de forma representativa; el CSV trae el tiempo de procesador de simular cada elección completa (15 µs Bully y 9 µs Anillo con 5 nodos), que sigue a la cantidad de mensajes. Con procesos reales se mide el tiempo que tarda el cluster en tener líder nuevo, con `mediciones/cluster/medir_failover.sh`.
