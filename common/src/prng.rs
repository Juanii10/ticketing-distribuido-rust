//! Generador pseudoaleatorio sin dependencias externas.
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Generador pseudoaleatorio xorshift compartido entre hilos (sin crates externos).
pub struct Prng {
    /// Estado interno del xorshift, protegido para compartirlo entre hilos.
    estado: Mutex<u64>,
}

impl Prng {
    /// Crea un generador sembrado con la hora actual.
    pub fn nuevo() -> Self {
        let semilla = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(88172645463325252)
            | 1;
        Prng {
            estado: Mutex::new(semilla),
        }
    }

    /// Devuelve un número entre 0 y 99.
    pub fn siguiente_porcentaje(&self) -> u32 {
        let mut estado = self.estado.lock().unwrap_or_else(|e| e.into_inner());
        let mut x = *estado;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *estado = x;
        (x % 100) as u32
    }
}
