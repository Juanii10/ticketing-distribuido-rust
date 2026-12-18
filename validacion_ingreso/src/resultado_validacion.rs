//! Resultado de intentar validar una entrada en el ingreso.

/// Resultado de validar una entrada.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResultadoValidacion {
    /// Primera validación: la entrada puede ingresar.
    Aceptada,
    /// La entrada ya había sido usada.
    YaUsada,
    /// La entrada no existe.
    Inexistente,
}

impl ResultadoValidacion {
    /// Devuelve la línea de respuesta del protocolo para este resultado.
    pub fn como_respuesta(&self) -> &'static str {
        match self {
            ResultadoValidacion::Aceptada => "OK",
            ResultadoValidacion::YaUsada => "ERR ENTRADA_YA_USADA",
            ResultadoValidacion::Inexistente => "ERR ENTRADA_INEXISTENTE",
        }
    }
}
