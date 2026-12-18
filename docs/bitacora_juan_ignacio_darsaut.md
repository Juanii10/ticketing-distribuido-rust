# Bitácora técnica – Juan Ignacio Darsaut

Nov 18, 2026 · @Juan Ignacio Darsaut

Registro paso a paso del inventario de asientos de Better Call Mutex: qué hicimos en cada paso, qué archivos tocamos, qué hace cada archivo y cada parte, y por qué está hecho así. Se actualiza con cada paso nuevo.

## Recorrido completo: de la compra al ingreso

Esta sección cuenta el sistema terminado de punta a punta, siguiendo una entrada desde que alguien la reserva hasta que entra al estadio. Sirve como mapa: en cada etapa dice qué parte del código actúa, qué mecanismo de concurrencia usa y en qué paso de esta bitácora se construyó o se midió.

### Las piezas

| Pieza | Qué es | Dónde |
| --- | --- | --- |
| Cluster de 3 nodos | Cada nodo es un proceso con varios hilos: atiende clientes, habla con los otros nodos, late, detecta caídas y sincroniza réplicas. Uno es el líder | Crate `nodo` (Meli), pasos 11 a 16 |
| Log replicado | Lista ordenada de operaciones (`RESERVAR`, `COBRANDO`, `COBRADA`, `CONFIRMAR`, `LIBERAR`, `VALIDAR`). Todos los nodos aplican el mismo log en el mismo orden y llegan al mismo estado. Cada nodo lo guarda también en disco | `operacion.rs`, `estado_cluster.rs`, `log_disco.rs` |
| Estado replicado | Lo que resulta de aplicar el log: los eventos con sus asientos, las reservas, las entradas usadas y las ventas por evento | `estado_replicado.rs`, que usa el `Evento` del paso 3 |
| Hilo escritor | El único hilo del líder que escribe en el log. Recibe los pedidos por un canal y los atiende de a uno | `escritor.rs` |
| Servicios externos simulados | Procesador de pagos y mail. Los dos son idempotentes: repetir un pedido no cobra ni manda dos veces | Crates `mock_pagos` y `mock_mail` (Alessandro) |
| Molinete | Cliente que en la puerta manda `VALIDAR` con el id de la entrada | Paso 15 |
| Reportes | Programa aparte que lee el log en disco y suma lo vendido por evento | Crate `reportes`, paso 13 |

### 1. El cliente se conecta

El cliente abre una conexión TCP con cualquier nodo y manda una línea de texto por comando. Cómo se reparten las conexiones depende de `--atencion`: un hilo por conexión, un pool fijo de hilos o tareas de Tokio (paso 16). Si el nodo no es líder responde `ERR NO_LIDER <dirección>` y el cliente se reconecta al líder.

Las lecturas (`EVENTOS`, `ASIENTOS`, `ESTADO`, `ANALYTICS`) se responden en la misma conexión: toman el `Mutex` del estado un instante, leen y lo sueltan.

### 2. Reservar

`RESERVAR <evento> <cantidad>` es una escritura, así que la conexión arma un pedido y se lo pasa al hilo escritor por un canal `mpsc`, junto con un canal propio por donde espera la respuesta. El escritor hace cuatro cosas:

1. **Decide** sobre el estado actual, con el candado tomado: elige asientos juntos con `sugerir` (paso 4) y fija el id de la reserva (la secuencia de esa entrada en el log) y el vencimiento. Toda decisión queda escrita en la operación, así aplicarla es determinista en cualquier nodo.
2. **Replica** la operación a los otros dos nodos (`REPLICAR`), con el candado suelto para que las lecturas sigan entrando.
3. **Aplica** solo si al menos una réplica confirmó: con el líder son 2 de 3, mayoría. Al aplicar, el `Evento` marca los asientos como reservados (paso 3) y la operación se anota en el log en disco. Si nadie confirmó responde `ERR SIN_QUORUM` y no aplica nada.
4. **Responde** `OK RESERVA <id> <vence> RESERVADA <asientos>`.

Como el escritor atiende un pedido por vez, nadie se le puede adelantar entre decidir y aplicar: dos clientes nunca reciben el mismo asiento. Por eso, dentro del nodo, el `Evento` no necesita candado por zona.

### 3. Comprar

`COMPRAR <reserva> <operacion_id> <email> <monto>` también va al escritor. Si ese `operacion_id` ya se usó, responde lo mismo que la primera vez sin escribir nada: es la idempotencia del lado del cliente. Si no, escribe `COBRANDO` en el log y después la misma conexión sigue la compra (`flujo_compra.rs`). Cada paso queda en el log antes de la llamada externa que lo sigue:

1. `COBRAR` al procesador de pagos. Si aprueba se escribe `COBRADA`; si rechaza, `LIBERAR` y los asientos vuelven a estar libres.
2. `ENVIAR` al mail, una entrada por asiento. El id de cada entrada es `reserva-zona-fila-numero`, así que cualquier nodo lo puede reconstruir.
3. `CONFIRMAR`: los asientos pasan a vendidos y se suman a las ventas del evento.

Si un servicio externo no responde, se reintenta un par de veces y después la compra queda pendiente. No se pierde nada: el estado de la reserva dice en qué paso quedó.

### 4. Lo que pasa solo: vencimientos y compras pendientes

Cada 2 segundos, un hilo del líder (`retomador.rs`) libera las reservas que vencieron sin pagarse y retoma las compras pendientes desde el paso en que quedaron. Que el pago y el mail sean idempotentes es lo que permite reintentar sin cobrar dos veces. Es la misma idea del paso 8 (vencimiento con barredor), resuelta dentro del nodo a través del log.

### 5. Si se cae el líder

Los nodos se mandan latidos. Si el líder deja de latir durante varios períodos, los otros lo dan por caído y eligen uno nuevo: gana el que tiene el log más largo y, a igualdad, el de menor id. Cada elección tiene una época mayor que la anterior, así un líder viejo que vuelve se entera de que ya no lo es. El nuevo líder ya tiene el estado, porque es una réplica, y retoma las compras pendientes. Una réplica atrasada se pone al día recibiendo las entradas que le faltan (`sincronizador.rs`), y un nodo que se reinicia vuelve a aplicar su log del disco. El test `cluster_failover` (paso 13) prueba esto: mata al líder mientras se compra y comprueba que no se pierde ni se duplica ninguna compra.

### 6. Entrar al estadio

El molinete manda `VALIDAR <reserva-zona-fila-numero>`. Es una escritura (paso 15): el líder comprueba que la reserva esté confirmada e incluya ese asiento (si no, `ERR ENTRADA_INEXISTENTE`) y que la entrada no se haya usado (si no, `ERR ENTRADA_YA_USADA`). Después replica `VALIDAR` y responde `OK`. Como queda en el log, un líder nuevo tras una caída sabe qué entradas ya entraron, y dos molinetes con la misma entrada no pueden pasar los dos.

### 7. Analytics y reportes

`ANALYTICS <evento>` devuelve `OK entradas=<n> ingresos=<centavos>` desde contadores que se actualizan al confirmar cada compra. También informa cuántas entradas de ese evento ya entraron al estadio (ingresados=\<n>, paso 17). Solo cuentan las ventas confirmadas y las entradas validadas, y como esos contadores son estado replicado, el líder nuevo los tiene igual. Los reportes impositivos (el diario de ventas concretadas y el mensual de pagos por estado final, paso 18) los arma `reporte_log`, un proceso aparte que lee el log del disco sin tocar al nodo. En el paso 13 medimos que hacerlo en un hilo dentro del nodo hacía las compras entre 2,8 y 3,3 veces más lentas.

### Qué quedaron siendo los prototipos

Algunos crates se usan en el sistema final y otros son prototipos que se compararon para tomar una decisión. Conviene tenerlo claro para la defensa:

| Decisión | Prototipos comparados | Qué usa el sistema final |
| --- | --- | --- |
| Consistencia de las reservas | Candado global frente a candado por zona (pasos 5, 7 y 10), con vencimiento por barredor (paso 8) | Un solo hilo escritor sobre el log replicado. El `Evento` de los pasos 3 y 4 es el que aplica las operaciones |
| Atención de sockets | Hilo por conexión, pool fijo y async con Tokio (paso 16) | Las tres, según el flag `--atencion` |
| Validación de ingreso | Candado global, mapa particionado y actor por puerta (paso 14), en el servidor aparte de Alessandro | `VALIDAR` replicado por el log (paso 15) |
| Analytics en vivo | Contadores atómicos frente a consulta bajo demanda (paso 12) | Contadores dentro del estado replicado (paso 15) |
| Reportes batch | Hilo dedicado frente a proceso aparte (paso 13) | Proceso aparte (`reporte_log`) |

## Paso 1: rama y crate `inventario`

