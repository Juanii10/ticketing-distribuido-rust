//! Estados de un nodo en el Ring adaptado.

/// Rol de un nodo durante la elección por anillo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RolAnillo {
    /// Sigue a un coordinador que conoce.
    Seguidor,
    /// Puso a circular un `ELECTION` y espera que vuelva.
    Iniciador,
    /// Firmó el `ELECTION` de otro y espera el `COORDINATOR`.
    Participante,
    /// Es el coordinador.
    Lider,
}
