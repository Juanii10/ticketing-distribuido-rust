//! Generador pseudoaleatorio propio: la biblioteca estándar no trae uno.

/// Generador xorshift64*. Con la misma semilla produce la misma secuencia, así una corrida que
/// falla se puede repetir.
pub struct Azar {
    /// Estado interno, nunca cero.
    estado: u64,
}

impl Azar {
    /// Crea el generador a partir de una semilla.
    pub fn nuevo(semilla: u64) -> Self {
        Azar {
            estado: semilla.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        }
    }

    /// Próximo número de 64 bits.
    fn siguiente(&mut self) -> u64 {
        let mut x = self.estado;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.estado = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Número entre `min` y `max`, incluidos.
    pub fn entre(&mut self, min: u64, max: u64) -> u64 {
        if max <= min {
            min
        } else {
            min + self.siguiente() % (max - min + 1)
        }
    }

    /// Uno de los elementos de la lista, o `None` si está vacía.
    pub fn uno<T: Copy>(&mut self, opciones: &[T]) -> Option<T> {
        if opciones.is_empty() {
            return None;
        }
        let posicion = self.entre(0, opciones.len() as u64 - 1) as usize;
        opciones.get(posicion).copied()
    }
}
