//!Identificador de un asiento dentro de un evento.
use std::fmt;

///Posicion de un asiento: zona del estadio, fila dentro de la zona y numero dentro de la fila.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AsientoId {
    ///Zona del estadio (popular o platea)
    pub zona: u16,
    ///Fila dentro de la zona
    pub fila: u16,
    ///Numero de asiento dentro de la fila
    pub numero: u16,
}

impl AsientoId {
    ///Crea un identificador a partir de zona, fila y numero.
    pub fn nuevo(zona: u16, fila: u16, numero: u16) -> Self {
        AsientoId { zona, fila, numero }
    }
}

impl fmt::Display for AsientoId {
    ///Formato tipo: "zona-fila-numero"
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}-{}", self.zona, self.fila, self.numero)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_muestra_como_zona_fila_numero() {
        assert_eq!(AsientoId::nuevo(2, 5, 13).to_string(), "2-5-13");
    }
}
