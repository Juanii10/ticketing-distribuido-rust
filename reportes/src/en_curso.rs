//! Lo que el agregador sabe de una reserva mientras la compra no termina.

/// Lo que se sabe de una reserva hasta que se confirma o se libera.
pub(crate) struct EnCurso {
    /// Evento al que pertenece.
    pub(crate) evento: u32,
    /// Asientos reservados.
    pub(crate) entradas: u64,
    /// Monto, desde que empieza la compra.
    pub(crate) monto: u64,
}
