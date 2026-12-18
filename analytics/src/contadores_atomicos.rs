//! Alternativa 1: un par de contadores atómicos por evento, actualizados al vender.

use crate::analytics::Analytics;
use crate::contadores::Contadores;
use crate::resumen_ventas::ResumenVentas;
use crate::venta::Venta;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Registrar es sumar a dos atómicos y consultar es leerlos: ninguna de las dos
/// toma un candado ni recorre nada. Los eventos se fijan al crear, así el mapa
/// es de solo lectura y no necesita sincronización.
pub struct ContadoresAtomicos {
    /// Contadores por id de evento.
    por_evento: HashMap<u32, Contadores>,
}

impl ContadoresAtomicos {
    /// Crea los contadores en cero para los eventos dados.
    pub fn nuevo(eventos: impl IntoIterator<Item = u32>) -> Self {
        let por_evento = eventos
            .into_iter()
            .map(|id| {
                (
                    id,
                    Contadores {
                        entradas: AtomicU64::new(0),
                        ingresos: AtomicU64::new(0),
                    },
                )
            })
            .collect();
        ContadoresAtomicos { por_evento }
    }
}

impl Analytics for ContadoresAtomicos {
    fn registrar(&self, venta: Venta) {
        if let Some(c) = self.por_evento.get(&venta.evento) {
            c.entradas.fetch_add(venta.entradas, Ordering::Relaxed);
            c.ingresos.fetch_add(venta.monto, Ordering::Relaxed);
        }
    }

    fn consultar(&self, evento: u32) -> ResumenVentas {
        match self.por_evento.get(&evento) {
            Some(c) => ResumenVentas {
                entradas: c.entradas.load(Ordering::Relaxed),
                ingresos: c.ingresos.load(Ordering::Relaxed),
            },
            None => ResumenVentas::default(),
        }
    }
}