Creamos tu rama de trabajo y la crate `inventario` con las dos piezas más básicas del modelo: la dirección de un asiento (`AsientoId`) y su estado (`EstadoAsiento`). Resultado: `fmt` y `clippy` sin warnings y 2 tests en verde.

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `Cargo.toml` (raíz) | Se agregó `"inventario"` a `members` del workspace | Cargo reconoce la crate y le aplica el lint de documentación del proyecto |
| `inventario/Cargo.toml` | Datos de la crate, edición 2024, sin dependencias, hereda lints del workspace | El enunciado prohibe crates externas; la edición 2024 es la que usan las otras crates |
| `inventario/src/lib.rs` | Declara los módulos con `pub mod` | Hace públicos los tipos para que otras crates (el nodo del compañero B) los usen. Un tipo por archivo es regla del enunciado |
| `inventario/src/asiento_id.rs` | `AsientoId { zona, fila, numero }` con `nuevo` y `Display` (`zona-fila-numero`) | Un asiento se identifica con tres números; el formato de texto es el que va a usarse en los mensajes por socket |
| `inventario/src/estado_asiento.rs` | `enum EstadoAsiento { Libre, Reservado(u64), Vendido }` con `esta_libre` | Un asiento está en exactamente un estado: libre, reservado o vendido |

### Qué hace cada parte y por qué

- **Rama propia (`git switch -c`).** Todo mi trabajo queda aislado y se integra por pull request con revisión cruzada; nadie pisa a nadie y nunca se pushea a `main`.
- **`#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]` en `AsientoId`.** Le pide al compilador que escriba solo las capacidades de copiar como un número, comparar con `==`, usarlo de clave en un `HashMap` y mostrarlo en tests y errores. Se justifica porque el tipo es chico y se pasa mucho de un lado a otro.
- **Campos `u16`.** Alcanzan para zonas, filas y números de un estadio (hasta 65.535) y son más livianos que `u32`.
- **`impl fmt::Display`.** Define cómo se convierte a texto y regala `.to_string()`; así el protocolo y los mensajes de error usan el mismo formato.
- **`enum` con tres estados.** Modela la máquina de estados libre, reservado, vendido. Los `enum` de Rust pueden llevar datos adentro: `Reservado` guarda el número de la reserva que retiene el asiento.
- **`esta_libre` con `matches!`.** Es un `match` de una línea que devuelve `bool`; toma `&self`, así que consulta sin consumir ni modificar.
- **Tests (`#[cfg(test)]`).** El módulo solo existe al correr `cargo test` y prueba el formato del id y los tres estados.

### Qué mejoramos o corregimos

- Nos dimos cuenta de que había que guardar los archivos antes de correr `cargo fmt` y `cargo test`: un guardado pendiente en VS Code hacía que los tests mostraran `1 passed` en vez de `2`.
- `Reservado(u64)` fue provisorio; en el paso 3 pasa a un tipo propio, `ReservaId`.

## Paso 2: `Zona` y `Evento`

Agregamos el sector del estadio (`Zona`) y el evento con su grilla de asientos (`Evento`). Todavía no hay reservas ni hilos: primero el modelo de datos. Resultado: 8 tests en verde en total, `fmt` y `clippy` limpios.

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `lib.rs` (modificado) | Suma `pub mod zona;` y `pub mod evento;` | Cada tipo vive en su archivo |
| `zona.rs` (nuevo) | `Zona { filas, asientos_por_fila }` con `nueva` y `capacidad` | Modelar la zona como rectángulo hace fácil la contigüidad: dos asientos son vecinos si están en la misma fila y sus números son consecutivos |
| `evento.rs` (nuevo) | `Evento { id, nombre, zonas, asientos }` con `nuevo`, `id`, `nombre`, `indice`, `estado` y `libres` | Es el dueño de todos los asientos y el único que puede modificarlos |

### Qué hace cada parte y por qué

- **`Zona` es `Copy`.** Igual que `AsientoId`, es chica y se copia sin problema.
- **`capacidad` convierte con `as usize` antes de multiplicar.** Dos `u16` grandes multiplicados se pasarían de 65.535 y el programa fallaría; en `usize` entra de sobra.
- **Campos de `Evento` privados.** Nadie desde afuera toca los asientos directamente; solo los métodos del evento. Esto es lo que después permite garantizar reservas atómicas.
- **Un solo `Vec<EstadoAsiento>` plano.** Los asientos van en orden zona, fila, número. Es más eficiente que listas de listas de listas: acceso por índice calculado, menos memoria y mejor localidad.
- **`nuevo`.** Suma las capacidades de las zonas (`iter().map(Zona::capacidad).sum()`) y crea el vector con ese tamaño, todo en `Libre` (`vec![EstadoAsiento::Libre; total]`). `nombre.to_string()` convierte el `&str` prestado en un `String` que el evento posee.
- **`indice` (privado).** Traduce un `AsientoId` a una posición: `asientos de las zonas anteriores + fila * asientos_por_fila + numero`. Devuelve `Option`: `None` si la zona, la fila o el número no existen, así los asientos inexistentes no rompen nada. El `?` corta la función con ese `None`. Todo lo demás se apoya en esta función.
- **`estado`.** Devuelve `Some(estado)` o `None`; se puede copiar porque `EstadoAsiento` es `Copy`.
- **`libres`.** Recorre y cuenta los asientos libres. Son consultas de solo lectura, con `&self`.
- **Tests.** `evento_de_prueba()` arma un estadio chico (zona 0 de 2 por 3 y zona 1 de 1 por 4: 10 asientos) y se comprueba el conteo, el id y el nombre, que un asiento válido está libre y que los inexistentes devuelven `None`.

### Qué mejoramos o corregimos

- Se detectó con un test intencionalmente roto (`fila > filas`) que la validación de rango funciona: falla `un_asiento_inexistente_no_tiene_estado`.

## Paso 3: reservar, confirmar y liberar

Es el paso clave: reservar asientos **todo o nada**. Se crearon `ReservaId` y `ErrorInventario`, se cambió `EstadoAsiento` para usar `ReservaId` y `Evento` aprendió tres operaciones. Todavía sin hilos. Resultado: 15 tests en verde.

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `lib.rs` (modificado) | Suma `reserva_id` y `error_inventario` | Un tipo por archivo |
| `reserva_id.rs` (nuevo) | `ReservaId(pub u64)`, con `Hash` y `Eq` | Es un *newtype*: el compilador no deja confundir un id de reserva con cualquier otro número; además sirve de clave de `HashMap` |
| `error_inventario.rs` (nuevo) | `enum ErrorInventario` con seis motivos de rechazo | Cada variante dice cuál asiento o reserva causó el problema, así el cliente recibe un error útil y no un "falló" |
| `estado_asiento.rs` (modificado) | `Reservado(u64)` pasa a `Reservado(ReservaId)` | Reemplaza el tipo provisorio por el tipo propio |
| `evento.rs` (modificado) | Nuevo campo `reservas: HashMap<ReservaId, Vec<AsientoId>>` y métodos `reservar`, `confirmar`, `liberar`, más `poner_estado` privado | El mapa evita recorrer todos los asientos para encontrar los de una reserva |

### Qué hace cada parte y por qué

- **`reservar` es todo o nada, en dos pasadas.** La primera pasada chequea sin modificar nada: rechaza un pedido vacío (`SinAsientos`), un id de reserva ya usado (`ReservaYaExiste`), asientos repetidos (`AsientoRepetido`, con `vistos.insert`), inexistentes (`AsientoInexistente`, vía `indice` y el `?`) y ocupados (`AsientoOcupado`). La segunda pasada, solo si todos pasaron, marca cada asiento como `Reservado(reserva)` y anota la reserva en el mapa. Como cualquier error corta antes de escribir, un pedido fallido no deja nada a medias.
- **`confirmar`.** Saca la reserva del mapa (si no existe, `ReservaInexistente`) y pone sus asientos en `Vendido`. Vendido es definitivo: ya no se puede volver a reservar.
- **`liberar`.** Hace lo mismo, pero devuelve los asientos a `Libre`. Sirve para cancelar o, más adelante, para vencer una reserva.
- **`poner_estado` (privado).** Un solo punto donde se escribe el estado de un asiento ya validado, para no repetir el cálculo del índice.
- **`&mut self`.** Las tres operaciones modifican el evento; el compilador garantiza que nadie más pueda usarlo mientras se ejecutan. Esa garantía vale hoy para un solo hilo y es la base de lo que después protegemos con un `Mutex`.

### Qué mejoramos o corregimos

- **Error de compilación `expected u64, found ReservaId`.** Había quedado sin hacer la edición de `estado_asiento.rs` (import, `Reservado(ReservaId)` y el test). Se corrigió aplicando las tres ediciones.
- **Warnings de imports sin usar.** Eran de un archivo sin guardar o una pegada incompleta; al guardar todo desaparecieron. Quedó pendiente un comentario `///` en el helper `a` de los tests.
- **Tests validados rompiendo el código a propósito.** Sacar `ReservaYaExiste`, el chequeo de `AsientoRepetido`, o hacer que `confirmar` deje los asientos libres hace fallar el test correspondiente, así sabemos que los tests detectan esos errores.

## Paso 4: sugerencia de asientos contiguos

El evento aprendió a sugerir asientos juntos: para comprar, por ejemplo, 3 entradas, busca 3 butacas pegadas en la misma fila y, si no existe un tramo así, devuelve igual 3 asientos libres antes que rechazar la compra. Solo se tocó `evento.rs`. Resultado: 20 tests en verde, `fmt` y `clippy` limpios.

