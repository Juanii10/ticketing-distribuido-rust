//! Una línea del log en disco de un nodo. El archivo solo crece: nunca se reescribe ni se borra
//! nada, y lo que el nodo sabe al arrancar sale de leerlo de principio a fin.

use crate::entrada_log::EntradaLog;
use crate::operacion::Operacion;
use std::fmt;

/// Lo que puede decir una línea del log en disco.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LineaLog {
    /// Una entrada anotada, `seq época operación`. Que esté anotada no dice que esté confirmada.
    Entrada(EntradaLog),
    /// Registro de commit, `COMMIT seq`: está confirmado todo hasta esa secuencia.
    Commit(u64),
    /// `EPOCA n`: el nodo adoptó esa época. Queda escrito antes de contestar el mensaje que la
    /// trajo, así un nodo que se reinicia no vuelve a aceptar a un líder de una época anterior.
    Epoca(u64),
}

/// Convierte un campo numérico, nombrándolo en el error.
fn campo(nombre: &str, valor: &str) -> Result<u64, String> {
    valor
        .parse()
        .map_err(|_| format!("{nombre} inválida: {valor}"))
}

impl LineaLog {
    /// Parsea una línea del archivo.
    pub fn parsear(linea: &str) -> Result<LineaLog, String> {
        let incompleta = || format!("línea incompleta: {linea}");
        let (primero, resto) = linea.trim().split_once(' ').ok_or_else(incompleta)?;
        if primero == "COMMIT" {
            return Ok(LineaLog::Commit(campo("secuencia", resto.trim())?));
        }
        if primero == "EPOCA" {
            return Ok(LineaLog::Epoca(campo("época", resto.trim())?));
        }
        let (epoca, operacion) = resto.split_once(' ').ok_or_else(incompleta)?;
        Ok(LineaLog::Entrada(EntradaLog {
            seq: campo("secuencia", primero)?,
            epoca: campo("época", epoca)?,
            operacion: Operacion::parsear(operacion)?,
        }))
    }
}

impl fmt::Display for LineaLog {
    /// Escribe la línea como va en el archivo, sin el salto de línea final.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LineaLog::Entrada(entrada) => {
                write!(f, "{} {} {}", entrada.seq, entrada.epoca, entrada.operacion)
            }
            LineaLog::Commit(seq) => write!(f, "COMMIT {seq}"),
            LineaLog::Epoca(epoca) => write!(f, "EPOCA {epoca}"),
        }
    }
}
