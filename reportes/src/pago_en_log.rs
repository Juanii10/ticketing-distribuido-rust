//! Lo que el reporte mensual sabe de un cobro mientras recorre el log.

use crate::estado_pago::EstadoPago;

/// Un cobro registrado en el log y el último estado en que se lo vio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct PagoEnLog {
    /// Instante en que se registró el cobro, en milisegundos UNIX.
    pub(crate) en_ms: u64,
    /// Monto, en centavos.
    pub(crate) monto: u64,
    /// Estado hasta ahora.
    pub(crate) estado: EstadoPago,
}
