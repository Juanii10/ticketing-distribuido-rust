//! Los eventos externos a los que reacciona un nodo.

use crate::alarma::Alarma;

/// Evento externo que recibe un nodo, con mensajes de tipo `M`. Son los de la clase de ambientes
/// distribuidos: llegada de un mensaje, alarma del reloj e impulso espontáneo.
#[derive(Clone, Debug)]
pub enum Evento<M> {
    /// El nodo nota que el coordinador no responde.
    CaidaDetectada {
        /// Coordinador que dejó de responder.
        lider: u32,
    },
    /// Llegó un mensaje de otro nodo.
    Mensaje {
        /// Quién lo mandó.
        de: u32,
        /// Contenido.
        mensaje: M,
    },
    /// Un mensaje que este nodo mandó no se pudo entregar: el destinatario está caído.
    NoEntregado {
        /// A quién iba.
        a: u32,
        /// El mensaje que no llegó.
        mensaje: M,
    },
    /// Sonó una alarma que el nodo se había programado.
    Alarma(Alarma),
}
