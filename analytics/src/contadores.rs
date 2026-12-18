//! Los dos contadores atómicos de un evento.

use std::sync::atomic::AtomicU64;

/// Contadores de un evento.
pub(crate) struct Contadores {
    /// Entradas vendidas.
    pub(crate) entradas: AtomicU64,
    /// Ingresos en centavos.
    pub(crate) ingresos: AtomicU64,
}
