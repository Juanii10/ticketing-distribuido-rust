//! Nodo del cluster de ticketing: configuración, protocolo con clientes y entre nodos, log de
//! operaciones, el estado que todos los nodos replican y la máquina de estados que decide qué
//! hace un nodo ante cada evento. El proceso que la corre, con la red y el disco, es el binario.

pub mod accion;
pub mod archivo_eventos;
pub mod comando;
pub mod config;
pub mod decision;
pub mod direccion_nodo;
pub mod entrada_id;
pub mod entrada_log;
pub mod error_aplicar;
pub mod escritura_pendiente;
pub mod estado_nodo;
pub mod estado_replicado;
pub mod estado_reserva;
pub mod estrategia_sincronizacion;
pub mod evento_nodo;
pub mod instante;
pub mod liderazgo;
pub mod linea_log;
pub mod log_disco;
pub mod log_nodo;
pub mod mensaje_nodo;
pub mod motivo_liberacion;
pub mod operacion;
pub mod pago;
pub mod pedido;
pub mod pedido_en_cola;
pub mod prioridad;
pub mod progreso_replica;
pub mod recepcion;
pub mod reserva;
pub mod respuesta;
pub mod respuesta_externa;
pub mod respuesta_nodo;
pub mod resumen_evento;
pub mod rol;
pub mod traza;
