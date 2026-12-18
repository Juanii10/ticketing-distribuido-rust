//! El contrato común de las dos formas de llevar las analytics.

use crate::resumen_ventas::ResumenVentas;
use crate::venta::Venta;

/// Registra ventas confirmadas y responde cuánto se vendió de cada evento.
/// Se comparte entre hilos, así que ambas operaciones usan `&self`.
pub trait Analytics: Send + Sync {
    /// Anota una venta confirmada.
    fn registrar(&self, venta: Venta);

    /// Ventas e ingresos de un evento; vacío si el evento no tuvo ventas.
    fn consultar(&self, evento: u32) -> ResumenVentas;
}
