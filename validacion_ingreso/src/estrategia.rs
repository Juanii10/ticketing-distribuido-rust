//! Estrategias de almacenamiento seleccionables por línea de comandos.

/// Estrategia de validación que usa el servidor.
pub enum Estrategia {
    /// Un único `Mutex` sobre todas las entradas.
    Global,
    /// Un `Mutex` por partición del mapa.
    Particionado,
    /// Un actor (hilo con su propio mapa y un buzón) por puerta.
    Actores,
}
