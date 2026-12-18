//! Resultados de un hilo de carga y cálculo de percentiles.

/// Resultados acumulados por un hilo de carga.
pub struct ResultadoHilo {
    /// Latencia de cada validación, en microsegundos.
    pub latencias_us: Vec<u64>,
    /// Validaciones respondidas con `OK`.
    pub aceptadas: usize,
    /// Validaciones respondidas con `ERR ENTRADA_YA_USADA`.
    pub ya_usadas: usize,
    /// Validaciones respondidas con `ERR ENTRADA_INEXISTENTE`.
    pub inexistentes: usize,
    /// Respuestas que no corresponden a ninguna de las anteriores.
    pub otras: usize,
}

impl ResultadoHilo {
    /// Crea un resultado vacío.
    pub fn nuevo() -> Self {
        ResultadoHilo {
            latencias_us: Vec::new(),
            aceptadas: 0,
            ya_usadas: 0,
            inexistentes: 0,
            otras: 0,
        }
    }
}

/// Devuelve el valor en el percentil `por_mil` (0-1000) de una lista ya ordenada.
pub fn percentil(ordenadas: &[u64], por_mil: usize) -> u64 {
    if ordenadas.is_empty() {
        return 0;
    }
    let indice = (ordenadas.len() * por_mil / 1000).min(ordenadas.len() - 1);
    ordenadas[indice]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_de_una_lista_ordenada() {
        let datos: Vec<u64> = (1..=100).collect();
        assert_eq!(percentil(&datos, 500), 51);
        assert_eq!(percentil(&datos, 990), 100);
        assert_eq!(percentil(&[], 500), 0);
    }
}
