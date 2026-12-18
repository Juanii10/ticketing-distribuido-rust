//! Motivos por los que una entrada del log no se puede aplicar sobre el estado replicado.
//! Si pasa en una réplica es una divergencia respecto del líder, no un caso normal.

use crate::entrada_id::EntradaId;
use crate::estado_reserva::EstadoReserva;
use inventario::error_inventario::ErrorInventario;
use std::fmt;

/// Error al aplicar una operación del log.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ErrorAplicar {
    /// El evento no está en el catálogo.
    EventoInexistente(u32),
    /// Ya hay una reserva con ese id.
    ReservaYaExiste(u64),
    /// No hay ninguna reserva con ese id.
    ReservaInexistente(u64),
    /// La reserva está en un estado desde el que esa transición no es válida.
    EstadoInvalido {
        /// Reserva afectada.
        reserva: u64,
        /// Estado en el que estaba.
        estado: EstadoReserva,
    },
    /// Otra reserva ya se creó con ese id de pedido.
    PedidoRepetido(String),
    /// Otra reserva ya usó ese `operacion_id`.
    OperacionRepetida(String),
    /// La entrada no es la siguiente a la última aplicada.
    SecuenciaFueraDeOrden {
        /// Secuencia que se esperaba.
        esperada: u64,
        /// Secuencia que llegó.
        recibida: u64,
    },
    /// La entrada no existe: la reserva no está confirmada o no incluye ese asiento.
    EntradaInexistente(EntradaId),
    /// La entrada ya se usó para ingresar.
    EntradaYaUsada(EntradaId),
    /// El inventario rechazó el cambio sobre los asientos.
    Inventario(ErrorInventario),
}

impl From<ErrorInventario> for ErrorAplicar {
    fn from(error: ErrorInventario) -> Self {
        ErrorAplicar::Inventario(error)
    }
}

impl fmt::Display for ErrorAplicar {
    /// Describe el error en una línea, sin saltos, para que entre en una respuesta del protocolo.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorAplicar::EventoInexistente(id) => write!(f, "evento {id} inexistente"),
            ErrorAplicar::ReservaYaExiste(id) => write!(f, "reserva {id} ya existe"),
            ErrorAplicar::ReservaInexistente(id) => write!(f, "reserva {id} inexistente"),
            ErrorAplicar::EstadoInvalido { reserva, estado } => {
                write!(f, "reserva {reserva} en estado {estado}")
            }
            ErrorAplicar::PedidoRepetido(id) => write!(f, "pedido {id} repetido"),
            ErrorAplicar::OperacionRepetida(id) => write!(f, "operacion {id} repetida"),
            ErrorAplicar::SecuenciaFueraDeOrden { esperada, recibida } => {
                write!(
                    f,
                    "secuencia {recibida} fuera de orden, se esperaba {esperada}"
                )
            }
            ErrorAplicar::EntradaInexistente(entrada) => write!(f, "entrada {entrada} inexistente"),
            ErrorAplicar::EntradaYaUsada(entrada) => write!(f, "entrada {entrada} ya usada"),
            ErrorAplicar::Inventario(error) => write!(f, "inventario: {error:?}"),
        }
    }
}
