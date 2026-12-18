# Mediciones

La consigna pide decidir cada alternativa de arquitectura con prototipos y una evaluación con métricas de memoria, CPU, tiempos de respuesta y complejidad del código. Esta carpeta tiene tres tandas de mediciones, hechas en momentos y máquinas distintos. La tanda principal es la de `linux/`: todas las comparaciones en una misma máquina, sobre la versión que se entrega, con los crudos y los comandos para reproducirlas. El análisis de cada decisión está en los informes de `docs/`.

## Condiciones

- **Máquina.** Linux 6.10 sobre un Apple M4, en un contenedor Docker con 6 núcleos fijos (los mismos que la VM del grupo) y 8 GB. Rust 1.100 en release.
- **Código.** `main` en el commit `c053556`.
- **Repeticiones.** Tres por punto en el cluster, la validación y la carga de compras; las tablas muestran la mediana. Los benchmarks corren con sus propias repeticiones internas.
- **Ruido.** Los generadores y los procesos medidos comparten los 6 núcleos, así que con mucha carga el throughput es ruidoso. Donde pasa, la lectura se apoya en la cola de latencia, en lo que respondió y en el uso de recursos, no en el throughput.

Las tablas del cluster (atención, puesta al día y failover) son de esa versión del nodo. Después cambió el protocolo: una escritura se confirma con la mayoría y espera al disco, la elección mira el log y el nodo corre sobre tareas con un actor. Los scripts de `cluster/` ya corren contra el nodo nuevo, pero esas mediciones todavía no se repitieron. `medir_atencion.sh` ahora mide la única forma de atención que quedó, y `medir_sincronizacion.sh` toma el tiempo desde afuera del nodo, sin los bytes.

## Cómo reproducir

Todo junto, en un contenedor como el de estas corridas, desde la raíz del repositorio:

```
docker run --rm --cpuset-cpus 0-5 --memory 8g --ulimit nofile=65536:65536 \
  -v "$PWD":/repo -v "$PWD/mediciones/linux":/salida rust:1-bookworm bash /repo/mediciones/correr_todo.sh
```

Cada parte por separado, con `cargo build --release --workspace --examples` hecho:

| Qué | Comando | Crudos |
|---|---|---|
| Atención de clientes | `PEDIDOS=100 mediciones/cluster/medir_atencion.sh` | `linux/cluster/atencion_*.txt` |
| Puesta al día de réplicas | `mediciones/cluster/medir_sincronizacion.sh` | `linux/cluster/sincronizacion_*.txt` |
| Failover | `mediciones/cluster/medir_failover.sh` | `linux/cluster/failover_*.txt` |
| Muchas conexiones abiertas | `cargo run --release -p carga_nodo --example benchmark_conexiones` | `linux/benchmarks/benchmark_conexiones.txt` |
| Compras de punta a punta | `python3 mediciones/escenarios/escenarios.py target/release <eventos> carga` | `linux/carga/` |
| Escenarios de consistencia | `python3 mediciones/escenarios/escenarios.py target/release <eventos> contencion validar ...` | `linux/escenarios.txt` |
| Validación con el servidor | `validacion_ingreso --estrategia E` y `generador_carga --hilos 32 --entradas 1000 --rondas 20` | `linux/validacion/` |
| Validación sin red | `cargo run --release -p validacion_ingreso --example benchmark_almacenes` | `linux/benchmarks/benchmark_almacenes.txt` |
| Inventario | `cargo run --release -p inventario --example benchmark_candados` | `linux/benchmarks/benchmark_candados.txt` |
| Analytics | `cargo run --release -p analytics --example benchmark_analytics` | `linux/benchmarks/benchmark_analytics.txt` |
| Reportes | `cargo run --release -p reportes --example benchmark_reportes` | `linux/benchmarks/benchmark_reportes.txt` |

Los scripts del cluster leen la memoria del proceso con `ps` y la CPU desde `/proc/<pid>/stat`, porque en Linux `ps` tiene resolución de un segundo. Dejan la configuración y los logs de la corrida en `/tmp/mediciones-cluster`, y con `PUERTO_BASE` se cambian los puertos si los de siempre están ocupados. `medianas.py` calcula las tablas a partir de los crudos.

## Resultados en Linux

### Atención de clientes en el nodo

**Carga sostenida.** Se mide con `medir_atencion.sh`, sobre el cluster de tres nodos: cada cliente mantiene una conexión y hace 100 pedidos `EVENTOS` seguidos.

