//! Respuestas de pagos y de mail a los mensajes del commit en dos fases, una línea por mensaje.

use std::fmt;

/// Lo que contestó un servicio externo.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RespuestaExterna {
    /// Al `PREPARE`: puede hacerlo y lo dejó reservado.
    Ready,
    /// Al `PREPARE`: no puede. Es una respuesta definitiva, no se reintenta.
    Rechazado,
    /// Al `COMMIT` o al `ABORT`: lo hizo efectivo.
    Finished,
    /// El servicio no está disponible ahora; se puede repetir el mismo mensaje.
    NoDisponible,
    /// Cualquier otra respuesta, que se trata como un error.
    Otra(String),
}

impl RespuestaExterna {
    /// Parsea la línea de respuesta de un servicio.
    pub fn parsear(linea: &str) -> RespuestaExterna {
        match linea.trim() {
            "READY" => RespuestaExterna::Ready,
            "RECHAZADO" => RespuestaExterna::Rechazado,
            "FINISHED" => RespuestaExterna::Finished,
            "ERR NO_DISPONIBLE" => RespuestaExterna::NoDisponible,
            otra => RespuestaExterna::Otra(otra.to_string()),
        }
    }

    /// Si conviene volver a mandar el mismo mensaje más tarde.
    pub fn es_transitoria(&self) -> bool {
        matches!(self, RespuestaExterna::NoDisponible)
    }
}

impl fmt::Display for RespuestaExterna {
    /// Escribe la respuesta como la manda el servicio.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RespuestaExterna::Ready => write!(f, "READY"),
            RespuestaExterna::Rechazado => write!(f, "RECHAZADO"),
            RespuestaExterna::Finished => write!(f, "FINISHED"),
            RespuestaExterna::NoDisponible => write!(f, "ERR NO_DISPONIBLE"),
            RespuestaExterna::Otra(linea) => write!(f, "{linea}"),
        }
    }
}
