//! Un nodo del cluster simulado: la máquina de estados y su disco.

use crate::en_vuelo::EnVuelo;
use nodo::estado_nodo::EstadoNodo;
use nodo::linea_log::LineaLog;

/// Un nodo simulado.
pub struct NodoSimulado {
    /// La máquina de estados, o `None` si el nodo está caído.
    pub estado: Option<EstadoNodo>,
    /// Las líneas que escribió en su archivo de log, en orden.
    pub archivo: Vec<LineaLog>,
    /// Cuántas de esas líneas ya están en el disco. Las que siguen se escribieron sin esperar
    /// al disco y se pierden si se corta la luz.
    pub en_disco: usize,
    /// Si el proceso está detenido: no le llegan los tics ni lee lo que le mandan.
    pub pausado: bool,
    /// Lo que le llegó mientras estaba detenido. Lo lee cuando se reanuda.
    pub buzon: Vec<EnVuelo>,
}
