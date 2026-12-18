//! Cantidad y monto de un grupo de pagos.

/// Totales de los pagos que terminaron en un mismo estado.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TotalPagos {
    /// Cantidad de operaciones.
    pub cantidad: u64,
    /// Suma de los montos, en centavos.
    pub monto: u64,
}
