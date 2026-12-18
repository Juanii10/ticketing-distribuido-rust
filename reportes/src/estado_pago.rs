//! Estado final de una operación con el procesador de pagos, según lo que quedó en el log.

use std::fmt;

/// Cómo terminó un cobro. El orden es el de las líneas del reporte mensual.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum EstadoPago {
    /// La compra se confirmó y terminó: cobrada y con las entradas enviadas.
    Aprobado,
    /// La compra se confirmó, pero todavía falta que pagos cobre o que mail envíe.
    AprobadoSinTerminar,
    /// La compra se abortó: no se cobró nada.
    Rechazado,
    /// La compra empezó y todavía no se decidió.
    Pendiente,
}

impl fmt::Display for EstadoPago {
    /// Escribe el estado como va en el reporte.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let texto = match self {
            EstadoPago::Aprobado => "APROBADO",
            EstadoPago::AprobadoSinTerminar => "APROBADO_SIN_TERMINAR",
            EstadoPago::Rechazado => "RECHAZADO",
            EstadoPago::Pendiente => "PENDIENTE",
        };
        write!(f, "{texto}")
    }
}
