# PROMPTS.md

Registro del uso de IA de cada integrante sobre su parte del trabajo.

## Juan Ignacio Darsaut

### Reglas de trabajo con la IA
Paso a paso: no uso un agente IA como claude code o codex para tener que ser yo quien modifica los archivos a mano directamente desde el IDE,
lo que por experiencia previa en mi trabajo real, me permite entender mejor que es lo que estoy haciendo, en que archivo lo hago y que hace cada cosa,
despues de copiarlo lo valido con `cargo fmt`, `cargo clippy -D warnings` y `cargo test` antes de seguir.

### 1. Reparto y arquitectura
**Prompt:** Copie el enunciado junto con el siguiente prompt: Somos estudiantes de ingenieria informatica y tenemos que armar un backend de reserva de asientos
para eventos utilizando Rust. Luego de leer el enunciado dame ideas de como podemos dividirnos el trabajo para entre los 3 integrantes del grupo, tener 
mas o menos la misma carga de trabajo.

### 2. Modelos de dominio
**Prompt:** Ahora pasemos con mi parte, vayamos paso a paso, explicando todo de una manera detallada y con documentacion clara. No des nada por sabido, pasame el codigo
explicado y yo lo analizo y si noto algun error lo revisamos y luego lo copio en el IDE.

**Resultado:** AsientoId, EstadoAsiento, ReservaId, ErrorInventario, Zona y Evento con reservar, confirmar, liberar y sugerir.

**Errores que encontre yo y modifique:**
- No agrego `inventario` a los `members` del `Cargo.toml` del workspace.
- En un principio se modelo el cambio de estado en `estado_asiento.rs` con u64 pero me di cuenta que podia traer problemas por lo que decidi cambiarlo por un nuevo tipo
de dato `ReservaId`.
- Documentacion mas explayada sobre cada una de las funciones.

## Melina Callebaut

### Reglas de trabajo con la IA
Usé un asistente de IA con acceso al repositorio. Primero discutíamos cada parte en palabras: qué resuelve de la consigna, qué alternativas hay y por qué elegir una. Después el asistente escribía el código. Antes de cada commit leía el diff y le pedía que me explicara cada archivo, y lo validaba con `cargo fmt`, `cargo clippy -D warnings` y `cargo test`.

### 1. Diseño del cluster
**Prompt:** Discutimos las alternativas para replicar el estado entre nodos. Le planteé que una foto del estado puede llegar desactualizada y no dice en qué paso de la compra quedó cada reserva. En cambio, con el log, un líder nuevo sabe que hubo una operación con su id y puede consultarle al servicio de pagos qué se cobró. Para el caso en que queda un solo nodo, le pedí evaluar si se podía evitar levantando otro y, si no, qué hacer.

**Resultado:** un log replicado en lugar de fotos del estado, la compra como máquina de estados con llamadas idempotentes por id y, si queda un solo nodo, que deje de aceptar escrituras.

### 2. Implementación del nodo
**Prompt:** Le pedí implementar el nodo por bloques a partir del diseño, cada uno en su PR, con commits que compilen y pasen los tests por separado.

**Resultado:** el crate `nodo` en nueve PRs, desde el latido hasta el test de failover y los scripts de medición.

**Errores corregidos:**
- El plan recortado elegía líder por menor id. Así, un nodo atrasado podía ganar y perder una compra confirmada. Se volvió al criterio de mi diseño original: log más largo y, a igual largo, menor id.
- La fórmula de la época hacía que el último nodo colisionara con la ronda siguiente.
- Las mediciones mostraron que una réplica congelada frenaba cada escritura casi un segundo y provocaba elecciones falsas. Se pasó a replicar y latir en paralelo por réplica.

### 3. Revisión contra la consigna
**Prompt:** Antes de estudiar para la defensa, le pedí revisar el trabajo en profundidad contra la consigna y probar de forma exhaustiva los escenarios de concurrencia que el sistema tiene que soportar, para arreglar lo que apareciera primero.

**Resultado:** un arnés que levanta el cluster real, mata o congela nodos y verifica los invariantes. Los cambios que tocaban el área de Juan Ignacio fueron como PR a su rama.

**Errores corregidos:**
- El líder reutilizaba una secuencia sin confirmar y los logs divergían.
- Una réplica que despertaba se hacía líder con un log atrasado.
- `CANCELAR` se aceptaba durante el cobro.

### 4. Presentación
**Prompt:** Le pedí una presentación corta, acorde a la consigna, que evidencie con diagramas las decisiones tomadas.

**Corrección:** la presentación citaba mediciones del cluster que no estaban en el repo. Las subí.