| Estrategia | Clientes | Pedidos/s | p50 | p99 | p99,9 | Memoria | CPU |
| --- | --- | --- | --- | --- | --- | --- | --- |
| hilo | 100 | 234.779 | 0,28 ms | 0,73 ms | 2,1 ms | 4,2 MB | 0,12 s |
| hilo | 1.000 | 76.016 | 0,29 ms | 1,65 ms | 43,7 ms | 6,8 MB | 0,95 s |
| pool:8 | 100 | 219.148 | 0,02 ms | 0,21 ms | 28,4 ms | 2,2 MB | 0,11 s |
| pool:8 | 1.000 | 337.002 | 0,02 ms | 1,17 ms | 196,3 ms | 2,4 MB | 0,84 s |
| pool:64 | 100 | 225.611 | 0,22 ms | 0,58 ms | 13,7 ms | 3,7 MB | 0,13 s |
| pool:64 | 1.000 | 85.499 | 0,15 ms | 1,25 ms | 138,7 ms | 5,7 MB | 0,90 s |
| async | 100 | 204.045 | 0,34 ms | 2,11 ms | 4,1 ms | 3,2 MB | 0,09 s |
| async | 1.000 | 73.473 | 0,88 ms | 5,71 ms | 27,4 ms | 8,0 MB | 0,71 s |

**Muchas conexiones abiertas a la vez.** Se mide con `benchmark_conexiones`, contra un nodo solo: se abren N conexiones y se manda un `PING` por cada una.

| Estrategia | Conexiones | Respondieron | Memoria agregada | Hilos | CPU | p99 |
| --- | --- | --- | --- | --- | --- | --- |
| hilo | 1.000 | 100 % | 11,6 MiB | 873 | 0,3 s | 0,33 ms |
| pool:8 | 1.000 | 3,1 % | 0 | 15 | 0,1 s | 2.313 ms |
| async | 1.000 | 100 % | 7,9 MiB | 13 | 0,4 s | 0,33 ms |
| hilo | 10.000 | 99,4 % | 106,6 MiB | 8.031 | 2,8 s | 1,05 ms |
| pool:8 | 10.000 | 0,3 % | 0,1 MiB | 15 | 0,1 s | 2.729 ms |
| async | 10.000 | 100 % | 87,2 MiB | 13 | 1,7 s | 0,58 ms |

**Lectura.**
- **El pool no sirve para conexiones que quedan abiertas.** Los primeros clientes toman todos los hilos y el resto espera en la cola. Bajo carga sostenida eso lleva la cola de latencia a 139 y 196 ms con 1.000 clientes, y con conexiones ociosas deja sin respuesta a casi todos.
- **Hilo por conexión y async empatan hasta mil clientes.** Async tiene la mediana más alta, pero la cola más corta.
- **Con diez mil conexiones, async usa 13 hilos contra 8.031.** Además, usa menos memoria y menos CPU, y respondió a todas.
- **El throughput con 1.000 clientes no sirve para comparar.** Es ruidoso porque el generador comparte los núcleos con el nodo.

### Puesta al día de una réplica atrasada

Se mide con `medir_sincronizacion.sh`. Los tiempos son para 4.000 entradas de atraso.

| Estrategia | Bytes | Bytes por entrada | Tiempo |
| --- | --- | --- | --- |
| uno | 220.386 | 55,1 | 385 ms |
| lote:10 | 163.382 | 40,8 | 229 ms |
| lote:100 | 158.121 | 39,5 | 204 ms |
| lote:1000 | 157.558 | 39,4 | 202 ms |

Los lotes bajan los bytes un 28 % y el tiempo un 47 %. Lotes de 100 todavía mejoran sobre lotes de 10; de ahí en adelante, el tamaño ya no cambia nada. Los atrasos de 40 y 400 entradas están en los crudos y dan la misma lectura.

### Failover

Se mide con `medir_failover.sh`, con 20 clientes comprando.

| Latido | Umbral | Failover | Pedidos fallados |
| --- | --- | --- | --- |
| 300 ms | 900 ms | 629 ms | 0 de 350 |
| 100 ms | 300 ms | 310 ms | 0 de 350 |

El failover cae entre el umbral menos un período y el umbral: la elección en sí no agrega tiempo medible.

### Compras de punta a punta

Se mide con `escenarios.py carga`: 16 clientes reservan y compran sin pausa durante 6 s, contra los mocks reales. Se compara la versión entregada con la misma versión usando el cliente de servicios externos anterior, que abría una conexión por pedido. Para eso se reemplazó `nodo/src/cliente_externo.rs` por el del commit `590badc`, el último antes de reusar conexiones.

| Cliente de pagos y mail | Compras confirmadas/s | Sockets en TIME_WAIT hacia los mocks |
| --- | --- | --- |
| Una conexión por pedido | 2.571 | unos 20.000 |
| Conexiones reusadas | 2.576 | 0 |

**Lectura.**
- **En 6 segundos el throughput es el mismo.** Linux tiene unos 28.000 puertos locales, así que en ese tiempo no llega a agotarlos.
- **La diferencia está en los sockets.** Con una conexión por pedido se acumulan unos 3.300 sockets cerrados por segundo, y una carga sostenida más larga agota los puertos. En macOS, que tiene menos, pasó a los pocos segundos.

### Escenarios de consistencia

