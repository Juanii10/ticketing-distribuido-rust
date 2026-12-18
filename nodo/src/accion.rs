//! Lo que el nodo decide hacer ante un evento. La máquina de estados no escribe en disco ni
//! habla por la red: devuelve estas acciones y quien la corre las ejecuta.

use crate::linea_log::LineaLog;
use crate::mensaje_nodo::MensajeNodo;
use crate::respuesta::Respuesta;
use crate::respuesta_nodo::RespuestaNodo;

/// Acción que resulta de procesar un evento. Se ejecutan en el orden en que vienen: por ejemplo,
/// una entrada se anota antes de contestar por ella.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Accion {
    /// Agregar estas líneas al log en disco. Con `esperar_disco`, la acción siguiente no se
    /// ejecuta hasta que estén en el disco.
    Anotar {
        /// Líneas a agregar, en orden.
        lineas: Vec<LineaLog>,
        /// Si hay que esperar al disco antes de seguir.
        esperar_disco: bool,
    },
    /// Mandarle un mensaje a otro nodo. Cuando conteste, o cuando venza la espera, vuelve como un
    /// evento `Respuesta`.
    Enviar {
        /// Id del destinatario.
        a: u32,
        /// El mensaje.
        mensaje: MensajeNodo,
    },
    /// Contestarle al nodo que mandó el mensaje que se está procesando.
    ContestarNodo(RespuestaNodo),
    /// Contestar el comando o el pedido que entró con ese número.
    Responder {
        /// Número con el que entró.
        id: u64,
        /// La respuesta.
        respuesta: Respuesta,
    },
    /// Dejar escrito algo que le importa a quien opera el nodo: un cambio de rol o de
    /// coordinador.
    Avisar(String),
    /// Terminar el proceso: el nodo encontró algo que no puede pasar si el protocolo se cumple,
    /// y seguir sería peor que detenerse.
    Detener(String),
}
