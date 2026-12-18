//! Lo que el reporte diario sabe de una reserva mientras recorre el log.

/// Evento, entradas y monto de una reserva, hasta que se confirma.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct ReservaEnLog {
    /// Evento.
    pub(crate) evento: u32,
    /// Entradas, una por asiento.
    pub(crate) entradas: u64,
    /// Monto, desde que empieza la compra.
    pub(crate) monto: u64,
}
