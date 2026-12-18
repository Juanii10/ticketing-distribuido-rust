//! Una venta concretada, tal como la lista el reporte diario.

/// Una compra confirmada. La venta vale desde el commit, aunque falte cobrarla o enviar las
/// entradas.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VentaConcretada {
    /// Reserva con la que se compró.
    pub reserva: u64,
    /// Evento.
    pub evento: u32,
    /// Cantidad de entradas, una por asiento.
    pub entradas: u64,
    /// Monto de la compra, en centavos.
    pub monto: u64,
    /// Instante de la confirmación, en milisegundos UNIX.
    pub en_ms: u64,
}
