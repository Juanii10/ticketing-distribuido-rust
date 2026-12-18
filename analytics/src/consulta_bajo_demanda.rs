//! Alternativa 2: guardar cada venta y sumar recién cuando alguien consulta.

use crate::analytics::Analytics;
use crate::resumen_ventas::ResumenVentas;
use crate::venta::Venta;
use std::sync::Mutex;

/// Registrar agrega la venta a una lista y consultar la recorre entera, así que el dato
/// siempre es exacto pero el costo de consultar crece con la cantidad de ventas.
#[derive(Default)]
pub struct ConsultaBajoDemanda {
    /// Todas las ventas, en el orden en que se registraron.
    ventas: Mutex<Vec<Venta>>,
}

impl ConsultaBajoDemanda {
    /// Lista de ventas vacía.
    pub fn nuevo() -> Self {
        Self::default()
    }
}

impl Analytics for ConsultaBajoDemanda {
    fn registrar(&self, venta: Venta) {
        self.ventas.lock().unwrap().push(venta);
    }

    fn consultar(&self, evento: u32) -> ResumenVentas {
        let ventas = self.ventas.lock().unwrap();
        ventas
            .iter()
            .filter(|v| v.evento == evento)
            .fold(ResumenVentas::default(), |acc, v| ResumenVentas {
                entradas: acc.entradas + v.entradas,
                ingresos: acc.ingresos + v.monto,
            })
    }
}