| Método (en `evento.rs`) | Qué hace | Por qué así |
| --- | --- | --- |
| `ids_en_orden` (privado) | Entrega todos los `AsientoId` del estadio zona por zona, fila por fila | Es un iterador: no arma una lista enorme, entrega los ids a medida que se los piden |
| `sugerir` (público) | Devuelve `None` si piden 0 o más de los libres; si no, prueba `buscar_juntos` y cae a `primeros_libres` | `or_else` ejecuta el plan B solo si el plan A dio `None` |
| `buscar_juntos` (privado) | Arma una racha de asientos libres consecutivos en una misma fila | Contigüidad real: la racha se corta si el asiento está ocupado o empieza otra fila |
| `primeros_libres` (privado) | Los primeros N libres en orden, con `filter`, `take` y `collect` | Plan B: como el recorrido va fila por fila, igual quedan lo más cerca posible |

### Qué hace cada parte y por qué

- **`flat_map` anidado en `ids_en_orden`.** Significa "por cada elemento generá varios y aplanálos en una sola secuencia"; se usa tres veces (zonas, filas, números). Las closures llevan `move` para quedarse con su propia copia de `fila` o `zona` y que el iterador siga siendo válido. El tipo de retorno `impl Iterator<Item = AsientoId> + '_` evita escribir el tipo gigante y marca que depende de `&self`.
- **`racha` en `buscar_juntos`.** Es la lista de asientos libres seguidos que se lleva hasta ahora. `sigue_la_fila` compara zona y fila con el último de la racha (`is_some_and` es falso si la racha está vacía). Cuando la racha alcanza el tamaño pedido, se devuelve.
- **`sugerir` no reserva.** Solo propone, por eso es `&self`. La reserva real la hace `reservar`, que vuelve a chequear todo.
- **Contra qué se prueban los tests.** Buscan tramos pegados, saltan una butaca ocupada para encontrar el siguiente tramo, eligen la única fila lo bastante larga, caen al plan B si no hay racha, y devuelven `None` si piden de más o 0.

### Qué mejoramos y qué queda pendiente

- **Validación por mutación.** Cambiar la condición de corte de la racha (`if !libre {`) hace fallar dos tests (`salta_los_ocupados_para_encontrar_un_tramo_continuo` y `solo_una_fila_larga_alcanza_para_cuatro_juntos`), así que cubren esa lógica.
- **Límite conocido.** Como `sugerir` no reserva, dos usuarios que piden a la vez pueden recibir los mismos asientos sugeridos; el primero en reservar gana y el otro recibe `AsientoOcupado`. El paso 6 prueba este caso con hilos.

## Paso 5: `AlmacenInventario` e `InventarioGlobal`

Por primera vez el inventario se puede usar desde varios hilos. Se definió un contrato (`trait AlmacenInventario`) y una primera implementación que protege todo el evento con un solo `Mutex`. Resultado: 23 tests en verde (los 20 anteriores más 3 nuevos), `fmt` y `clippy -D warnings` limpios.

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `lib.rs` (modificado) | Suma `almacen_inventario` e `inventario_global` en orden alfabético | Un tipo por archivo |
| `almacen_inventario.rs` (nuevo) | `trait AlmacenInventario: Send + Sync` con `sugerir`, `reservar`, `confirmar`, `liberar` y `libres` | Un contrato común para poder cambiar de estrategia de locking (global o por zona) sin tocar al resto del sistema; es el mismo patrón que `AlmacenEntradas` en `validacion_ingreso` |
| `inventario_global.rs` (nuevo) | `InventarioGlobal { evento: Arc<Mutex<Evento>> }` que implementa el trait | La opción más simple y correcta: un candado para todo el evento |

### Qué hace cada parte y por qué

- **`Send + Sync` en el trait.** Exige que el almacén se pueda mover y compartir entre hilos; sin esto el compilador no deja pasarlo a otro thread.
- **Todos los métodos reciben `&self`, no `&mut self`.** Desde varios hilos solo se pueden tener referencias compartidas; la mutación pasa a ser responsabilidad del `Mutex` interno (*interior mutability*).
- **`Arc<Mutex<Evento>>`.** Son dos capas: el `Mutex` es el candado (un solo hilo a la vez toca el evento) y el `Arc` es un contador de referencias que permite que varios hilos tengan el mismo candado.
- **`#[derive(Clone)]` sobre `InventarioGlobal`.** Clona solo el `Arc` (suma uno al contador), no el evento. Cada hilo recibe su copia con `.clone()` y todas apuntan al mismo evento.
- **`bloquear`.** Helper privado que toma el candado con `lock().expect(...)`. `lock` devuelve un `Result` porque el candado queda "envenenado" si un hilo entra en pánico con él tomado; `expect` hace pánico con un mensaje claro en ese caso. Devuelve un `MutexGuard`: mientras viva se tiene el candado y se suelta solo al salir de alcance, sin `unlock` manual.
- **`self.bloquear().reservar(...)`.** Se toma el candado, se llama al método de `Evento` y, al terminar la línea, el candado se libera. El candado cubre el chequeo y la escritura completos de `reservar`, y por eso esa operación es atómica también entre hilos.
- **Tests.** Verifican que reservar y confirmar funcionan a través del candado, que las copias comparten el mismo evento, y que se puede usar como `Box<dyn AlmacenInventario>`.

### Qué mejoramos y qué queda pendiente

- Antes el evento solo servía para un hilo; ahora tiene una interfaz segura para varios.
- **Contra qué se compromete esta estrategia:** es simple, pero todas las operaciones se turnan aunque toquen zonas distintas. Esa limitación es lo que compara el paso 7 con el lock por zona.

## Paso 6: tests de concurrencia

Se agregó un archivo de pruebas de integración donde varios hilos usan el mismo `InventarioGlobal` a la vez, para comprobar que el candado hace su trabajo. Resultado: 3 tests nuevos (26 en total), `fmt` y `clippy --all-targets -D warnings` limpios; se corrieron 5 veces seguidas sin fallar.

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `inventario/tests/concurrencia.rs` (nuevo) | Tres pruebas con 32 hilos (8 en la tercera) contra un evento de 32 asientos | Cargo trata la carpeta `tests/` como pruebas de integración: usan la crate desde afuera, como lo hará el nodo de red |

### Qué prueba cada test y por qué

- **`con_muchos_hilos_pidiendo_el_mismo_asiento_solo_uno_lo_consigue`.** 32 hilos piden el mismo asiento a la vez, cada uno con su propia reserva. Un `Barrier` los hace arrancar juntos para forzar la competencia. Se exige exactamente 1 éxito, que todos los demás reciban `AsientoOcupado` y que queden 31 asientos libres. Es la prueba de que chequeo y escritura son atómicos.
- **`hilos_que_piden_asientos_distintos_lo_consiguen_todos`.** Cada hilo reserva un asiento distinto. Todos deben tener éxito y no deben quedar libres. Prueba que el candado no rechaza trabajo que no entra en conflicto.
- **`sugerir_y_reservar_en_paralelo_nunca_reparte_un_asiento_dos_veces`.** Ocho hilos repiten "sugerir 2 asientos y reservarlos" hasta que se llena el evento; si pierden la carrera (`AsientoOcupado`), vuelven a sugerir. Al final los asientos conseguidos no se repiten, suman 32 y no queda ninguno libre. El id de cada reserva sale de un `AtomicU64` compartido, para que no haya dos iguales.

### Qué aprendimos

- **Rust ya impide la versión sin candado.** Como `Evento::reservar` necesita `&mut self`, el compilador no deja compartir un `Evento` entre hilos sin un `Mutex`. La carrera que sí puede ocurrir está entre `sugerir` y `reservar`: otro hilo puede ganarle al primero esos asientos, que recibe `AsientoOcupado` y debe reintentar. Eso es lo que muestra el tercer test.
- **Los tests son deterministas.** Las aserciones no dependen de qué hilo gana, solo de que haya un único ganador, por eso pasan siempre.
- **Validación por mutación.** Al quitar de `Evento::reservar` el chequeo de asiento ocupado, falla el primer test (se obtienen varios éxitos para el mismo asiento). El tercer test no lo detectó en esa prueba: es más flojo y sirve sobre todo para documentar el patrón de reintento, así que el primero es el que garantiza la atomicidad.

## Paso 7 – Un candado por zona

El `InventarioGlobal` tiene un solo candado: si dos compradores piden asientos de zonas distintas, igual se esperan. En este paso se crea `InventarioPorZona`, que usa **un `Mutex` por zona**, y se cuida que no haya deadlocks.

### Archivos

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `inventario/src/inventario_por_zona.rs` (nuevo) | Implementa `AlmacenInventario` con un candado por zona y otro para el registro de reservas | Zonas distintas ya no se esperan entre sí |
| `inventario/src/lib.rs` (editado) | Agrega `pub mod inventario_por_zona;` | Para que el resto del crate lo vea |
| `inventario/tests/concurrencia_por_zona.rs` (nuevo) | 3 pruebas con hilos: mismo asiento, pedidos cruzados en orden opuesto, sugerir y reservar en paralelo | Verifican exclusión y ausencia de deadlock |

