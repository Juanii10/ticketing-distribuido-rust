//! Mensajes del algoritmo Bully adaptado.

use crate::prioridad::Prioridad;
use std::fmt;

/// Mensaje entre nodos en el Bully adaptado. `ELECTION`, `OK` y `COORDINATOR` son los de la
/// clase; `ACEPTO` reemplaza al silencio del nodo de menor número, porque para ganar hace falta
/// la aceptación explícita de una mayoría.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MensajeBully {
    /// Un nodo se postula con una época nueva.
    Election {
        /// Época de la elección.
        epoca: u64,
        /// Prioridad de quien se postula.
        prioridad: Prioridad,
        /// Coordinador que dejó de responder, para que nadie lo espere.
        caido: Option<u32>,
    },
    /// Respuesta de un nodo de menor prioridad: acepta a quien se postula.
    Acepto {
        /// Época que acepta.
        epoca: u64,
    },
    /// Respuesta de un nodo de mayor prioridad: sigue la elección él.
    Ok {
        /// Época de la elección que corta.
        epoca: u64,
    },
    /// El ganador se anuncia.
    Coordinator {
        /// Época del coordinador nuevo.
        epoca: u64,
    },
    /// Respuesta a un mensaje de una época anterior a la del receptor.
    EpocaVieja {
        /// Época del receptor.
        epoca: u64,
        /// Coordinador que el receptor conoce en esa época, si hay.
        lider: Option<u32>,
    },
}

impl fmt::Display for MensajeBully {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MensajeBully::Election {
                epoca,
                prioridad,
                caido,
            } => {
                write!(
                    f,
                    "ELECTION {epoca} {} {}",
                    prioridad.epoca_ultima, prioridad.seq_ultima
                )?;
                match caido {
                    Some(caido) => write!(f, " {caido}"),
                    None => write!(f, " -"),
                }
            }
            MensajeBully::Acepto { epoca } => write!(f, "ACEPTO {epoca}"),
            MensajeBully::Ok { epoca } => write!(f, "OK {epoca}"),
            MensajeBully::Coordinator { epoca } => write!(f, "COORDINATOR {epoca}"),
            MensajeBully::EpocaVieja { epoca, lider } => match lider {
                Some(lider) => write!(f, "EPOCA_VIEJA {epoca} {lider}"),
                None => write!(f, "EPOCA_VIEJA {epoca} -"),
            },
        }
    }
}
