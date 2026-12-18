//! Respuestas de un nodo a un mensaje de otro nodo, una línea por respuesta.

use std::fmt;

/// Respuesta a un mensaje entre nodos.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RespuestaNodo {
    /// `OK <numero>`. A un `REPLICAR`, el número es una secuencia: mi log coincide con el tuyo
    /// hasta ahí y lo tengo en disco. A un `ELECTION`, es la época de esa elección y es el `OK`
    /// del Bully: tengo más prioridad que vos, la elección la sigo yo. A un `COORDINATOR`, es la
    /// época y solo avisa que llegó.
    Ok(u64),
    /// `ACEPTO <epoca>`, a un `ELECTION`: tengo menos prioridad que vos, adopté la época y te
    /// acepto como coordinador. En el Bully de la clase esto es el silencio del nodo de menor
    /// número; acá es explícito porque para ganar hace falta que acepte una mayoría.
    Acepto(u64),
    /// `FALTA <seq>`: no tengo la entrada anterior que dice el mensaje. Mi log llega hasta la
    /// secuencia anterior a esta: mandame desde acá.
    Falta(u64),
    /// `NO_COINCIDE`: tengo la entrada anterior que dice el mensaje, pero es de otra época.
    NoCoincide,
    /// `EPOCA_VIEJA <epoca> <coordinador>`: tu mensaje es de una época anterior a la mía. Te digo
    /// en cuál estoy y a quién reconozco como coordinador, o `?` si a nadie.
    EpocaVieja {
        /// Época en la que está quien contesta.
        epoca: u64,
        /// Coordinador que reconoce en esa época, si hay.
        coordinador: Option<u32>,
    },
}

impl RespuestaNodo {
    /// Parsea una línea de respuesta.
    pub fn parsear(linea: &str) -> Result<RespuestaNodo, String> {
        let numero = |valor: &str| {
            valor
                .parse::<u64>()
                .map_err(|_| format!("número inválido en la respuesta: {linea}"))
        };
        let partes: Vec<&str> = linea.split_whitespace().collect();
        match partes.as_slice() {
            ["OK", seq] => Ok(RespuestaNodo::Ok(numero(seq)?)),
            ["ACEPTO", epoca] => Ok(RespuestaNodo::Acepto(numero(epoca)?)),
            ["FALTA", seq] => Ok(RespuestaNodo::Falta(numero(seq)?)),
            ["NO_COINCIDE"] => Ok(RespuestaNodo::NoCoincide),
            ["EPOCA_VIEJA", epoca, coordinador] => {
                Ok(RespuestaNodo::EpocaVieja {
                    epoca: numero(epoca)?,
                    coordinador: match *coordinador {
                        "?" => None,
                        id => Some(id.parse().map_err(|_| {
                            format!("coordinador inválido en la respuesta: {linea}")
                        })?),
                    },
                })
            }
            _ => Err(format!("respuesta desconocida: {linea}")),
        }
    }
}

impl fmt::Display for RespuestaNodo {
    /// Escribe la respuesta como la línea del protocolo, sin el salto de línea final.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RespuestaNodo::Ok(seq) => write!(f, "OK {seq}"),
            RespuestaNodo::Acepto(epoca) => write!(f, "ACEPTO {epoca}"),
            RespuestaNodo::Falta(seq) => write!(f, "FALTA {seq}"),
            RespuestaNodo::NoCoincide => write!(f, "NO_COINCIDE"),
            RespuestaNodo::EpocaVieja {
                epoca,
                coordinador: Some(coordinador),
            } => write!(f, "EPOCA_VIEJA {epoca} {coordinador}"),
            RespuestaNodo::EpocaVieja {
                epoca,
                coordinador: None,
            } => write!(f, "EPOCA_VIEJA {epoca} ?"),
        }
    }
}
