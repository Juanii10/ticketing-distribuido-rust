//! Lo que le puede pasar a un nodo. Con el estado en que está, cada evento decide qué acciones
//! toma.

use crate::comando::Comando;
use crate::mensaje_nodo::MensajeNodo;
use crate::pedido::Pedido;
use crate::respuesta_nodo::RespuestaNodo;

/// Evento que procesa la máquina de estados del nodo.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EventoNodo {
    /// Pasó un rato. El nodo mira si toca un latido o si venció alguna espera.
    Tic,
    /// Llegó un mensaje de otro nodo. Entre las acciones que resultan hay una sola respuesta.
    Mensaje(MensajeNodo),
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
        /// Número con el que quien llama reconoce después la respuesta.
        id: u64,
        /// El comando.
        comando: Comando,
    },
    /// El propio nodo pide una escritura: un paso de una compra o el vencimiento de una reserva.
    Pedido {
        /// Número con el que quien llama reconoce después la respuesta.
        id: u64,
        /// La escritura pedida.
        pedido: Pedido,
    },
}
