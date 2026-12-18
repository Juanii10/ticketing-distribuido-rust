//! Mensajes del protocolo nuevo entre nodos, una línea de texto por mensaje.

use crate::operacion::Operacion;
use std::fmt;

/// Mensaje de un nodo a otro.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MensajeNodo {
    /// Lo manda solo el líder. Según cuántas entradas lleve es el latido (ninguna), una escritura
    /// (una) o la puesta al día de una réplica atrasada (varias).
    ///
    /// `REPLICAR <id> <epoca> <seq-anterior> <epoca-anterior> <confirmado> <cantidad>
    /// <epoca-entrada> <operacion> | <epoca-entrada> <operacion> ...`
    Replicar {
        /// Id del líder que lo manda.
        id: u32,
        /// Época de la que es líder.
        epoca: u64,
        /// Secuencia de la entrada del log del líder que está justo antes de las que trae el
        /// mensaje. Si no trae ninguna, es la última entrada del líder.
        seq_anterior: u64,
        /// Época en que se creó esa entrada anterior. Con la secuencia, le permite a la réplica
        /// comprobar que su log es igual al del líder hasta ese punto.
        epoca_anterior: u64,
        /// Hasta qué secuencia está confirmado: es el aviso de commit.
        confirmado: u64,
        /// Entradas, cada una con la época en que se creó. Las secuencias no viajan: son
        /// consecutivas a partir de la que sigue a `seq_anterior`.
        entradas: Vec<(u64, Operacion)>,
    },
    /// Lo manda a todos los demás el nodo que se postula a coordinador. Es el `ELECTION` del
    /// Bully, con la época de la elección y lo que hace falta para comparar prioridades.
    ///
    /// `ELECTION <id> <epoca> <epoca-ultima-entrada> <seq-ultima-entrada>`
    Election {
        /// Id del nodo que se postula.
        id: u32,
        /// Época nueva con la que se postula.
        epoca: u64,
        /// Época en que se creó la última entrada de su log.
        epoca_ultima: u64,
        /// Secuencia de la última entrada de su log.
        seq_ultima: u64,
    },
    /// Lo manda a todos los demás el nodo que ganó la elección. Es el `COORDINATOR` del Bully.
    ///
    /// `COORDINATOR <id> <epoca>`
    Coordinator {
        /// Id del coordinador nuevo.
        id: u32,
        /// Época de la que es coordinador.
        epoca: u64,
    },
}

/// Convierte un campo numérico del mensaje, nombrándolo en el error.
fn campo<T: std::str::FromStr>(nombre: &str, valor: &str) -> Result<T, String> {
    valor
        .parse()
        .map_err(|_| format!("{nombre} inválido: {valor}"))
}

/// Parsea las entradas de un `REPLICAR`: `época operación`, separadas por `|`.
fn entradas(cantidad: usize, resto: &[&str]) -> Result<Vec<(u64, Operacion)>, String> {
    let texto = resto.join(" ");
    let entradas: Vec<(u64, Operacion)> = texto
        .split('|')
        .map(str::trim)
        .filter(|entrada| !entrada.is_empty())
        .map(|entrada| {
            let (epoca, operacion) = entrada
                .split_once(' ')
                .ok_or_else(|| format!("entrada incompleta: {entrada}"))?;
            Ok((
                campo("época de la entrada", epoca)?,
                Operacion::parsear(operacion)?,
            ))
        })
        .collect::<Result<_, String>>()?;
    if entradas.len() != cantidad {
        return Err(format!(
            "el mensaje anuncia {cantidad} entradas y trae {}",
            entradas.len()
        ));
    }
    Ok(entradas)
}

impl MensajeNodo {
    /// Parsea una línea del protocolo entre nodos.
    pub fn parsear(linea: &str) -> Result<MensajeNodo, String> {
        let partes: Vec<&str> = linea.split_whitespace().collect();
        match partes.as_slice() {
            [
                "REPLICAR",
                id,
                epoca,
                seq_anterior,
                epoca_anterior,
                confirmado,
                cantidad,
                resto @ ..,
            ] => Ok(MensajeNodo::Replicar {
                id: campo("id", id)?,
                epoca: campo("época", epoca)?,
                seq_anterior: campo("secuencia anterior", seq_anterior)?,
                epoca_anterior: campo("época anterior", epoca_anterior)?,
                confirmado: campo("confirmado", confirmado)?,
                entradas: entradas(campo("cantidad", cantidad)?, resto)?,
            }),
            ["ELECTION", id, epoca, epoca_ultima, seq_ultima] => Ok(MensajeNodo::Election {
                id: campo("id", id)?,
                epoca: campo("época", epoca)?,
                epoca_ultima: campo("época de la última entrada", epoca_ultima)?,
                seq_ultima: campo("secuencia de la última entrada", seq_ultima)?,
            }),
            ["COORDINATOR", id, epoca] => Ok(MensajeNodo::Coordinator {
                id: campo("id", id)?,
                epoca: campo("época", epoca)?,
            }),
            _ => Err(format!("mensaje desconocido: {linea}")),
        }
    }

    /// Época que trae el mensaje: la del líder en un `REPLICAR`, la de la elección en un
    /// `ELECTION` y la del coordinador nuevo en un `COORDINATOR`.
    pub fn epoca(&self) -> u64 {
        match self {
            MensajeNodo::Replicar { epoca, .. }
            | MensajeNodo::Election { epoca, .. }
            | MensajeNodo::Coordinator { epoca, .. } => *epoca,
        }
    }

    /// Id del nodo que lo manda.
    pub fn id(&self) -> u32 {
        match self {
            MensajeNodo::Replicar { id, .. }
            | MensajeNodo::Election { id, .. }
            | MensajeNodo::Coordinator { id, .. } => *id,
        }
    }
}

impl fmt::Display for MensajeNodo {
    /// Escribe el mensaje como la línea del protocolo, sin el salto de línea final.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MensajeNodo::Replicar {
                id,
                epoca,
                seq_anterior,
                epoca_anterior,
                confirmado,
                entradas,
            } => {
                write!(
                    f,
                    "REPLICAR {id} {epoca} {seq_anterior} {epoca_anterior} {confirmado} {}",
                    entradas.len()
                )?;
                for (i, (epoca_entrada, operacion)) in entradas.iter().enumerate() {
                    let separador = if i == 0 { " " } else { " | " };
                    write!(f, "{separador}{epoca_entrada} {operacion}")?;
                }
                Ok(())
            }
            MensajeNodo::Election {
                id,
                epoca,
                epoca_ultima,
                seq_ultima,
            } => write!(f, "ELECTION {id} {epoca} {epoca_ultima} {seq_ultima}"),
            MensajeNodo::Coordinator { id, epoca } => write!(f, "COORDINATOR {id} {epoca}"),
        }
    }
}
