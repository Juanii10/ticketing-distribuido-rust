//! Lo que un nodo decide hacer al procesar un evento.

use crate::alarma::Alarma;

/// Acción que devuelve un nodo, con mensajes de tipo `M`. El nodo no manda ni espera nada por su
/// cuenta: quien lo corre ejecuta estas acciones.
#[derive(Clone, Debug)]
pub enum Accion<M> {
    /// Mandar un mensaje a otro nodo.
    Enviar {
        /// Destinatario.
        a: u32,
        /// Contenido.
        mensaje: M,
    },
    /// Programar una alarma para dentro de `en` microsegundos.
    Programar {
        /// Qué alarma.
        alarma: Alarma,
        /// Dentro de cuánto suena.
        en: u64,
    },
    /// Cancelar una alarma programada.
    Cancelar {
        /// Qué alarma.
        alarma: Alarma,
    },
    /// El nodo empezó una elección con esta época. Solo sirve para contar.
    EleccionIniciada {
        /// Época de la elección.
        epoca: u64,
    },
    /// El nodo pasa a ser el coordinador de esta época.
    Asumir {
        /// Época en la que asume.
        epoca: u64,
    },
    /// El nodo reconoce a otro como coordinador de esta época.
    ReconocerLider {
        /// Coordinador reconocido.
        lider: u32,
        /// Época del coordinador.
        epoca: u64,
    },
}
