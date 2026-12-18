# Informe – Juan Ignacio Darsaut

Resumen de mi parte de Better Call Mutex: qué construí, qué decisiones evalué con prototipos y métricas, qué elegimos y por qué. El detalle paso a paso, con cada archivo y cada corrección, está en [`bitacora_juan_ignacio_darsaut.md`](bitacora_juan_ignacio_darsaut.md). Los resultados crudos están en `mediciones/` y los prompts en `PROMPTS.md`.

## 1. Alcance

- **Núcleo transaccional (mi parte original):** el inventario de asientos (`inventario`). Reservas todo o nada, sugerencia de asientos contiguos, candado global y candado por zona, vencimiento de reservas y traducción de errores a códigos del protocolo.
- **Periferia y medición:** analytics en vivo, reportes batch e impositivos, el actor por puerta como estrategia de validación de ingreso, `VALIDAR` y `ANALYTICS` dentro del nodo, y la atención de clientes asíncrona.
- **Integración con el nodo de Meli:** sus partes son la resiliencia, la replicación y la elección de líder.

## 2. Cómo funciona el sistema

Un cluster de 3 nodos con un líder. Toda escritura (reservar, comprar, cancelar, validar una entrada) la atiende un **único hilo escritor** del líder: decide sobre el estado, replica la operación a los otros nodos y la aplica cuando hay mayoría (2 de 3). Cada decisión queda escrita en la operación (qué asientos, qué id, qué vencimiento, qué fecha), así todas las réplicas llegan al mismo estado aplicando el mismo log. Si se cae el líder, gana el nodo con el log más largo y retoma las compras pendientes. Que el pago y el mail sean idempotentes evita cobrar o enviar dos veces.

- **Compra:** `RESERVAR` → `COMPRAR` → cobro (`COBRANDO`, `COBRADA`) → envío del mail → `CONFIRMAR`. Cada paso queda en el log antes de la llamada externa que lo sigue.
- **Ingreso:** `VALIDAR <reserva-zona-fila-numero>` pasa por el log, así una entrada usada no vuelve a entrar aunque cambie el líder.
- **Analytics:** `ANALYTICS <evento>` → `OK entradas=<n> ingresos=<centavos> ingresados=<n>`, desde contadores que son parte del estado replicado.
- **Reportes impositivos:** el proceso `reporte_log` lee el log en disco. `diario` lista las ventas concretadas de un día; `mensual` totaliza los cobros del mes por estado final (aprobado, aprobado sin entregar, rechazado, pendiente).

## 3. Decisiones evaluadas

Cada decisión se comparó con al menos dos prototipos y la misma carga, en `--release` sobre una máquina de 12 núcleos (Windows). La complejidad del código se comparó por líneas, primitivas de sincronización y argumento contra el deadlock.

### 3.1 Consistencia de las reservas: candado global frente a candado por zona

Operaciones por segundo del candado por zona dividido las del global (por encima de 1 gana el candado por zona). Mejor de 3.

| Hilos | Operaciones cortas, cada hilo en su zona | Todos en la misma zona | Con una operación larga (`libres()`) |
| --- | --- | --- | --- |
| 1 | 0,46x | 0,46x | 0,89x |
| 8 | 1,09x | 0,74x | **5,62x** |

- Con una sección crítica larga, el global **empeora** al sumar hilos (de 666 mil a 429 mil op/s) y el candado por zona llega a 2,41 millones. Con secciones cortas, el candado por zona paga más trabajo por operación y no gana.
- **Complejidad:** el candado por zona necesita tomar los candados siempre en el mismo orden (zonas de menor a mayor y después el registro de reservas) para que no haya espera circular. El test de deadlock con el orden incorrecto falló 3 de 3 veces.
- **Versión final:** el nodo usa un **único hilo escritor sobre un log replicado**. Como las escrituras se aplican de a una, dos clientes nunca compiten por el mismo asiento dentro del nodo y no hace falta un candado por zona. Los dos inventarios quedan como prototipos medidos.

### 3.2 Atención de sockets: hilo por conexión, pool fijo y async (Tokio)

Un nodo, N conexiones abiertas a la vez y 5 `PING` por conexión. Memoria y hilos son los del proceso del nodo.

| Estrategia | Conexiones | Respondió | Memoria extra | Hilos | CPU | p50 | p99 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Hilo por conexión | 10.000 | 100 % | 275 MiB | 10.011 | 11,0 s | 3,0 ms | 14,6 ms |
| Pool de 8 hilos | 10.000 | 0,3 % | 5 MiB | 19 | 2,4 s | – | – |
| Async (Tokio) | 10.000 | 100 % | 97 MiB | 16 | 9,2 s | 3,4 ms | 27,0 ms |

- `async` usa unas 3 veces menos memoria y no crece en hilos, pero **no responde más rápido**: con pedidos que casi no hacen trabajo, pasar por el runtime cuesta más que despertar a un hilo propio.
- El pool fijo no sirve para este protocolo: las primeras 8 conexiones ocupan los 8 hilos mientras sigan abiertas.
- **Versión final:** las tres opciones quedan en el nodo detrás de `--atencion`. Para muchas conexiones ociosas (molinetes, apps) conviene `async`; hasta algunos miles, hilo por conexión es lo más simple.

### 3.3 Validación de ingreso: lock global, mapa particionado y actor por puerta

Generador de carga del proyecto (`generador_carga`), 32 hilos, por TCP. Promedio de 3 corridas; en las 9, ninguna entrada se aceptó dos veces.

| Estrategia | Validaciones/s | p50 | p99,9 | Líneas | Sincronización |
| --- | --- | --- | --- | --- | --- |
| Lock global | 191.794 | 54 µs | 14,1 ms | 36 | 1 `Mutex` |
| Mapa particionado | 194.693 | 51 µs | 9,8 ms | 54 | 16 `Mutex` |
| Actor por puerta | 159.522 | 161 µs | **1,1 ms** | 101 | 16 hilos y canales, sin `Mutex` |

