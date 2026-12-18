//! Con qué se compara quién gana una elección.

/// Prioridad de un nodo en una elección: qué tan completo tiene el log y, a igual log, su id.
/// Se compara en el orden de los campos: primero la época de la última entrada, después su
/// secuencia y al final el id. Gana la mayor, como en el Bully de la clase gana el mayor número
/// de proceso.
///
/// Un log es más completo que otro si su última entrada es de una época mayor o, a igual época,
/// si es más largo. Mirar primero la época hace que las entradas de un líder viejo que nadie
/// confirmó no le ganen a las de un líder más nuevo.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Prioridad {
    /// Época en que se creó la última entrada del log del nodo.
    pub epoca_ultima: u64,
    /// Secuencia de la última entrada del log del nodo.
    pub seq_ultima: u64,
    /// Id del nodo, para desempatar.
    pub id: u32,
}