### Qué hace cada parte y por qué

| Parte | Qué hace | Por qué |
| --- | --- | --- |
| `zonas: Arc<Vec<Zona>>` | Forma de cada zona | No cambia nunca, por eso no necesita candado |
| `asientos: Arc<Vec<Mutex<Vec<EstadoAsiento>>>>` | Estado de los asientos, un `Mutex` por zona | Es el cambio central del paso |
| `reservas: Arc<Mutex<HashMap<..>>>` | Qué asientos retiene cada reserva | Una reserva puede abarcar varias zonas, así que no pertenece a ninguna |
| `bloquear_zonas_de` | Toma los candados de las zonas involucradas con un `BTreeSet`, que los entrega **de menor a mayor** | Si todos piden las zonas en el mismo orden, no puede haber espera circular (lo mismo que vimos en el parcial: importa el orden en que se **toman**, no el de liberación) |
| `reservar` | Valida sin candados, toma zonas en orden, después el registro, chequea y escribe | Todo o nada, igual que antes |
| `confirmar` / `liberar` | Retiran la reserva del registro (candado soltado al terminar la sentencia) y recién después toman las zonas | Nunca se pide una zona teniendo el registro tomado, así que no se cruza con `reservar` |
| `sugerir` / `libres` | Miran una zona por vez | Son orientativos: no congelan el estadio entero |

### Qué mejoramos y aprendimos

- **Orden de candados**: primero zonas de menor a mayor, después el registro. Es la regla que evita el deadlock.
- **El test de deadlock fue débil al principio.** Con el orden equivocado (el de los pedidos) la primera versión igual pasaba, porque un hilo terminaba antes de que arrancara el otro. Se agregó un `Barrier` para largar juntos y se subió a 20.000 vueltas; así sí falla con el orden mal puesto (3 de 3 intentos) y pasa con el correcto (5 de 5).
- **Comparación con el `Evento` original**: se verificó con 300 secuencias aleatorias de operaciones que ambos dan el mismo resultado de éxito o error y los mismos libres. Única diferencia: si un pedido falla por dos motivos a la vez, cada versión informa uno distinto (por ejemplo `ReservaYaExiste` o `AsientoInexistente`). Ambas rechazan sin tocar nada.
- **Resultado**: 34 pruebas unitarias más 3 de concurrencia del paso 6 y 3 nuevas, con fmt y clippy limpios.

## Paso 8 – Vencimiento de reservas

El protocolo dice que las reservas tienen vencimiento y que, si vencen, los asientos se liberan. En este paso se agrega un **envoltorio** (`InventarioConVencimiento`) que funciona con cualquier inventario (global o por zona) y un hilo (`Barredor`) que libera lo vencido.

### Archivos

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `inventario/src/inventario_con_vencimiento.rs` (nuevo) | Envuelve un `AlmacenInventario`, anota cuándo vence cada reserva y expone `reservar_en`, `confirmar_en` y `vencer` | Composición: no se toca ningún archivo anterior y sirve para las dos estrategias de candados |
| `inventario/src/barredor.rs` (nuevo) | Hilo que llama a `vencer` cada cierto tiempo y se detiene con un canal | Sin alguien que barra, nada vence solo |
| `inventario/src/lib.rs` (editado) | Dos `pub mod` nuevos | Para exponer los módulos |
| `inventario/tests/vencimiento.rs` (nuevo) | Prueba con tiempo real del barredor y prueba de carrera entre confirmar y vencer | Verifican que cada reserva tenga un solo destino |

### Qué hace cada parte y por qué

| Parte | Qué hace | Por qué |
| --- | --- | --- |
| `vencimientos: Mutex<HashMap<ReservaId, Instant>>` | Agenda de cuándo vence cada reserva | El inventario de abajo no sabe de tiempo |
| Funciones `*_en(ahora)` | Reciben el instante como parámetro; el trait usa `Instant::now()` | Las pruebas pueden simular el paso del tiempo sin dormir |
| Sacar la reserva de la agenda | Quien la saca decide su destino: confirmarla, liberarla o vencerla | Evita que dos hilos se la disputen |
| Confirmar tarde | Libera los asientos y devuelve `ReservaInexistente` | Una reserva vencida deja de existir; no se agregó un error nuevo |
| El candado de la agenda | Nunca se mantiene mientras se llama al inventario de abajo | No se mezcla con los candados por zona: no hay deadlock posible |
| `Barredor` con `recv_timeout` | Duerme `cada` y se despierta; si el canal se cierra, termina | Se detiene de forma ordenada sin `sleep` ciego |

### Qué mejoramos y aprendimos

- El tiempo se **inyecta** como parámetro: pruebas rápidas y sin esperas.
- Se verificó con mutación: si se quita el chequeo del plazo en `confirmar_en`, falla la prueba de confirmar tarde.
- Limitación honesta: la prueba de carrera usa instantes simulados y 32 reservas, así que casi siempre una de las dos partes gana todo; sirve para comprobar el invariante (cada reserva confirmada o vencida, nunca ambas), no para forzar cada intercalado.
- Hay que operar siempre a través del envoltorio; si alguien reserva directo en el inventario de abajo, esa reserva no vence.
- **Resultado**: 41 pruebas unitarias, 3 del paso 6, 3 del paso 7 y 2 nuevas, con fmt y clippy limpios.

## Paso 9 – Errores del inventario a códigos de protocolo

El protocolo responde `ERR <codigo>` y define una lista compartida de códigos. Este paso traduce cada `ErrorInventario` a uno de esos códigos para que la capa de red no tenga que conocer los detalles del inventario.

### Archivos

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `inventario/src/error_inventario.rs` (editado) | Agrega `codigo()` y `respuesta()` y 4 pruebas | La traducción vive junto al error: un solo lugar para cambiarla |

### Tabla de traducción

| Error del inventario | Código de protocolo | Por qué |
| --- | --- | --- |
| `AsientoOcupado` | `ASIENTO_OCUPADO` | Ya existe en el protocolo y es el caso clásico de la carrera |
| `ReservaInexistente` | `RESERVA_EXPIRADA` | Una reserva que no existe se confirmó, se canceló o venció (paso 8) |
| `AsientoInexistente`, `AsientoRepetido`, `SinAsientos`, `ReservaYaExiste` | `PEDIDO_INVALIDO` | Son pedidos mal formados; **código nuevo, a acordar con el grupo** |

### Qué mejoramos y aprendimos

- El `match` no tiene comodín `_`: si se agrega una variante nueva al error, el código no compila hasta decidir su traducción.
- Una prueba verifica que todos los códigos devueltos estén en la lista del protocolo, así un error de tipeo no llega a la red.
- `PEDIDO_INVALIDO` no estaba en la lista original: hay que acordarlo con los otros dos integrantes antes de que se use.
- Diferencia conocida del paso 7: si un pedido es inválido **y** además tiene un asiento ocupado, `Evento` y `InventarioPorZona` pueden devolver códigos distintos. No cambia el resultado (se rechaza igual), sólo qué código ve el cliente.
- **Resultado**: 45 pruebas unitarias, 3 + 3 + 2 de integración, con fmt y clippy limpios.

## Paso 10 – Benchmark: un candado frente a un candado por zona

Para defender el diseño hacen falta números. Este paso agrega un programa de medición que compara `InventarioGlobal` con `InventarioPorZona` con la misma carga.

### Archivos

| Archivo | Qué hace | Por qué así |
| --- | --- | --- |
| `inventario/examples/benchmark_candados.rs` (nuevo) | Mide operaciones por segundo de los dos inventarios con 1, 2, 4 y 8 hilos en tres escenarios | Un `example` se corre con `cargo run --release` y no entra en `cargo test` |

### Qué hace cada parte y por qué

| Parte | Qué hace | Por qué |
| --- | --- | --- |
| `Arc<dyn AlmacenInventario>` | Los dos inventarios se usan por el mismo contrato | La carga es idéntica para ambos |
| `Barrier` | Todos los hilos largan juntos y el reloj arranca después | No se mide la creación de hilos |
| Mejor de 3 repeticiones | Se queda con la medición más rápida | Descarta el ruido del sistema operativo |
| Inventario nuevo en cada repetición | Evita que una medición afecte a la siguiente | Resultados comparables |
| `--release` | Compila optimizado | En modo debug los números no sirven |

### Escenarios

| Escenario | Qué mide |
| --- | --- |
| Reservar y liberar, cada hilo en su zona | Mejor caso para el candado por zona, con operaciones muy cortas |
| Reservar y liberar, todos en la misma zona | Peor caso: no hay paralelismo posible entre zonas |
| Reservar, liberar y contar libres | Agrega una operación larga que recorre todos los asientos |

### Qué aprendimos (medido en una máquina de 2 núcleos; reemplazar por las mediciones propias)

