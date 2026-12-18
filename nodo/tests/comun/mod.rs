//! Infraestructura de los tests de escenarios: un cluster de nodos como procesos reales,
//! servicios externos simulados que pueden fallar, y un historial que verifica las propiedades que
//! exige la consigna leyendo el log en disco, sin usar el código del nodo que se está probando.

pub mod cluster;
pub mod historial;
pub mod mock_mail;
pub mod mock_pagos;

use std::sync::{Mutex, MutexGuard};

/// Candado que hace correr de a uno los escenarios de un mismo archivo: cada uno levanta tres
/// nodos con latidos cortos, y en paralelo competirían por la CPU hasta provocar caídas falsas.
static EN_SERIE: Mutex<()> = Mutex::new(());

/// Toma el candado de los escenarios; se suelta al terminar el test, aunque falle.
pub fn en_serie() -> MutexGuard<'static, ()> {
    EN_SERIE.lock().unwrap_or_else(|e| e.into_inner())
}
