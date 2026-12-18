//! Lo que se le muestra a un cliente de cada evento al listar la oferta.

use inventario::evento::Evento;
use std::fmt;

/// Resumen de un evento para la respuesta a `EVENTOS`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResumenEvento {
    /// Id del evento.
    pub id: u32,
    /// Nombre, sin espacios.
    pub nombre: String,
    /// Asientos libres en este momento.
    pub libres: usize,
}

impl ResumenEvento {
    /// Resume el estado actual de un evento.
    pub fn de(evento: &Evento) -> Self {
        ResumenEvento {
            id: evento.id(),
            nombre: evento.nombre().to_string(),
            libres: evento.libres(),
        }
    }

    /// Parsea los tres campos de un evento dentro de una respuesta.
    pub fn parsear(id: &str, nombre: &str, libres: &str) -> Result<ResumenEvento, String> {
        Ok(ResumenEvento {
            id: id.parse().map_err(|_| format!("id inválido: {id}"))?,
            nombre: nombre.to_string(),
            libres: libres
                .parse()
                .map_err(|_| format!("libres inválido: {libres}"))?,
        })
    }
}

impl fmt::Display for ResumenEvento {
    /// Escribe `id nombre libres`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.id, self.nombre, self.libres)
    }
}