- Con operaciones muy cortas, el candado por zona **no ganó**: en esa máquina rindió aproximadamente la mitad con 1 hilo, porque hace más trabajo por operación (toma de candados en orden y registro de reservas). Con 2 hilos los resultados oscilaron mucho entre corridas.
- Con una operación larga (`libres()` recorre todo), el candado por zona ganó entre 1,6 y 3,3 veces desde 2 hilos, en las tres corridas.
- Conclusión: dividir el candado conviene cuando la sección crítica es larga o hay muchos núcleos; si es corta, el candado global es más barato. Con 2 núcleos no se puede ver escalabilidad con 8 hilos.
- Limitación: `sugerir` siempre empieza a mirar desde la zona 0, así que esa operación compite por la misma zona aunque cada cliente quiera otra; no se midió por eso.
- Las mediciones de la máquina del autor (12 núcleos) están en la tabla siguiente y son las que valen para el informe.

### Resultados en la máquina del autor (12 núcleos, `--release`, mejor de 3)

"Mejora" es operaciones por segundo del candado por zona dividido las del global: por encima de 1 gana el candado por zona.

| Hilos | Esc. 1: mejora (cada hilo en su zona) | Esc. 2: mejora (todos en la misma zona) | Esc. 3: global (op/s) | Esc. 3: por zona (op/s) | Esc. 3: mejora |
| --- | --- | --- | --- | --- | --- |
| 1 | 0,46x | 0,46x | 665.956 | 591.728 | 0,89x |
| 2 | 0,99x | 0,74x | 651.600 | 1.130.795 | 1,74x |
| 4 | 1,59x | 0,99x | 524.228 | 2.049.250 | 3,91x |
| 8 | 1,09x | 0,74x | 429.150 | 2.410.292 | 5,62x |

- **Con una operación larga (esc. 3), el candado global no escala: empeora.** Pasa de 666 mil a 429 mil operaciones por segundo al sumar hilos, porque todos esperan el mismo candado. El candado por zona sube de 592 mil a 2,41 millones y llega a 5,62 veces la velocidad del global con 8 hilos.
- **Con operaciones muy cortas (esc. 1), el resultado es parejo.** Con 1 hilo el candado por zona rinde menos de la mitad (0,46x): es el costo fijo de su mayor complejidad. Gana con 4 hilos (1,59x) pero con 8 baja a 1,09x; esa oscilación es ruido de medición y no conviene sacar conclusiones de un solo punto.
- **Cuando todos usan la misma zona (esc. 2), el candado por zona nunca gana**, como se esperaba: no hay paralelismo posible entre zonas si todos van a la misma.
- Los 12 núcleos pueden ser hilos lógicos (hyperthreading) y la máquina tiene otros procesos, así que los números son orientativos.

## Paso 11 – Integrar el inventario con el trabajo de Meli

Alessandro abandonó el proyecto el 30/10, así que su parte (área C) quedó a medias y hay que completarla. Antes de escribir código se integró tu rama con todo lo que Meli ya había hecho. Resultado: merge sin conflictos, `fmt` y `clippy -D warnings` limpios y todos los tests en verde (46 de `inventario` más los de `nodo`, `mock_*` y `validacion_ingreso`).

### Qué se decidió

- Las ramas de Meli forman una pila: cada una está construida sobre la anterior, desde `feat/nodo-cluster` hasta `feat/mediciones`. Los PRs #1 a #8 ya estaban en `main`; el PR #9 (`feat/mediciones`) seguía abierto.
- Por eso la rama nueva `feat/periferia-completa` salió de `origin/feat/mediciones` y no de `main`: así incluye todo su trabajo. Después se hizo `git merge feat/nucleo-inventario`.
- Nada se empujó a `main`.

### Qué falta del área C (lo que dejó Alessandro)

| Pendiente | Estado |
| --- | --- |
| Analytics en vivo (2 alternativas + comando `ANALYTICS`) | Paso 12, hecho el prototipo |
| Reportes batch (hilo dedicado vs proceso aparte) | Paso 13 |
| Validación con un actor por puerta (3.ª alternativa) | Paso 14 |
| `VALIDAR` conectado al nodo | Paso 15 |
| Async para atender sockets, medido a 1.000 y 10.000 conexiones | Paso 16 |

## Paso 12 – Analytics en vivo: contadores atómicos frente a consulta bajo demanda

Se creó el crate `analytics` con un `trait Analytics` (`registrar` y `consultar`, ambos con `&self` porque se comparten entre hilos) y dos implementaciones: `ContadoresAtomicos` y `ConsultaBajoDemanda`. Todavía no está conectado al nodo; eso es parte del paso 15. Resultado: `fmt` y `clippy` limpios y 4 tests en verde.

### Archivos

| Archivo | Qué contiene |
| --- | --- |
| `analytics/src/analytics.rs` | El trait `Analytics: Send + Sync` |
| `analytics/src/venta.rs` | Una venta confirmada (evento, entradas, monto en centavos) |
| `analytics/src/resumen_ventas.rs` | Lo que se responde y su línea `OK entradas=<n> ingresos=<centavos>` |
| `analytics/src/contadores_atomicos.rs` | Alternativa 1: dos `AtomicU64` por evento |
| `analytics/src/consulta_bajo_demanda.rs` | Alternativa 2: un `Mutex<Vec<Venta>>` que se recorre al consultar |
| `analytics/tests/concurrencia.rs` | 8 hilos × 5.000 ventas, totales exactos |
| `analytics/examples/benchmark_analytics.rs` | Los dos escenarios de medición |

### Resultados (`--release`, mejor de 3, 12 núcleos)

Escenario 1: 4 hilos registran 250.000 ventas cada uno mientras otro hilo consulta cada 1 ms (como un dashboard).

| Alternativa | Registros por segundo | Consultas hechas |
| --- | --- | --- |
| Contadores atómicos | 63.991.809 | 12 |
| Consulta bajo demanda | 5.494.868 | 107 |

Escenario 2: tiempo de una consulta según las ventas guardadas.

| Ventas guardadas | Contadores atómicos | Consulta bajo demanda |
| --- | --- | --- |
| 1.000 | 10 ns | 590 ns |
| 100.000 | 10 ns | 48,78 µs |
| 1.000.000 | 10 ns | 787,54 µs |

### Qué aprendimos

- Los contadores atómicos cuestan lo mismo con cualquier historial (10 ns) y no frenan a los que venden: registrar es un `fetch_add` y consultar es un `load`, sin candado.
- La consulta bajo demanda es exacta pero su costo crece con la cantidad de ventas (de 590 ns a casi 0,8 ms) y cada consulta frena a los que registran, porque recorre la lista con el `Mutex` tomado.
- **Hallazgo de la primera corrida:** con un lector que consulta sin pausa, la consulta bajo demanda bajó a 16.512 registros por segundo (unas 3.200 veces menos que los contadores) y la medición tardó unos 5 minutos en terminar. No es un deadlock sino **inanición**: el `Mutex` de Windows no es justo y el lector, que suelta y vuelve a tomar el candado, les gana el turno a los escritores. Se agregó la pausa de 1 ms para modelar un dashboard real y se guardó la salida original como evidencia.
- Contrapartida de los contadores: `entradas` e `ingresos` se leen en dos instrucciones separadas, así que una consulta puede ver una venta a medias. Es aceptable para un dashboard en vivo y no para una auditoría.
- Los tests detectan el error: al cambiar `fetch_add` por `store` en el contador, `los_contadores_atomicos_no_pierden_ventas` falla.

## Paso 13 – Reportes batch: hilo dedicado frente a proceso aparte

Los reportes diarios y mensuales calculan cuántas entradas se vendieron y cuánto se recaudó por evento. La decisión es dónde correrlos y se mide cuánto frenan a las compras mientras corren. Se creó el crate `reportes` con una sola lógica de cálculo (`Agregador`) y dos formas de alimentarla: un hilo dentro del nodo que lee el log en memoria, y un proceso aparte (`reporte_log`) que lee el log de texto en disco. Resultado: `fmt` y `clippy -D warnings` limpios y 5 tests propios de `reportes` más 3 de `entradas_desde`.

### Archivos

| Archivo | Qué contiene |
| --- | --- |
| `reportes/src/agregador.rs` | La única lógica: solo suma una venta al ver `Confirmar`; una reserva liberada o sin confirmar no cuenta |
| `reportes/src/reporte.rs` | El resultado por evento y su texto de salida |
| `reportes/src/reporte_en_hilo.rs` | Alternativa 1: copia el log del nodo de a lotes bajo el candado global y suma fuera de él |
| `reportes/src/reporte_desde_archivo.rs` | Alternativa 2: lee el archivo de log sin tocar al nodo |
| `reportes/src/main.rs` | El proceso `reporte_log <ruta_del_log>` |
| `reportes/tests/reportes.rs` | Las dos alternativas dan lo mismo, no cuentan lo no confirmado, y un log roto da error |
| `reportes/examples/benchmark_reportes.rs` | Mide la latencia de las compras con cada alternativa corriendo en bucle |
| `nodo/tests/entradas_desde.rs` | Fija el comportamiento de `entradas_desde` tras el arreglo |

### Resultados (`--release`, 12 núcleos)

4 hilos hacen 10.000 compras de 4 operaciones sobre un nodo con 100.000 ventas, mientras el reporte corre en bucle. La latencia incluye esperar el candado global.

