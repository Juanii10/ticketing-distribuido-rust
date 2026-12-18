//! Resultado de evaluar un pedido de escritura contra el estado actual.

use crate::operacion::Operacion;
use crate::respuesta::Respuesta;

/// Lo que el hilo escritor hace con un pedido.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Decision {
    /// Hay que escribir esta operación en el log y responder con el resultado.
    Escribir(Operacion),
    /// No se escribe nada; se responde esto directamente.
    Responder(Respuesta),
}
