//! El momento en que le llega un evento al nodo. Lo mide quien llama: la máquina de estados no
//! mira ningún reloj, y por eso se la puede probar con el tiempo que el test decida.

/// Momento en que ocurre un evento, medido de dos maneras.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instante {
    /// Milisegundos de un reloj que solo avanza. Sirve para medir cuánto pasó entre dos eventos:
    /// latidos, umbrales, esperas y la duración de las reservas.
    pub ms: u64,
    /// Milisegundos desde el inicio de UNIX, según la hora del sistema. Sirve solo para fechar
    /// una venta. Ningún nodo decide nada comparando esta hora con la de otro.
    pub unix_ms: u64,
}
