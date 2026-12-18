//! Resultados de un cliente de carga y cálculo de percentiles, con el mismo criterio que el
//! generador de carga de la validación de ingreso.

/// Resultados acumulados por un cliente.
pub struct ResultadoCliente {
    /// Latencia de cada pedido respondido, en microsegundos.
    pub latencias_us: Vec<u64>,
    /// Respuestas que empiezan con `OK`.
    pub ok: usize,
    /// Respuestas que empiezan con `ERR` (sin contar redirecciones, que se siguen).
    pub err: usize,
    /// Pedidos sin respuesta por error de red o timeout.
    pub fallas: usize,
}

impl ResultadoCliente {
    /// Crea un resultado vacío.
    pub fn nuevo() -> Self {
        ResultadoCliente {
            latencias_us: Vec::new(),
            ok: 0,
            err: 0,
            fallas: 0,
        }
    }

    /// Acumula el resultado de otro cliente.
    pub fn sumar(&mut self, otro: ResultadoCliente) {
        self.latencias_us.extend(otro.latencias_us);
        self.ok += otro.ok;
        self.err += otro.err;
        self.fallas += otro.fallas;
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
