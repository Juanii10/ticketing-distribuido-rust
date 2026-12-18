//! En qué quedó una operación en un participante del commit en dos fases.

/// Lo que un participante tiene anotado de una operación.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EstadoOperacion {
    /// Contestó `READY` al `PREPARE`: la dejó reservada y espera lo que decida el coordinador.
    Lista,
    /// Contestó `RECHAZADO` al `PREPARE`: no reservó nada.
    Rechazada,
    /// Le llegó el `COMMIT` y la hizo efectiva.
    Hecha,
    /// Le llegó el `ABORT` y deshizo lo que había reservado, si había reservado algo.
    Deshecha {
        /// Si antes del `ABORT` había contestado `READY`. Hace falta para contestar lo mismo si
        /// el `PREPARE` llega repetido.
        estaba_lista: bool,
    },
}
