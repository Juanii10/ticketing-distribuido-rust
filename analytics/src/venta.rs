//! Una venta confirmada, tal como la ve analytics.

/// Venta confirmada de un evento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Venta {
    /// Evento al que pertenecen las entradas.
    pub evento: u32,
    /// Cantidad de entradas vendidas.
    pub entradas: u64,
    /// Monto cobrado, en centavos.
    pub monto: u64,
}
