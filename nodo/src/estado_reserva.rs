//! Estados por los que pasa una reserva desde que se eligen los asientos hasta que la compra
//! termina o los asientos se liberan.

use crate::motivo_liberacion::MotivoLiberacion;
use std::fmt;

/// Estado de una reserva. Cada transición es una entrada del log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EstadoReserva {
    /// Los asientos están retenidos a la espera de `COMPRAR`. Puede vencer o cancelarse.
    Reservada,
    /// Empezó la compra: es la fase 1, en la que se les pregunta a pagos y a mail si pueden. Ya
    /// no vence ni se cancela.
    Preparando,
    /// La venta está hecha: es el commit de la compra. Falta que pagos cobre y que mail envíe.
    Confirmada,
    /// Pagos cobró y mail envió. No queda nada pendiente.
    Terminada,
    /// Los asientos se liberaron por el motivo indicado.
    Cancelada(MotivoLiberacion),
}

impl EstadoReserva {
    /// Si ya se sabe cómo termina la reserva: vendida o con los asientos liberados.
    pub fn decidida(&self) -> bool {
        !matches!(self, EstadoReserva::Reservada | EstadoReserva::Preparando)
    }

    /// Si la venta está hecha, haya terminado o no el cobro y el envío.
    pub fn vendida(&self) -> bool {
        matches!(self, EstadoReserva::Confirmada | EstadoReserva::Terminada)
    }

    /// Si hay una compra empezada a la que le falta algo: decidirse, o cobrar y enviar.
    pub fn esta_pendiente(&self) -> bool {
        matches!(self, EstadoReserva::Preparando | EstadoReserva::Confirmada)
    }
}

impl fmt::Display for EstadoReserva {
    /// Escribe el estado como se le informa al cliente.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EstadoReserva::Reservada => write!(f, "RESERVADA"),
            EstadoReserva::Preparando => write!(f, "PREPARANDO"),
            EstadoReserva::Confirmada => write!(f, "CONFIRMADA"),
            EstadoReserva::Terminada => write!(f, "TERMINADA"),
            EstadoReserva::Cancelada(motivo) => write!(f, "CANCELADA {motivo}"),
        }
    }
}
