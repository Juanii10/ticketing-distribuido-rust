//! Estados de un nodo en el Bully adaptado.

/// Rol de un nodo durante la elección por Bully.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RolBully {
    /// Sigue a un coordinador que conoce.
    Seguidor,
    /// Se postuló y espera las respuestas.
    Candidato,
    /// No tiene coordinador y espera el anuncio de quien sigue la elección.
    EsperandoCoordinador,
    /// Es el coordinador.
    Lider,
}
