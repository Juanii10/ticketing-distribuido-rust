//! Por qué se liberó una reserva. Queda en el log para poder responderle lo mismo al cliente.

use std::fmt;

/// Motivo por el que una reserva se canceló y sus asientos volvieron a estar libres.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MotivoLiberacion {
    /// Se cumplió su duración sin que la compraran.
    Vencio,
    /// La compra se abortó: pagos o mail dijeron que no podían, o no contestaron a tiempo.
    Rechazado,
    /// El cliente la canceló.
    Cancelado,
}

impl MotivoLiberacion {
    /// Parsea el motivo tal como va en el log.
    pub fn parsear(texto: &str) -> Result<MotivoLiberacion, String> {
        match texto {
            "VENCIO" => Ok(MotivoLiberacion::Vencio),
            "RECHAZADO" => Ok(MotivoLiberacion::Rechazado),
            "CANCELADO" => Ok(MotivoLiberacion::Cancelado),
            otro => Err(format!("motivo desconocido: {otro}")),
        }
    }
}

impl fmt::Display for MotivoLiberacion {
    /// Escribe el motivo como va en el log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let texto = match self {
            MotivoLiberacion::Vencio => "VENCIO",
            MotivoLiberacion::Rechazado => "RECHAZADO",
            MotivoLiberacion::Cancelado => "CANCELADO",
        };
        write!(f, "{texto}")
    }
}
