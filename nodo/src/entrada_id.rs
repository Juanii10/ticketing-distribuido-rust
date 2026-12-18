//! Identificador de una entrada vendida: la reserva que la compró y el asiento que da lugar.

use inventario::asiento_id::AsientoId;
use std::fmt;

/// Entrada de un asiento de una reserva. Se escribe `reserva-zona-fila-numero`, que es el id
/// que `Reserva::entradas` le da a cada asiento, así cualquier nodo lo reconstruye.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EntradaId {
    /// Reserva con la que se compró.
    pub reserva: u64,
    /// Asiento al que da lugar.
    pub asiento: AsientoId,
}

impl EntradaId {
    /// Parsea `reserva-zona-fila-numero`.
    pub fn parsear(texto: &str) -> Result<EntradaId, String> {
        let invalida = || format!("entrada inválida: {texto}");
        let partes: Vec<&str> = texto.split('-').collect();
        let [reserva, zona, fila, numero] = partes.as_slice() else {
            return Err(invalida());
        };
        let numero_de = |t: &str| t.parse::<u16>().map_err(|_| invalida());
        Ok(EntradaId {
            reserva: reserva.parse().map_err(|_| invalida())?,
            asiento: AsientoId::nuevo(numero_de(zona)?, numero_de(fila)?, numero_de(numero)?),
        })
    }
}

impl fmt::Display for EntradaId {
    /// Escribe `reserva-zona-fila-numero`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.reserva, self.asiento)
    }
}