| Alternativa | p50 µs | p99 µs | p99,9 µs | máx ms | Compras terminan en | Duración de un reporte |
| --- | --- | --- | --- | --- | --- | --- |
| Sin reporte | 0,50 | 23,9 | 60,8 | 13,6 | 143 ms | – |
| Hilo, todo de una vez | 0,60 | 33,5 | 103,5 | 28,8 | 465 ms | 38 ms |
| Hilo, por lotes de 5.000 | 0,50 | 206,1 | 294,0 | 11,9 | 394 ms | 26 ms |
| Proceso aparte | 0,50 | 27,7 | 64,6 | 13,9 | 149 ms | 129 ms |

### Qué aprendimos

- El proceso aparte casi no afecta a las compras (149 ms contra 143 ms sin reporte; p99,9 de 64,6 µs contra 60,8 µs). No comparte memoria ni candado con el nodo, solo lee un archivo.
- El hilo dentro del nodo sí las frena: las compras tardan 2,8 a 3,3 veces más, porque el reporte toma el mismo `Mutex` global que usan todas las compras.
- Copiar todo de una vez produce pocas pausas pero largas (máximo de 28,8 ms). Copiar por lotes produce muchas pausas cortas: el máximo baja a 11,9 ms, pero el p99 sube de 33,5 µs a 206 µs porque las compras chocan más seguido con el reporte.
- El precio del proceso aparte es que cada reporte tarda más (129 ms contra 26 a 38 ms), porque tiene que parsear texto. Para un reporte diario o mensual eso no importa, y por eso la recomendación es el proceso aparte.
- Limitaciones de la medición: el reporte corre en bucle sin pausa, que es el peor caso (un reporte real corre una vez por día o por mes), y no se modela la escritura del log en disco que hace el nodo en cada operación.

### Complejidad del código

|  | Hilo dedicado | Proceso aparte |
| --- | --- | --- |
| Líneas (sin contar `Agregador` ni `Reporte`) | 25 | 58 (35 de lectura y 23 de `main`) |
| Primitivas de sincronización propias | 1 uso del `Mutex` global del nodo | Ninguna |
| Argumento contra el deadlock | El candado se toma solo para copiar un lote, nunca se anida con otro y se suelta antes de sumar | No comparte nada en memoria con el nodo |

### Hallazgo 1: `entradas_desde` clonaba todo el log en cada llamada

Al medir el hilo por lotes apareció un problema en el nodo: `EstadoCluster::entradas_desde` hacía `.map(clone)` antes del `.filter` y el `.take`, así que cada llamada copiaba todas las operaciones del log aunque se pidieran 5.000. Con el candado tomado, cada lote copiaba 400.000 operaciones. Medido en un entorno de 2 núcleos, antes del arreglo los compradores tardaban 2.790 ms con el hilo por lotes contra 166 ms sin reporte (unas 17 veces más); después del arreglo, 211 ms. El arreglo salta primero y clona solo lo que devuelve, con el mismo resultado. Es código de Meli y también lo usa su sincronización de réplicas atrasadas.

### Hallazgo 2: un test del cluster inestable

Al correr todo el workspace falló `el_cluster_sobrevive_a_la_caida_del_lider_sin_perder_ni_duplicar_compras` en la última comprobación ("al volver el nodo caido sigue habiendo un solo líder", resultado 0). Repetido 10 veces en la máquina de Juani falló 2 veces; en el entorno de nube, con y sin carga, no se reprodujo en 17 corridas ni apareció un instante sin líder. Se cambió la comprobación final para esperar hasta 10 segundos a que haya un solo líder y comprobar después que se mantenga: pasó 10 de 10. Conclusión: la comprobación original preguntaba antes de que el cluster terminara de reacomodarse, y no hay señal de un problema real del cluster. Con 10 corridas la evidencia es fuerte pero no definitiva. El cambio está pendiente de acordar con Meli.

## Paso 14 – Validación de ingreso: actor por puerta como tercera estrategia

Alessandro había dejado dos estrategias (lock global y mapa particionado). Faltaba la tercera de la tabla de decisiones: un actor por puerta. Se agregó `AlmacenActores`: cada puerta es un hilo que es el único dueño de su mapa de entradas y atiende pedidos de a uno desde un canal `mpsc`, así que no usa ningún `Mutex`. El protocolo (`VALIDAR entrada_id`) no dice por qué puerta entra cada entrada, así que se reparten por hash del id, igual que en el mapa particionado: las dos estrategias dividen el trabajo igual y difieren solo en cómo protegen cada parte. Resultado: `fmt` y `clippy -D warnings` limpios y 5 tests en verde (3 nuevos).

### Archivos

| Archivo | Qué cambió |
| --- | --- |
| `validacion_ingreso/src/almacen_actores.rs` | Nuevo: el almacén con un actor por puerta, su bucle y su `Drop` |
| `validacion_ingreso/src/estrategia.rs` | Variante `Actores` |
| `validacion_ingreso/src/config.rs` | `--estrategia actores`; `--particiones` pasa a ser también la cantidad de puertas |
| `validacion_ingreso/src/main.rs` | Crea el almacén de actores cuando se elige esa estrategia |
| `validacion_ingreso/src/lib.rs` | Exporta el módulo nuevo |
| `validacion_ingreso/tests/validacion_concurrente.rs` | 3 tests nuevos: ocho puertas, una sola puerta y que soltar el almacén termina los hilos |
| `validacion_ingreso/examples/benchmark_almacenes.rs` | Benchmark en proceso de las tres estrategias, sin red |

### Tests que detectan errores

Se provocaron dos defectos a propósito. Si el actor no marca la entrada como usada, los tests de aceptación única fallan. Si `Drop` no cierra los buzones, el test de soltar el almacén se cuelga esperando a los hilos.

### Resultados en proceso (`--release`, 12 núcleos, sin red)

Cada hilo recorre las 1.000 entradas 20 veces, igual que el generador de carga, así que todos pelean por las mismas entradas. Cada medición es la mejor de 3 y en las nueve las 1.000 entradas se aceptaron una sola vez.

| Hilos | Lock global | Mapa particionado | Actor por puerta |
| --- | --- | --- | --- |
| 1 | 32,6 M/s | 25,7 M/s | 0,17 M/s |
| 8 | 6,8 M/s | 56,0 M/s | 0,95 M/s |
| 32 | 7,7 M/s | 52,3 M/s | 1,23 M/s |

### Resultados de punta a punta (12 núcleos, con red)

Se usó el generador de carga de Alessandro con sus mismos parámetros (`--hilos 32 --entradas 1000 --rondas 20`, `--particiones 16`), 3 corridas por estrategia con un servidor nuevo en cada una. Promedio de las 3 corridas; los archivos crudos están en `mediciones/validacion_<estrategia>_32h_c<n>_12n.txt`. En las 9 corridas `entradas_aceptadas_mas_de_una_vez=0`.

| Estrategia | Validaciones/s | Latencia p50 | Latencia p99 | Latencia p99,9 (rango de las 3) |
| --- | --- | --- | --- | --- |
| Lock global | 191.794 | 54 µs | 405 µs | 14,1 ms (9,6 a 22,9) |
| Mapa particionado | 194.693 | 51 µs | 445 µs | 9,8 ms (6,0 a 13,5) |
| Actor por puerta | 159.522 | 161 µs | 655 µs | 1,1 ms (0,95 a 1,5) |

### Qué aprendimos

- **Sin red, el lock global se hunde con la contención:** pasa de 32,6 a 6,8 millones por segundo al subir de 1 a 8 hilos, porque todos pelean por el mismo candado. El mapa particionado escala (7 a 8 veces más que el global con 8 y 32 hilos) porque cada partición tiene su candado.
- **Sin red, el actor es el más lento** (unas 40 veces más lento que el particionado con 32 hilos), pero es el que más mejora al sumar hilos: 7,4 veces entre 1 y 32 hilos. La causa es que cada validación tiene que pasar el pedido a otro hilo y esperar la respuesta (dos cambios de hilo), y la sección crítica es mínima: buscar una clave en un mapa. Se probó reutilizar el canal de respuesta de cada hilo para descartar que fuera el costo de crearlo, y dio lo mismo.
- **Con red, el lock global y el particionado empatan:** 191.794 contra 194.693 validaciones por segundo, una diferencia del 1,5 % que cae dentro del ruido (los rangos de las tres corridas se superponen). La red cuesta unos 50 µs por pedido y tapa la diferencia de sincronización. Es el mismo resultado que obtuvo Alessandro en su VM de 6 núcleos.
- **Con red, el actor rinde un 18 % menos** (159.522 contra 194.693) y su p50 es 3 veces mayor (161 µs contra 51 µs). La brecha se achica de 40 veces a 1,2 veces porque la red pone el piso del costo.
- **Pero el actor tiene la cola de latencia más corta:** su p99,9 es de 1,1 ms contra 9,8 a 14,1 ms de las otras dos, y es mucho más estable entre corridas. Una hipótesis, no comprobada: el buzón de un actor atiende en orden de llegada, mientras que un `Mutex` no garantiza ese orden y algunos pedidos esperan mucho más. Para un molinete eso puede importar: el cliente en la fila nota la espera máxima, no el promedio.
- **Conclusión para la decisión:** con una sección crítica tan chica, el mapa particionado es la mejor opción (igual o mejor rendimiento y menos código). El actor conviene si importa más la latencia máxima predecible que el rendimiento medio, o si el estado de cada puerta crece y hace más trabajo por mensaje.
- **Limitaciones:** 3 corridas por estrategia no alcanzan para afirmar diferencias chicas; el generador y el servidor comparten CPU; no se midió el consumo de memoria ni de CPU (el actor suma 16 hilos y 16 canales, y crea un canal por validación).

