//! Una entrada del log tal como se guarda en disco: la secuencia, la época en la que se aplicó
//! y la operación.

use crate::operacion::Operacion;

/// Entrada del log de un nodo.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EntradaLog {
    /// Número de secuencia.
    pub seq: u64,
    /// Época en la que el nodo la aplicó.
    pub epoca: u64,
    /// Operación aplicada.
    pub operacion: Operacion,
}
