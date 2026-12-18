//! El resultado de un reporte: lo vendido en cada evento.

use analytics::resumen_ventas::ResumenVentas;
use std::collections::BTreeMap;

/// Ventas confirmadas e ingresos por evento, en orden de id de evento.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Reporte {
    /// Totales de cada evento que tuvo al menos una venta.
    pub por_evento: BTreeMap<u32, ResumenVentas>,
}

impl Reporte {
    /// Una línea por evento: `evento=<id> entradas=<n> ingresos=<centavos>`.
    pub fn texto(&self) -> String {
        self.por_evento
            .iter()
            .map(|(evento, r)| {
                format!(
                    "evento={evento} entradas={} ingresos={}\n",
                    r.entradas, r.ingresos
                )
            })
            .collect()
    }
}
