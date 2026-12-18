//!Estado de un asiento a lo largo del proceso de compra

use crate::reserva_id::ReservaId;

///Estado de un asiento de un evento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EstadoAsiento {
    ///Nadie lo reservo ni lo compro
    Libre,
    ///Esta reservado esperando el pago
    Reservado(ReservaId),
    ///Ya esta asignado a una persona
    Vendido,
}

impl EstadoAsiento {
    /// Indica si el asiento puede reservarse ahora
    pub fn esta_libre(&self) -> bool {
        matches!(self, EstadoAsiento::Libre)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_libre_esta_libre() {
        assert!(EstadoAsiento::Libre.esta_libre());
        assert!(!EstadoAsiento::Reservado(ReservaId(1)).esta_libre());
        assert!(!EstadoAsiento::Vendido.esta_libre());
    }
}
