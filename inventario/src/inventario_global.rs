//! Inventario de un evento protegido por un único `Mutex` (lock global).
use crate::almacen_inventario::AlmacenInventario;
use crate::asiento_id::AsientoId;
use crate::error_inventario::ErrorInventario;
use crate::evento::Evento;
use crate::reserva_id::ReservaId;
use std::sync::{Arc, Mutex, MutexGuard};

/// Evento compartido entre hilos con un solo lock: simple, pero todas las operaciones se turnan.
///
/// Clonarlo no copia el evento: crea otro puntero al mismo evento (`Arc`).
#[derive(Clone)]
pub struct InventarioGlobal {
    /// El evento, detrás del candado que serializa todas las operaciones.
    evento: Arc<Mutex<Evento>>,
}

impl InventarioGlobal {
    /// Envuelve un evento para poder usarlo desde varios hilos.
    pub fn nuevo(evento: Evento) -> Self {
        InventarioGlobal {
            evento: Arc::new(Mutex::new(evento)),
        }
    }

    /// Toma el candado; se suelta solo cuando el valor devuelto sale de alcance.
    fn bloquear(&self) -> MutexGuard<'_, Evento> {
        self.evento
            .lock()
            .expect("el mutex del inventario quedó envenenado")
    }
}

impl AlmacenInventario for InventarioGlobal {
    fn sugerir(&self, cantidad: usize) -> Option<Vec<AsientoId>> {
        self.bloquear().sugerir(cantidad)
    }

    fn reservar(&self, reserva: ReservaId, asientos: &[AsientoId]) -> Result<(), ErrorInventario> {
        self.bloquear().reservar(reserva, asientos)
    }

    fn confirmar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        self.bloquear().confirmar(reserva)
    }

    fn liberar(&self, reserva: ReservaId) -> Result<Vec<AsientoId>, ErrorInventario> {
        self.bloquear().liberar(reserva)
    }

    fn libres(&self) -> usize {
        self.bloquear().libres()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zona::Zona;

    /// Almacén de prueba: una zona de 2 filas por 3 asientos (6 asientos).
    fn almacen() -> InventarioGlobal {
        InventarioGlobal::nuevo(Evento::nuevo(1, "Final", vec![Zona::nueva(2, 3)]))
    }

    #[test]
    fn reserva_y_confirma_a_traves_del_candado() {
        let inventario = almacen();
        let asientos = inventario.sugerir(2).expect("hay lugar");
        inventario.reservar(ReservaId(1), &asientos).unwrap();
        assert_eq!(inventario.libres(), 4);
        assert_eq!(inventario.confirmar(ReservaId(1)).unwrap(), asientos);
        assert_eq!(inventario.libres(), 4);
    }

    #[test]
    fn las_copias_comparten_el_mismo_evento() {
        let original = almacen();
        let copia = original.clone();
        let asientos = copia.sugerir(3).expect("hay lugar");
        copia.reservar(ReservaId(7), &asientos).unwrap();
        assert_eq!(original.libres(), 3);
        original.liberar(ReservaId(7)).unwrap();
        assert_eq!(copia.libres(), 6);
    }

    #[test]
    fn se_puede_usar_como_objeto_de_trait() {
        let almacen: Box<dyn AlmacenInventario> = Box::new(almacen());
        assert_eq!(almacen.libres(), 6);
    }
}
