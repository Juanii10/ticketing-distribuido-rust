//! Una reserva de asientos y el punto de la compra en el que está.

use crate::estado_reserva::EstadoReserva;
use crate::pago::Pago;
use inventario::asiento_id::AsientoId;

/// Reserva de asientos de un evento. El id es el número de secuencia de su `RESERVAR` en el log.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Reserva {
    /// Evento al que pertenecen los asientos.
    pub evento: u32,
    /// Cuánto dura sin comprar, en milisegundos. Viene en la entrada que la creó. Cuándo se
    /// cumple lo sabe solo el líder, que la cuenta con su reloj.
    pub duracion_ms: u64,
    /// Asientos retenidos.
    pub asientos: Vec<AsientoId>,
    /// Punto de la compra en el que está.
    pub estado: EstadoReserva,
    /// Datos de la compra, desde que llegó `COMPRAR`.
    pub pago: Option<Pago>,
    /// Si la compra ya se decidió, por el commit o por el abort, y todavía no está anotado que
    /// terminó: falta que pagos y mail contesten que hicieron efectiva la decisión.
    pub falta_terminar: bool,
}

impl Reserva {
    /// Id de la entrada de cada asiento de la reserva `id`: una por asiento, derivada del id de
    /// la reserva y del asiento, así cualquier nodo la reconstruye sin generar nada.
    pub fn entradas(&self, id: u64) -> Vec<String> {
        self.asientos
            .iter()
            .map(|asiento| format!("{id}-{asiento}"))
            .collect()
    }
}