### Complejidad del código

|  | Lock global | Mapa particionado | Actor por puerta |
| --- | --- | --- | --- |
| Líneas del archivo | 36 | 54 | 101 |
| Primitivas de sincronización | 1 `Mutex` | 16 `Mutex` (uno por partición) | 0 `Mutex`; 16 hilos y canales `mpsc` (más uno por validación) |
| Argumento contra el deadlock | Un solo candado: no hay ciclo posible | Cada validación toma un solo candado y nunca anida | Los actores nunca esperan a otro actor y quien llama espera solo su propia respuesta: no hay ciclo |
| Si algo falla | El `Mutex` envenenado se recupera con `into_inner` | Igual | Si un actor muere, quien llama entra en pánico (no hay un resultado de error en `ResultadoValidacion`) |

## Paso 15 – VALIDAR y ANALYTICS dentro del nodo

Hasta el paso 14, la validación de ingreso y analytics eran programas aparte: el servidor de validación tenía su propio mapa de entradas usadas y analytics sus propios contadores. Si el líder del cluster caía, nada de eso sobrevivía. En este paso los dos pasan a ser comandos del nodo y se replican por el log, igual que reservar y comprar. Elegimos la integración completa (en lugar de dejarlos como servicios separados) porque es la única forma de que una entrada usada no se pueda aceptar de nuevo cuando cambia el líder; como Meli ya no modifica su parte, pudimos tocar el nodo sin coordinar.

### Archivos

- `nodo/src/entrada_id.rs` (nuevo): el id de entrada `reserva-zona-fila-numero`, el mismo que ya generaba `Reserva::entradas`. Tiene `parsear` y `Display`.
- `nodo/src/operacion.rs`: operación nueva `Validar { reserva, asiento }`. En el log queda como `VALIDAR <reserva> <asiento>`.
- `nodo/src/error_aplicar.rs`: errores `EntradaInexistente` y `EntradaYaUsada`.
- `nodo/src/estado_replicado.rs`: guarda el conjunto de entradas usadas y las ventas por evento, y aplica `Validar`.
- `nodo/src/comando.rs`, `pedido.rs`, `respuesta.rs`: comandos `VALIDAR` y `ANALYTICS`, el pedido `Validar` y las respuestas `OK entradas=<n> ingresos=<centavos>`, `ERR ENTRADA_INEXISTENTE` y `ERR ENTRADA_YA_USADA`.
- `nodo/src/escritor.rs` y `servidor_clientes.rs`: el escritor responde `OK` al validar y el servidor contesta `ANALYTICS` desde el estado replicado.
- `reportes/src/agregador.rs`: ignora `Validar` (usar una entrada no cambia lo vendido).
- `nodo/Cargo.toml`: nueva dependencia de `analytics`, para reutilizar `ResumenVentas`.
- `nodo/tests/validar_y_analytics.rs` (nuevo): 11 tests.

### Qué hace cada parte y por qué

- **VALIDAR es una escritura.** El líder decide sobre su estado: si la reserva no está confirmada o no incluye ese asiento responde `ENTRADA_INEXISTENTE`; si la entrada ya se usó responde `ENTRADA_YA_USADA`; si no, escribe `Validar` en el log, lo replica a un quórum y recién entonces lo aplica y responde `OK`. Como el hilo escritor procesa de a un pedido, dos molinetes que presentan la misma entrada a la vez no pueden pasar los dos.
- **La regla vive en el estado replicado.** `validar` comprueba que la entrada exista y la marca con `HashSet::insert`, que devuelve `false` si ya estaba. Chequear y marcar es una sola operación. Como todos los nodos aplican el mismo log en el mismo orden, un líder nuevo ya sabe qué entradas se usaron.
- **ANALYTICS es una lectura.** Se responde sin pasar por el escritor, desde contadores por evento que `confirmar` actualiza. Solo cuenta lo confirmado: una reserva sin cobrar, cancelada o vencida no suma. Los contadores también son estado replicado, así que una réplica atrasada que se pone al día llega a los mismos números.
- **Validar no toca las ventas.** Usar una entrada no cambia lo vendido ni lo recaudado, y un test lo comprueba.

### Tests que detectan errores

Los 11 tests cubren: una entrada se usa una sola vez; usar una no gasta las otras de la misma compra; una entrada de otra reserva, de un asiento que no es de la reserva o de una reserva inexistente no existe; una reserva sin confirmar todavía no da entradas; una réplica que aplica el mismo log recuerda las entradas usadas (el caso del líder nuevo); las ventas se cuentan al confirmar y por evento; el protocolo y el log ida y vuelta; y ocho hilos con la misma entrada, de los que solo uno entra. Para comprobar que los tests sirven rompimos a propósito el código: sacando el chequeo de entrada ya usada fallaron tres tests, y sumando cero en lugar del monto fallaron dos.

### Qué aprendimos y qué queda pendiente

- Mover una regla al log la hace sobrevivir a la caída del líder, pero cada validación pasa ahora por replicación con quórum. Es más lenta que validar en memoria en un servidor aparte. Lo que se paga por la consistencia es latencia y no se midió todavía.
- Una entrada mal escrita responde hoy `ERR COMANDO_INVALIDO`, como cualquier comando que no se entiende. El código `PEDIDO_INVALIDO` que se había propuesto no se acordó con el resto del grupo.
- No agregamos un test del cluster completo que valide una entrada, tire abajo al líder y la valide de nuevo. La propiedad se cubre con el test de la réplica, pero conviene sumar el de punta a punta si da el tiempo.
- Un cargo más nuevo avisa que `validacion_ingreso` declara una dependencia (`common`) que no usa. Es un aviso, no frena nada, y se deja para un commit aparte.

## Paso 16 – Atención de clientes asíncrona (Tokio) frente a hilo por conexión y pool

La consigna pide comparar al menos dos formas de atender sockets con las mismas métricas. El nodo ya tenía dos: un hilo por conexión y un pool de hilos fijo. En este paso sumamos una tercera, un runtime asíncrono con Tokio (que vimos en clase), detrás del mismo flag `--atencion`, y la medimos con 1.000 y 10.000 conexiones abiertas a la vez.

### Archivos

- `nodo/src/estrategia_atencion.rs`: variante `Async`, que se pide con `--atencion async`.
- `nodo/src/servidor_clientes.rs`: la rama asíncrona. Un runtime multihilo de Tokio acepta conexiones y lanza una tarea por conexión. También cambiamos `thread::spawn` por `thread::Builder::spawn` en la estrategia de hilo por conexión: si el sistema no puede crear más hilos, descarta esa conexión y el nodo sigue vivo en vez de caerse.
- `nodo/Cargo.toml` y `carga_nodo/Cargo.toml`: dependencia de `tokio` (en el cliente de medición, solo como dependencia de desarrollo).
- `nodo/tests/atencion_conexiones.rs` (nuevo): nodo real como proceso, 300 conexiones abiertas a la vez con `hilo` y con `async`, todas responden; y un pool de 2 hilos que no atiende la tercera conexión hasta que se libera una.
- `nodo/tests/protocolo_clientes.rs`: el test del flag ahora acepta `async`.
- `carga_nodo/examples/benchmark_conexiones.rs` (nuevo): levanta un nodo por estrategia, abre N conexiones y las deja ociosas, y después cada una manda 5 `PING`, uno por segundo. Mide memoria extra, hilos y CPU del proceso del nodo, y la latencia de los `PING` respondidos.

### Qué hace cada parte y por qué

- **Aceptar y leer es asíncrono.** Una conexión ociosa es una tarea de Tokio, que cuesta unos KiB, y no un hilo del sistema con su pila.
- **Las escrituras van a `spawn_blocking`.** Reservar, comprar, cancelar y validar bloquean (candados, canales y sockets a los servicios externos). Si corrieran en los hilos de trabajo del runtime, unas pocas compras lentas lo dejarían sin hilos para el resto. Las lecturas (`PING`, `EVENTOS`, `ANALYTICS`) toman el candado del estado un instante y se responden en la misma tarea.
- **El resto del nodo no cambia.** `procesar` es el mismo para las tres estrategias, así que la comparación mide solo cómo se reparten las conexiones.
- **El cliente del benchmark también es asíncrono**, para abrir 10.000 conexiones sin 10.000 hilos propios que falsearan la medición.

### Resultados (`--release`, 12 núcleos, Windows, un nodo)

