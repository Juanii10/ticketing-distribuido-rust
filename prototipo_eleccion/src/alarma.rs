//! Las alarmas de reloj que un nodo puede programarse.

/// Alarma del reloj local de un nodo. Programar una alarma reemplaza a la anterior del mismo tipo.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Alarma {
    /// Bully: venció la espera de las respuestas a un `ELECTION`.
    Respuestas,
    /// Venció la espera del `COORDINATOR` de una elección que lleva otro.
    Coordinador,
    /// Ring: el mensaje que este nodo puso a circular no volvió a tiempo.
    Vuelta,
}
