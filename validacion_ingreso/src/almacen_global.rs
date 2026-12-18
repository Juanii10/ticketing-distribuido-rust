//! Estrategia de lock global: un único `Mutex` protege todas las entradas.

use crate::almacen_entradas::AlmacenEntradas;
use crate::resultado_validacion::ResultadoValidacion;
use std::collections::HashMap;
use std::sync::Mutex;

/// Almacén con un solo `Mutex` sobre el mapa completo de entradas.
pub struct AlmacenGlobal {
    /// Para cada entrada existente, si ya fue usada.
    entradas: Mutex<HashMap<String, bool>>,
}

impl AlmacenGlobal {
    /// Crea el almacén con las entradas dadas, todas sin usar.
    pub fn nuevo(ids: impl IntoIterator<Item = String>) -> Self {
        AlmacenGlobal {
            entradas: Mutex::new(ids.into_iter().map(|id| (id, false)).collect()),
        }
    }
}

impl AlmacenEntradas for AlmacenGlobal {
    /// Valida bajo el lock global: la consulta y la marca ocurren sin interrupciones.
    fn validar(&self, entrada_id: &str) -> ResultadoValidacion {
        let mut entradas = self.entradas.lock().unwrap_or_else(|e| e.into_inner());
        match entradas.get_mut(entrada_id) {
            None => ResultadoValidacion::Inexistente,
            Some(usada) if *usada => ResultadoValidacion::YaUsada,
            Some(usada) => {
                *usada = true;
                ResultadoValidacion::Aceptada
            }
        }
    }
}