| Estrategia | Conexiones | Respondió | Memoria extra | Hilos del nodo | CPU del nodo | p50 | p99 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| hilo por conexión | 1.000 | 100% | 28,0 MiB | 1.011 | 1,2 s | 0,70 ms | 1,95 ms |
| pool de 8 hilos | 1.000 | 3,1% | 0,5 MiB | 19 | 0,8 s | 0,42 ms | 2,4 s (espera máxima) |
| async (Tokio) | 1.000 | 100% | 9,9 MiB | 19 | 1,7 s | 0,93 ms | 1,68 ms |
| hilo por conexión | 10.000 | 100% | 274,7 MiB | 10.011 | 11,0 s | 3,03 ms | 14,62 ms |
| pool de 8 hilos | 10.000 | 0,3% | 4,6 MiB | 19 | 2,4 s | 0,55 ms | 2,9 s (espera máxima) |
| async (Tokio) | 10.000 | 100% | 97,2 MiB | 16 | 9,2 s | 3,43 ms | 27,00 ms |

En las filas del pool, el p50 y el p99 son solo de los pocos `PING` que se respondieron. El resto esperó hasta el límite de 3 s sin respuesta.

### Qué aprendimos

- **Memoria y hilos: gana `async`.** Con 10.000 conexiones usa 97 MiB contra 275 MiB (unos 10 KiB por conexión contra unos 28 KiB) y tiene 16 hilos contra más de 10.000. Lo que cambia es el costo de una conexión ociosa: deja de ser un hilo con su pila.
- **Latencia y CPU: no gana `async` con este trabajo.** Con 10.000 conexiones la CPU es parecida (9,2 s contra 11,0 s) y la latencia es peor (p50 3,43 contra 3,03 ms; p99 27,0 contra 14,6 ms). Un `PING` casi no hace trabajo, y pasar por el runtime cuesta más que despertar a un hilo propio que ya espera. Es el mismo patrón que vimos con el actor por puerta del paso 14. A 1.000 conexiones pasa lo mismo, aunque la diferencia es chica (p50 0,70 contra 0,93 ms).
- **El pool fijo falla con conexiones que no se cierran.** Con 8 hilos, las primeras 8 conexiones los ocupan mientras sigan abiertas y las demás esperan en la cola: respondió el 3,1% con 1.000 y el 0,3% con 10.000. Lo que se respondió fue de las conexiones que terminaron sus 5 `PING` y se cerraron, y así liberaron un hilo. Sirve solo si las conexiones son cortas o hay más hilos que conexiones simultáneas.
- **Cuándo conviene cada una.** Hilo por conexión alcanza para miles de conexiones y es lo más simple, pero a decenas de miles la memoria lo limita. `async` conviene cuando hay muchas conexiones ociosas (molinetes, clientes que mantienen la conexión abierta) y la memoria importa más que unos milisegundos de latencia. El pool es la peor opción para este protocolo, donde un cliente deja la conexión abierta y manda varios pedidos.

### Hallazgo: el primer benchmark comparaba mal

La primera corrida de 10.000 conexiones mostró que `pool` y `async` abrían solo 4.000 a 6.000 conexiones y `hilo` las 10.000. Parecía una diferencia entre estrategias, pero no lo era. Primero sospechamos que los puertos quedaban en `TIME_WAIT`; cerrar con RST no cambió las cifras, así que esa explicación era incompleta. Agregamos un diagnóstico de los fallos y apareció el error de Windows `10048` (dirección de socket ya en uso): el cliente se quedaba sin puertos temporales, unos 16.000, porque cada corrida de 10.000 conexiones los ocupa y Windows tarda minutos en liberarlos. `hilo` corría primero, con los puertos libres, y las que venían después encontraban pocos. La solución fue esperar 3 minutos entre corridas grandes. Con eso las tres estrategias abren las 10.000 conexiones. Lección: antes de comparar dos sistemas hay que comprobar que ambos recibieron la misma carga, y para eso hay que contar lo que no se pudo hacer, no solo lo que sí.

### Limitaciones

- El cliente y el nodo comparten los 12 núcleos de la misma computadora, así que parte de la latencia es el cliente compitiendo con el nodo.
- La carga es solo `PING` sobre conexiones ociosas. No medimos `async` con compras reales (que pasan por `spawn_blocking`, el pool de hilos bloqueantes de Tokio), ni con el cluster completo de tres nodos.
- Cada celda de la tabla es una sola corrida de 5 `PING` por conexión. Las cifras de memoria se repitieron muy parecido en las corridas anteriores (por ejemplo 97 MiB para `async` con 10.000), pero las latencias varían algo entre corridas (el p99 de `async` fue 21 y 27 ms).
- El pool de 8 hilos es el tamaño por defecto. No probamos otros tamaños.

## Paso 17 – Revisión contra el enunciado: estado de ingreso y un tipo por archivo

Con el código ya en `main`, revisamos el enunciado punto por punto. Aparecieron dos huecos que se arreglaban rápido.

### Qué faltaba y cómo se resolvió

- **Estado de ingreso en analytics.** El enunciado pide analytics "de las ventas, así como del estado de ingreso para los eventos en vivo". `ANALYTICS` solo devolvía entradas vendidas e ingresos. Ahora responde `OK entradas=<n> ingresos=<centavos> ingresados=<n>`. El estado replicado cuenta las entradas validadas por evento: el contador sube cuando se aplica un `VALIDAR` aceptado, así que una entrada repetida o inexistente no suma y el número sobrevive a la caída del líder. Test nuevo: `los_ingresados_se_cuentan_por_evento_y_una_sola_vez_por_entrada`.
- **Un tipo de dato por archivo.** Tres archivos nuestros tenían dos tipos: `Contadores` (analytics), `EnCurso` (reportes) y el pedido del actor (validación). Pasaron a `contadores.rs`, `en_curso.rs` y `pedido_validacion.rs`, visibles solo dentro de su crate (`pub(crate)`). Ningún archivo de `src` del repo tiene más de un tipo.
- **Linux.** El enunciado pide que funcione en Unix/Linux y trabajamos en Windows. Corrimos fmt, clippy y todos los tests de `main` en Linux y pasaron.

## Paso 18 – Reportes impositivos: diario de ventas y mensual de pagos por estado final

El enunciado pide "un proceso diario reportando todas las ventas concretadas, y un proceso mensual que totalice las operaciones realizadas con el procesador de pagos, agrupadas por su estado final". El reporte del paso 13 sumaba ventas por evento sin fechas y sin mirar cómo terminó cada pago, así que no alcanzaba.

### Archivos

- `nodo/src/operacion.rs` y `pedido.rs`: `COBRANDO` y `CONFIRMAR` llevan el instante en que el líder los registró (`en_ms`). Ejemplo: `CONFIRMAR 12 1795435200000`.
- `reportes/src/fecha.rs` y `mes.rs`: día y mes del calendario en UTC, calculados sin crates externos con el algoritmo de días civiles de Howard Hinnant.
- `reportes/src/reporte_diario.rs` (con `venta_concretada.rs` y `reserva_en_log.rs`): las ventas confirmadas de un día.
- `reportes/src/reporte_pagos.rs` (con `estado_pago.rs`, `total_pagos.rs` y `pago_en_log.rs`): los cobros de un mes por estado final.
- `reportes/src/main.rs`: `reporte_log diario <log> [AAAA-MM-DD]` y `reporte_log mensual <log> [AAAA-MM]`.
- `reportes/tests/reportes_impositivos.rs` (nuevo): 5 tests, uno de ellos corre el proceso `reporte_log` sobre un log en disco.

### Qué hace cada parte y por qué

- **La fecha la fija el líder y va en el log.** Para filtrar por día o por mes hace falta saber cuándo pasó cada cosa. Si cada nodo anotara su propia hora, dos réplicas podrían dar reportes distintos. Por eso el líder decide el instante al decidir la operación, igual que el vencimiento de una reserva, y todas las réplicas tienen la misma fecha. El costo: el formato del log cambió, y un log en disco anterior a este paso no se puede volver a leer.
- **Venta concretada = `CONFIRMAR` en el log.** Es el momento en que la compra está cobrada y la entrada enviada. El reporte diario la cuenta el día de su confirmación, no el de la reserva ni el del cobro.
- **Estado final de un pago.** El reporte mensual sigue cada `COBRANDO` hasta su última operación: `APROBADO` (confirmada), `APROBADO_SIN_ENTREGAR` (cobrada sin mail todavía), `RECHAZADO` (liberada por rechazo) o `PENDIENTE` (sin respuesta del procesador). Un cobro cuenta en el mes en que se pidió, aunque el resultado llegue después, así cada operación con el procesador se cuenta una sola vez. Una reserva que venció o se canceló sin cobrar no es una operación con el procesador y no aparece.
- **Proceso aparte, programado con `cron`.** Es la alternativa que ganó en el paso 13: no le quita tiempo a las compras. Sin fecha, el diario reporta el día anterior y el mensual el mes anterior, para correrlos pasada la medianoche. Ejemplo: `5 0 * * * reporte_log diario datos/nodo-1.log`.

### Tests que detectan errores

Los tests prueban los bordes de día y de mes (el último milisegundo del día anterior no entra, el primero de diciembre no es de noviembre), un año bisiesto y que una venta cobrada un día y confirmada al siguiente cuente en el día de la confirmación. También que el mensual agrupe bien los cuatro estados y deje afuera los cobros de otros meses y las reservas vencidas sin cobro.
