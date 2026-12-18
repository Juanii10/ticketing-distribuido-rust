//! Marca de que una conexión de cliente está siguiendo una compra en este nodo.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Mientras existe, la compra de su reserva cuenta como seguida por una conexión de cliente y la
/// revisión de compras a medias no la toca. Se suelta sola al terminar la tarea de la conexión,
/// aunque termine mal, y desde ahí la compra vuelve a quedar para la revisión.
pub struct CompraEnCurso {
    /// Reserva de la compra.
    reserva: u64,
    /// Cuántas conexiones siguen cada compra, por reserva. Es la misma tabla que tiene el flujo.
    seguidas: Arc<Mutex<HashMap<u64, usize>>>,
}

impl CompraEnCurso {
    /// Anota en la tabla que una conexión más sigue la compra de `reserva`. Se cuentan, porque un
    /// cliente que repite el `COMPRAR` puede seguirla desde otra conexión al mismo tiempo.
    pub fn nueva(reserva: u64, seguidas: Arc<Mutex<HashMap<u64, usize>>>) -> Self {
        *seguidas
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(reserva)
            .or_insert(0) += 1;
        CompraEnCurso { reserva, seguidas }
    }

    /// Reserva de la compra.
    pub fn reserva(&self) -> u64 {
        self.reserva
    }
}

impl Drop for CompraEnCurso {
    /// Descuenta esta conexión y, si era la última que la seguía, saca la compra de la tabla.
    fn drop(&mut self) {
        let mut seguidas = self.seguidas.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cuantas) = seguidas.get_mut(&self.reserva) {
            *cuantas -= 1;
            if *cuantas == 0 {
                seguidas.remove(&self.reserva);
            }
        }
    }
}
