//! Lo que viaja por la red simulada.

use nodo::mensaje_nodo::MensajeNodo;
use nodo::respuesta_nodo::RespuestaNodo;

/// Algo que salió de un nodo y todavía no le llegó al otro.
#[derive(Clone, Debug)]
pub enum EnVuelo {
    /// Un mensaje.
    Ida {
        /// Quién lo manda.
        de: u32,
        /// A quién.
        a: u32,
        /// El mensaje.
        mensaje: MensajeNodo,
    },
    /// Lo que le vuelve a quien mandó un mensaje: la respuesta, o el aviso de que no la hay.
    Vuelta {
        /// A quién se le había mandado el mensaje.
        de: u32,
        /// Quién lo había mandado, que es quien recibe esto.
        a: u32,
        /// El mensaje que se había mandado.
        mensaje: MensajeNodo,
        /// La respuesta, o `None` si el mensaje no llegó o nadie contestó.
        respuesta: Option<RespuestaNodo>,
        /// Momento a partir del cual puede llegar. Una respuesta llega enseguida; que no hubo
        /// respuesta se sabe recién cuando vence la espera.
        desde: u64,
    },
}
