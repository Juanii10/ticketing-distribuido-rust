//! Lo que le llega al actor del nodo. Las tareas del proceso no comparten el estado: le hablan
//! al actor dejándole uno de estos mensajes en el buzón, y las que esperan algo mandan también
//! el canal por donde vuelve la respuesta.

use nodo::comando::Comando;
use nodo::mensaje_nodo::MensajeNodo;
use nodo::pedido::Pedido;
use nodo::reserva::Reserva;
use nodo::respuesta::Respuesta;
use nodo::respuesta_nodo::RespuestaNodo;
use tokio::sync::oneshot;

/// Mensaje para el actor del nodo.
pub enum Correo {
    /// Pasó un rato. Lo manda el reloj.
    Tic,
    /// Llegó un mensaje de otro nodo.
    Mensaje {
        /// El mensaje.
        mensaje: MensajeNodo,
        /// Por dónde se le contesta a ese nodo.
        responder: oneshot::Sender<RespuestaNodo>,
    },
    /// Se resolvió un mensaje que este nodo le había mandado a otro.
    Respuesta {
        /// A quién se le había mandado.
        de: u32,
        /// El mensaje que se le había mandado.
        mensaje: MensajeNodo,
        /// Lo que contestó, o `None` si no se pudo entregar o venció la espera.
        respuesta: Option<RespuestaNodo>,
    },
    /// Llegó un comando de un cliente.
    Comando {
        /// El comando.
        comando: Comando,
        /// Por dónde se le contesta al cliente.
        responder: oneshot::Sender<Respuesta>,
    },
    /// El propio nodo pide una escritura: un paso de una compra o el vencimiento de una reserva.
    Pedido {
        /// La escritura pedida.
        pedido: Pedido,
        /// Por dónde se contesta.
        responder: oneshot::Sender<Respuesta>,
    },
    /// Quien lleva adelante una compra pide cómo está la reserva.
    Reserva {
        /// Id de la reserva.
        id: u64,
        /// Por dónde va la reserva, o la respuesta para el cliente si este nodo no atiende.
        responder: oneshot::Sender<Result<Reserva, Respuesta>>,
    },
    /// Quien retoma lo pendiente pide las reservas vencidas y las compras a medio hacer.
    PorRetomar {
        /// Por dónde van: primero las vencidas y después las compras sin terminar.
        responder: oneshot::Sender<(Vec<u64>, Vec<u64>)>,
    },
}
