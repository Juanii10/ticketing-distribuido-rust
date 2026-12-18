//! Lo que resulta de comparar las entradas que manda el líder con el log propio.

use crate::linea_log::LineaLog;

/// Resultado de recibir en el log las entradas de un `REPLICAR`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Recepcion {
    /// El log coincide con el del líder hasta `hasta`. `lineas` son las entradas que se anotaron
    /// y hay que escribir en disco antes de contestar; está vacía si no traía entradas o si ya
    /// estaban todas.
    Aceptado {
        /// Última secuencia verificada contra el líder.
        hasta: u64,
        /// Entradas nuevas, para el disco.
        lineas: Vec<LineaLog>,
    },
    /// Falta la entrada anterior que dice el mensaje. Lleva la primera secuencia que no está.
    Falta(u64),
    /// La entrada anterior que dice el mensaje está, pero es de otra época.
    NoCoincide,
    /// Para seguir al líder habría que descartar la entrada con esta secuencia, que ya está
    /// confirmada. No puede pasar si el protocolo se cumple: el nodo tiene que detenerse.
    Conflicto(u64),
}