`escenarios.py` corre diez escenarios contra los binarios reales y verifica, sobre los logs en disco y lo que registraron los mocks, cuatro cosas:
- que los tres nodos tienen el mismo log;
- que ningún asiento tiene dos dueños;
- que todo cobro aprobado terminó en entrada;
- que ninguna entrada salió sin cobro.

Los diez pasan:
- contención;
- validación concurrente: 30 molinetes con la misma entrada dan 1 aceptación;
- réplica lenta;
- líder congelado;
- réplica que despierta;
- escritura sin confirmar;
- vencimiento contra compra;
- cancelación contra compra;
- reinicio total;
- compras con fallas mientras cae el líder.

La salida está en `linux/escenarios.txt`.

### Validación de ingreso

**Con el servidor real:** 32 hilos de `generador_carga`, 1.000 entradas y 20 rondas.

| Estrategia | Validaciones/s | p50 | p99 | Aceptadas dos veces |
| --- | --- | --- | --- | --- |
| lock global | 324.466 | 78 µs | 250 µs | 0 |
| particionado | 306.875 | 76 µs | 250 µs | 0 |
| actor por puerta | 173.465 | 160 µs | 411 µs | 0 |

**Sin red:** `benchmark_almacenes`, en validaciones por segundo.

| Hilos | Lock global | Particionado | Actor por puerta |
| --- | --- | --- | --- |
| 1 | 85,1 M | 48,6 M | 36 mil |
| 8 | 21,4 M | 45,9 M | 207 mil |
| 32 | 17,7 M | 40,4 M | 412 mil |

Sin red, el particionado escala y el global se hunde por la contención sobre un solo candado. Con red, los dos empatan, porque el cuello de botella es el socket. El actor es el más lento en los dos casos porque cada validación pasa por un canal. Ninguna estrategia aceptó una entrada dos veces.

### Inventario: candado global o candado por zona

Se mide con `benchmark_candados`. Cada valor es el rendimiento del candado por zona dividido el del global.

| Escenario | 1 hilo | 2 | 4 | 8 |
| --- | --- | --- | --- | --- |
| Cada hilo en su zona | 0,47× | 0,62× | 1,40× | 1,36× |
| Todos en la misma zona | 0,49× | 0,73× | 0,85× | 0,82× |
| Cada hilo en su zona, contando libres | 0,95× | 1,53× | 2,43× | 1,76× |

El candado por zona gana solo con varios hilos en zonas distintas, y más cuando la sección crítica es larga. En el nodo no aplica, porque el inventario lo modifica un único hilo escritor.

### Analytics: contadores atómicos o consulta bajo demanda

Se mide con `benchmark_analytics`.

| | Contadores atómicos | Consulta bajo demanda |
| --- | --- | --- |
| Registro con 4 hilos y un lector cada 1 ms | 83,9 M/s | 54,9 M/s |
| Una consulta con 1.000 ventas | 6 ns | 266 ns |
| Una consulta con 1.000.000 de ventas | 6 ns | 332 µs |

Con contadores, la consulta cuesta lo mismo con cualquier volumen de ventas. Bajo demanda, crece con las ventas.

### Reportes: hilo en el nodo o proceso aparte

Se mide con `benchmark_reportes`: 4 hilos hacen 40.000 compras sobre un nodo con 100.000 ventas.

| Alternativa | p99 | p99,9 | Compras terminan en | Un reporte tarda |
| --- | --- | --- | --- | --- |
| Sin reporte | 30 µs | 75 µs | 66 ms | – |
| Hilo, todo de una vez | 36 µs | 111 µs | 147 ms | 12 ms |
| Hilo, por lotes | 106 µs | 330 µs | 121 ms | 12 ms |
| Proceso aparte | 31 µs | 80 µs | 55 ms | 54 ms |

El hilo dentro del nodo compite por el candado del estado: las compras tardan unas 2,2 veces más. El proceso aparte no se nota en las compras. Que cada reporte tarde más no importa para un reporte diario o mensual.

## Otras mediciones en esta carpeta

**Windows, 12 núcleos.** Los archivos `*_12n.txt` son las mediciones de validación, conexiones, analytics y reportes que Juan Ignacio corrió en Windows mientras desarrollaba. Son las que cita `docs/informe_juan_ignacio_darsaut.md`. Los benchmarks son los mismos que los de `linux/benchmarks/`, en otra máquina. Los números absolutos cambian y algunas diferencias tienen otro tamaño. Por ejemplo, en Windows la consulta bajo demanda frenaba mucho más el registro de ventas. Pero la alternativa que conviene es la misma en todos los casos.

**VM Ubuntu, 6 núcleos.** Los archivos `validacion_<estrategia>_32h_c<n>.txt` sin sufijo son la primera medición del validador, con dos estrategias:

```
validacion_ingreso --estrategia <global|particionado> --entradas 1000 --particiones 16
generador_carga --hilos 32 --entradas 1000 --rondas 20
```

Cada estrategia se corrió 3 veces, con un servidor nuevo en cada corrida, y en las 6 corridas ninguna entrada se aceptó dos veces.