- Sin red, el particionado escala y el global se hunde (de 32,6 a 6,8 millones por segundo con 8 hilos). Con red, la red tapa la diferencia y empatan.
- El actor rinde un 18 % menos, pero tiene la cola de latencia más corta y estable.
- **Versión final:** en el sistema, `VALIDAR` pasa por el log replicado del nodo. Es más lento que validar en memoria, pero es la única opción en la que una entrada usada sobrevive a la caída del líder, que es lo que exige el enunciado. Los tres almacenes quedan como prototipos medidos.

### 3.4 Analytics en vivo: contadores atómicos frente a consulta bajo demanda

| | Registros/s con un lector cada 1 ms | Consulta con 1.000 ventas | Consulta con 1.000.000 de ventas |
| --- | --- | --- | --- |
| Contadores atómicos (`AtomicU64`) | 17,6 M | 50 ns | 25 ns |
| Consulta bajo demanda (`Mutex<Vec>`) | 2,1 M | 5,8 µs | 2,8 ms |

- Los contadores cuestan lo mismo con cualquier historial y no frenan a los que venden. La consulta bajo demanda es exacta, pero su costo crece con las ventas y frena a los escritores.
- **Versión final:** contadores dentro del estado replicado del nodo, actualizados al confirmar cada compra y al validar cada entrada.

### 3.5 Reportes batch: hilo dentro del nodo frente a proceso aparte

4 hilos hacen 40.000 compras mientras el reporte corre en bucle.

| Alternativa | Compras terminan en | p99,9 | Un reporte tarda |
| --- | --- | --- | --- |
| Sin reporte | 261 ms | 91 µs | – |
| Hilo, todo de una vez | 579 ms | 121 µs | 72 ms |
| Hilo, por lotes | 592 ms | 426 µs | 48 ms |
| Proceso aparte | 251 ms | 86 µs | 263 ms |

- El hilo comparte el `Mutex` del nodo y hace las compras unas 2,2 veces más lentas. El proceso aparte no comparte nada y no se nota. Que cada reporte tarde más no importa para un reporte diario o mensual.
- **Versión final:** proceso aparte (`reporte_log`), programable con `cron`.

### 3.6 Qué métricas no se midieron

No medimos memoria ni CPU en validación, analytics y reportes: solo tiempos y complejidad. Tampoco la latencia que agrega pasar `VALIDAR` por el log. La atención de sockets sí tiene las cuatro métricas.

## 4. Por qué no hay deadlocks ni carreras

- **Candado por zona:** todos los hilos toman los candados en el mismo orden, así que no puede haber espera circular. El orden en que se sueltan no importa.
- **Nodo:** un solo hilo escribe. El candado del estado se suelta durante la replicación y nunca se toma otro candado con él tomado.
- **Actores:** un actor nunca espera a otro y quien le pide algo espera solo su propia respuesta, así que no hay ciclo.
- **Analytics:** los contadores son atómicos y no usan candado. Contrapartida: `entradas` e `ingresos` se leen por separado y una consulta puede ver una venta a medias.
- **Inanición, no deadlock:** en Windows, un lector que retoma el `Mutex` sin pausa dejó sin turno a los escritores y la medición tardó 5 minutos. El `Mutex` no garantiza orden de llegada.

## 5. Errores encontrados y correcciones

- **Test de deadlock débil:** pasaba aunque el orden de los candados estuviera mal. Se agregó un `Barrier` y 20.000 vueltas.
- **`entradas_desde` copiaba el log entero** en cada llamada (código del nodo). Lo encontró el benchmark de reportes y se corrigió.
- **Test del cluster inestable:** fallaba 2 de cada 10 veces porque miraba el estado de un instante en lugar de esperar a que se estabilizara. Después del arreglo pasó 10 de 10.
- **Benchmark de conexiones engañoso:** a 10.000 conexiones parecía que `async` y el pool abrían menos conexiones. Era el cliente quedándose sin puertos (error 10048 de Windows). La primera explicación (`TIME_WAIT`) fue incorrecta. Se resolvió esperando entre corridas.
- **Revisión contra el enunciado:** faltaban el estado de ingreso en analytics, los reportes diario y mensual por estado del pago, y un tipo de dato por archivo. Se completaron.

Para comprobar que los tests detectan errores, se rompió el código a propósito en varios puntos: el chequeo de asiento ocupado, el de entrada ya usada, el plazo de vencimiento y el monto en analytics. Los tests fallaron.

## 6. Cómo reproducir

```
cargo test --workspace
cargo run --release -p inventario --example benchmark_candados
cargo run --release -p analytics --example benchmark_analytics
cargo build --release -p reportes && cargo run --release -p reportes --example benchmark_reportes
cargo run --release -p validacion_ingreso --example benchmark_almacenes
cargo build --release -p nodo && cargo run --release -p carga_nodo --example benchmark_conexiones
cargo run --release -p reportes --bin reporte_log -- diario <log del nodo> 2026-11-23
cargo run --release -p reportes --bin reporte_log -- mensual <log del nodo> 2026-11
```

## 7. Limitaciones

- El cliente de carga y el sistema corren en la misma máquina y comparten CPU.
- Pocas corridas por medición (1 a 3): sirven para diferencias grandes, no para diferencias chicas.
- `async` se midió solo con `PING` sobre conexiones ociosas, no con compras reales ni con el cluster completo.
- El cambio de formato del log del paso 18 (fecha en `COBRANDO` y `CONFIRMAR`) hace que un log en disco anterior no se pueda volver a leer.
