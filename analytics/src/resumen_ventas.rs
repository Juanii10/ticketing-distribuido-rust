//! Lo que responde `ANALYTICS` para un evento.

/// Ventas e ingresos acumulados de un evento.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ResumenVentas {
    /// Entradas vendidas, una por asiento.
    pub entradas: u64,
    /// Ingresos acumulados, en centavos.
    pub ingresos: u64,
}

impl ResumenVentas {
    /// La línea de respuesta del protocolo: `OK entradas=<n> ingresos=<centavos>`.
    pub fn respuesta(&self) -> String {
        format!("OK entradas={} ingresos={}", self.entradas, self.ingresos)
    }
}
