//! Estrategia de mapa particionado: un `Mutex` por partición, elegida por hash del id.

use crate::almacen_entradas::AlmacenEntradas;
use crate::resultado_validacion::ResultadoValidacion;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

/// Almacén dividido en particiones independientes, cada una con su propio `Mutex`.
pub struct AlmacenParticionado {
    /// Particiones; cada entrada vive siempre en la misma.
    particiones: Vec<Mutex<HashMap<String, bool>>>,
}

impl AlmacenParticionado {
    /// Crea el almacén con `cantidad` particiones (al menos 1) y las entradas dadas.
    pub fn nuevo(ids: impl IntoIterator<Item = String>, cantidad: usize) -> Self {
        let cantidad = cantidad.max(1);
        let mut mapas: Vec<HashMap<String, bool>> = (0..cantidad).map(|_| HashMap::new()).collect();
        for id in ids {
            let indice = Self::indice(&id, cantidad);
            mapas[indice].insert(id, false);
        }
        AlmacenParticionado {
            particiones: mapas.into_iter().map(Mutex::new).collect(),
        }
    }

    /// Calcula la partición que le corresponde a `entrada_id`.
    fn indice(entrada_id: &str, cantidad: usize) -> usize {
        let mut hasher = DefaultHasher::new();
        entrada_id.hash(&mut hasher);
        (hasher.finish() as usize) % cantidad
    }
}

impl AlmacenEntradas for AlmacenParticionado {
    /// Valida bajo el lock de la partición de la entrada; las demás no se bloquean.
    fn validar(&self, entrada_id: &str) -> ResultadoValidacion {
        let indice = Self::indice(entrada_id, self.particiones.len());
        let mut mapa = self.particiones[indice]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match mapa.get_mut(entrada_id) {
            None => ResultadoValidacion::Inexistente,
            Some(usada) if *usada => ResultadoValidacion::YaUsada,
            Some(usada) => {
                *usada = true;
                ResultadoValidacion::Aceptada
            }
        }
    }
}
