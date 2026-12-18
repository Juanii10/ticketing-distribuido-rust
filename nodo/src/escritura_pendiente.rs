//! La entrada que el líder anotó y está esperando que confirme una mayoría.

/// Escritura en curso del líder. Hay a lo sumo una: no decide otra hasta resolver esta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EscrituraPendiente {
    /// Secuencia de la entrada.
    pub seq: u64,
    /// Número del pedido al que hay que contestarle cuando se confirme. `None` si ya se le
    /// contestó que no hubo mayoría, o si la entrada no la pidió nadie.
    pub id: Option<u64>,
    /// Momento en que se decidió, para saber cuándo vence la espera de la mayoría.
    pub desde: u64,
}
