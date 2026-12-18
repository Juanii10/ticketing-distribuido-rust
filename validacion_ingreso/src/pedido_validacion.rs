//! Mensaje que recibe el actor de una puerta.

use crate::resultado_validacion::ResultadoValidacion;
use tokio::sync::oneshot;

/// Un pedido de validación y el canal por el que el actor devuelve la respuesta. El canal es de
/// Tokio para que una tarea del servidor pueda esperar la respuesta con `.await`; un hilo común
/// la espera con `blocking_recv`.
pub(crate) struct PedidoValidacion {
    /// Entrada que se quiere validar.
    pub(crate) entrada_id: String,
    /// Dónde responde el actor.
    pub(crate) respuesta: oneshot::Sender<ResultadoValidacion>,
}
