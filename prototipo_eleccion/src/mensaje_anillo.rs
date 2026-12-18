//! Mensajes del algoritmo Ring adaptado.

use crate::prioridad::Prioridad;
use std::fmt;

/// Mensaje que circula por el anillo. Son los dos de la clase; la lista de `ELECTION` lleva, en
/// lugar del número de proceso, la prioridad de cada nodo que la firmó.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MensajeAnillo {
    /// Elección en curso: cada nodo agrega su prioridad y la pasa a su sucesor.
    Election {
        /// Época de la elección.
        epoca: u64,
        /// Nodo que la puso a circular.
        iniciador: u32,
        /// Coordinador que dejó de responder, para que nadie intente pasarle el mensaje.
        caido: Option<u32>,
        /// Prioridad de cada nodo por el que pasó.
        lista: Vec<Prioridad>,
    },
    /// Resultado de la elección, que da otra vuelta para informarlo.
    Coordinator {
        /// Época del coordinador nuevo.
        epoca: u64,
        /// Nodo que puso a circular la elección.
        iniciador: u32,
        /// Coordinador elegido: el de mayor prioridad de la lista.
        lider: u32,
        /// Nodos que participaron, que forman el anillo nuevo.
        lista: Vec<u32>,
    },
}

impl fmt::Display for MensajeAnillo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MensajeAnillo::Election {
                epoca,
                iniciador,
                caido,
                lista,
            } => {
                write!(f, "ELECTION {epoca} {iniciador}")?;
                match caido {
                    Some(caido) => write!(f, " {caido}")?,
                    None => write!(f, " -")?,
                }
                for p in lista {
                    write!(f, " {}:{}:{}", p.id, p.epoca_ultima, p.seq_ultima)?;
                }
                Ok(())
            }
            MensajeAnillo::Coordinator {
                epoca,
                iniciador,
                lider,
                lista,
            } => {
                write!(f, "COORDINATOR {epoca} {iniciador} {lider}")?;
                for id in lista {
                    write!(f, " {id}")?;
                }
                Ok(())
            }
        }
    }
}
