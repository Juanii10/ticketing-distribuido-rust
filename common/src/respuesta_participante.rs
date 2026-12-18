//! Lo que un participante le contesta al coordinador, una línea por mensaje.

use std::fmt;

/// Respuesta de un participante a un mensaje del commit en dos fases.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RespuestaParticipante {
    /// Al `PREPARE`: puede hacerlo y lo dejó reservado.
    Ready,
    /// Al `PREPARE`: no puede.
    Rechazado,
    /// Al `COMMIT` o al `ABORT`: quedó hecho.
    Finished,
    /// El mensaje no se pudo atender; lleva el motivo.
    Error(&'static str),
}

impl fmt::Display for RespuestaParticipante {
    /// Escribe la respuesta como va por la conexión, sin el salto de línea.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RespuestaParticipante::Ready => write!(f, "READY"),
            RespuestaParticipante::Rechazado => write!(f, "RECHAZADO"),
            RespuestaParticipante::Finished => write!(f, "FINISHED"),
            RespuestaParticipante::Error(motivo) => write!(f, "ERR {motivo}"),
        }
    }
}
