//! Qué puede pasar en un instante de la simulación.

use crate::alarma::Alarma;
use crate::evento::Evento;

/// Suceso que el simulador tiene agendado para un nodo, con mensajes de tipo `M`.
#[derive(Clone, Debug)]
pub enum Que<M> {
    /// Un evento que se le entrega tal cual al nodo.
    Evento(Evento<M>),
    /// Un mensaje que llega al nodo, si para entonces sigue vivo.
    Entrega {
        /// Quién lo mandó.
        de: u32,
        /// Contenido.
        mensaje: M,
        /// Instante en que se mandó, para calcular cuándo se entera el emisor si no llega.
        enviado_en: u64,
    },
    /// Suena una alarma, si nadie la reprogramó ni la canceló después.
    Alarma {
        /// Qué alarma.
        alarma: Alarma,
        /// Número de programación; solo vale la última.
        generacion: u64,
    },
    /// El nodo se cae.
    Muerte,
}
